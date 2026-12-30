//! The browser's only way out. Every connection it makes, whether a page, picture, script request
//! or WebSocket, asks this SOCKS5 gate for a host name. The gate looks the name up itself and
//! connects to the exact address it checked, so a name cannot change its meaning in between.
use crate::util::Res;
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

/// One address on this device that may be reached for a moment, while the owner signs in to a service.
static OPEN: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);
pub fn open_for(address: Option<&'static str>) {
    *OPEN.lock().unwrap() = address;
}

/// Addresses that may be used for this host. Fails if any of them is on this device or the home network.
pub fn resolve(host: &str, port: u16, allow_private: &[String]) -> Res<Vec<SocketAddr>> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let mut v: Vec<SocketAddr> = (bare, port).to_socket_addrs().map_err(|_| format!("Could not find the site {host}."))?.collect();
    let allowed = allow_private.iter().any(|a| *a == format!("{host}:{port}")) || OPEN.lock().unwrap().is_some_and(|a| a == format!("{host}:{port}"));
    if v.is_empty() || (!allowed && v.iter().any(|a| !is_public(a.ip()))) {
        return Err(format!("Blocked: {host} is on this device or your home network."));
    }
    v.sort_by_key(|a| a.is_ipv6());
    Ok(v)
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(i) => {
            let o = i.octets();
            !(i.is_private() || i.is_loopback() || i.is_link_local() || i.is_unspecified() || i.is_broadcast() || i.is_multicast()
                || i.is_documentation() || o[0] == 0 || o[0] >= 240 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xfe) == 18))
        }
        IpAddr::V6(i) => {
            let s = i.segments();
            if let Some(v4) = i.to_ipv4_mapped() {
                return is_public(v4.into());
            }
            if s[0] == 0x64 && s[1] == 0xff9b {
                return is_public(IpAddr::from([(s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8]));
            }
            // Only global unicast is public; 6to4 can wrap a private address.
            (s[0] & 0xe000) == 0x2000 && s[0] != 0x2002
        }
    }
}

/// Starts the gate and returns its port. It runs for as long as the service does.
pub fn start(allow_private: Vec<String>) -> Res<u16> {
    let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let (allow, live) = (Arc::new(allow_private), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            // A page cannot use up the device by opening endless connections.
            if live.load(SeqCst) >= 256 {
                continue;
            }
            live.fetch_add(1, SeqCst);
            let (a, n) = (allow.clone(), live.clone());
            let ok = std::thread::Builder::new().stack_size(96 << 10).spawn(move || {
                let _ = serve(c, &a);
                n.fetch_sub(1, SeqCst);
            });
            if ok.is_err() {
                live.fetch_sub(1, SeqCst);
            }
        }
    });
    Ok(port)
}

fn serve(mut c: TcpStream, allow: &[String]) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(10)))?;
    c.set_nodelay(true)?;
    let mut h = [0u8; 2];
    c.read_exact(&mut h)?;
    let mut methods = vec![0u8; h[1] as usize];
    c.read_exact(&mut methods)?;
    if h[0] != 5 || !methods.contains(&0) {
        return Ok(());
    }
    c.write_all(&[5, 0])?;
    let mut r = [0u8; 4];
    c.read_exact(&mut r)?;
    let host = match r[3] {
        1 => {
            let mut b = [0u8; 4];
            c.read_exact(&mut b)?;
            IpAddr::from(b).to_string()
        }
        4 => {
            let mut b = [0u8; 16];
            c.read_exact(&mut b)?;
            IpAddr::from(b).to_string()
        }
        3 => {
            let mut n = [0u8; 1];
            c.read_exact(&mut n)?;
            let mut b = vec![0u8; n[0] as usize];
            c.read_exact(&mut b)?;
            String::from_utf8_lossy(&b).into_owned()
        }
        _ => return Ok(()),
    };
    let mut p = [0u8; 2];
    c.read_exact(&mut p)?;
    let done = |c: &mut TcpStream, code: u8| c.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
    if r[1] != 1 {
        return done(&mut c, 7);
    }
    let Ok(addrs) = resolve(&host, u16::from_be_bytes(p), allow) else { return done(&mut c, 2) };
    let Some(up) = addrs.iter().find_map(|a| TcpStream::connect_timeout(a, Duration::from_secs(8)).ok()) else { return done(&mut c, 5) };
    done(&mut c, 0)?;
    c.set_read_timeout(None)?;
    up.set_nodelay(true)?;
    let (mut c2, mut up2) = (c.try_clone()?, up.try_clone()?);
    let t = std::thread::Builder::new().stack_size(96 << 10).spawn(move || {
        let _ = std::io::copy(&mut c2, &mut up2);
        let _ = up2.shutdown(Shutdown::Write);
    })?;
    let (mut c3, mut up3) = (c, up);
    let _ = std::io::copy(&mut up3, &mut c3);
    // Ends both directions, so a half-open connection cannot hold its thread.
    let _ = (c3.shutdown(Shutdown::Both), up3.shutdown(Shutdown::Both));
    let _ = t.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_and_device_addresses_are_not_public() {
        for a in ["127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.169.254", "0.0.0.0", "100.64.0.1", "198.18.0.1", "192.0.0.1", "224.0.0.1", "255.255.255.255", "240.0.0.1",
            "::1", "::", "fe80::1", "fc00::1", "ff02::1", "::ffff:192.168.1.1", "::ffff:127.0.0.1", "64:ff9b::7f00:1", "64:ff9b::a00:1", "2002:7f00:1::"] {
            assert!(!is_public(a.parse().unwrap()), "{a}");
        }
        for a in ["1.1.1.1", "8.8.8.8", "100.63.0.1", "172.32.0.1", "2606:4700::1111", "64:ff9b::101:101"] {
            assert!(is_public(a.parse().unwrap()), "{a}");
        }
    }
    #[test]
    fn an_allowance_is_for_one_exact_address() {
        let allow = vec!["127.0.0.1:8000".to_string()];
        assert!(resolve("127.0.0.1", 8000, &allow).is_ok());
        for (h, p) in [("127.0.0.1", 8001), ("localhost", 8000), ("127.0.0.2", 8000), ("2130706433", 8000), ("0x7f.1", 8000), ("[::1]", 8000)] {
            assert!(resolve(h, p, &allow).is_err(), "{h}:{p}");
        }
    }
    /// Asks the gate for a connection the way the browser does.
    fn ask(gate: u16, host: &str, port: u16) -> (u8, TcpStream) {
        let mut c = TcpStream::connect(("127.0.0.1", gate)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(&[5, 1, 0]).unwrap();
        c.read_exact(&mut [0; 2]).unwrap();
        c.write_all(&[&[5, 1, 0, 3, host.len() as u8], host.as_bytes(), &port.to_be_bytes()].concat()).unwrap();
        let mut r = [0; 10];
        c.read_exact(&mut r).unwrap();
        (r[1], c)
    }
    #[test]
    fn the_gate_passes_allowed_traffic_and_nothing_else() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || for mut s in l.incoming().flatten() {
            let mut b = [0; 4];
            let _ = s.read_exact(&mut b).and_then(|_| s.write_all(&b));
        });
        let open = start(vec![format!("127.0.0.1:{port}")]).unwrap();
        let (code, mut c) = ask(open, "127.0.0.1", port);
        assert_eq!(code, 0);
        c.write_all(b"ping").unwrap();
        let mut b = [0; 4];
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"ping");
        let shut = start(vec![]).unwrap();
        for h in ["127.0.0.1", "localhost", "192.168.0.1"] {
            assert_eq!(ask(shut, h, port).0, 2, "{h}");
        }
        // A client that speaks nonsense is dropped, and the gate goes on.
        TcpStream::connect(("127.0.0.1", open)).unwrap().write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(ask(open, "127.0.0.1", port).0, 0);
    }
}
