//! The door to the remote screen. A Mac signs in to unknown screens only the old way (RFB 3.3 with a password), which the
//! screen server does not offer. This checks the password that way and then passes everything on.
//! Both sides are private sockets; the journey over the network is inside SSH.
use crate::util::Res;
use des::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

/// The answer to a challenge. The method reads each key byte backwards and only the first eight.
fn answer(password: &str, challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    key.iter_mut().zip(password.bytes()).for_each(|(k, b)| *k = b.reverse_bits());
    let c = des::Des::new(&key.into());
    let mut out = *challenge;
    out.chunks_mut(8).for_each(|b| c.encrypt_block(GenericArray::from_mut_slice(b)));
    out
}
/// Signs one viewer in. An error means it left or gave a wrong password.
fn greet(s: &mut UnixStream, password: &str) -> std::io::Result<()> {
    let no = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    s.write_all(b"RFB 003.008\n")?;
    let mut v = [0u8; 12];
    s.read_exact(&mut v)?;
    if !v.starts_with(b"RFB 003.") {
        return Err(no());
    }
    // Older viewers are told the method, newer ones choose from a list.
    let old = &v[8..11] < b"007".as_slice();
    if old {
        s.write_all(&[0, 0, 0, 2])?;
    } else {
        s.write_all(&[1, 2])?;
        let mut k = [0u8];
        s.read_exact(&mut k)?;
        if k != [2] {
            return Err(no());
        }
    }
    let mut c = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut c)?;
    s.write_all(&c)?;
    let mut r = [0u8; 16];
    s.read_exact(&mut r)?;
    if r.iter().zip(answer(password, &c)).fold(0, |a, (x, y)| a | (x ^ y)) != 0 {
        std::thread::sleep(Duration::from_secs(1));
        s.write_all(&[0, 0, 0, 1])?;
        if &v[8..11] == b"008" {
            s.write_all(b"\0\0\0\x18The password is not right")?;
        }
        return Err(no());
    }
    s.write_all(&[0; 4])
}
/// Reaches the screen server, which listens only for this program and asks for nothing.
fn inner(path: &str) -> std::io::Result<UnixStream> {
    let mut s = UnixStream::connect(path)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    s.read_exact(&mut [0; 12])?;
    s.write_all(b"RFB 003.008\n")?;
    let mut n = [0u8];
    s.read_exact(&mut n)?;
    let mut kinds = vec![0u8; n[0] as usize];
    s.read_exact(&mut kinds)?;
    if !kinds.contains(&1) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    s.write_all(&[1])?;
    s.read_exact(&mut [0; 4])?;
    s.set_read_timeout(None)?;
    Ok(s)
}
fn pass(mut from: UnixStream, mut to: UnixStream) {
    let _ = std::io::copy(&mut from, &mut to);
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}
fn viewer(mut s: UnixStream, password: &str, path: &str) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(120)))?;
    greet(&mut s, password)?;
    s.set_read_timeout(None)?;
    let i = inner(path)?;
    let (a, b) = (s.try_clone()?, i.try_clone()?);
    std::thread::spawn(move || pass(a, b));
    pass(i, s);
    Ok(())
}
/// Listens on one socket and passes viewers with the right password on to the other.
pub fn relay(listen: &str, path: &str, file: &str) -> Res<()> {
    let t = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let password = t.lines().find_map(|l| l.strip_prefix("password=")).filter(|p| p.len() >= 8).ok_or("The remote screen has no password.")?.to_string();
    let _ = std::fs::remove_file(listen);
    unsafe { libc::umask(0o077) };
    let l = UnixListener::bind(listen).map_err(|e| format!("{listen}: {e}"))?;
    for s in l.incoming().flatten() {
        let (p, i) = (password.clone(), path.to_string());
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || viewer(s, &p, &i));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_old_sign_in_gives_the_known_answer() {
        // Checked against OpenSSL: DES of eight zero bytes, key "password" with each byte reversed.
        let want = [0xff, 0x97, 0x50, 0x2e, 0x94, 0x22, 0xf0, 0x89];
        assert_eq!(answer("password", &[0; 16])[..8], want);
        assert_eq!(answer("password and more", &[0; 16])[8..], want);
        assert_ne!(answer("password", &[0; 16]), answer("Password", &[0; 16]));
    }
    fn try_in(version: &[u8; 12], password: &str) -> (bool, Vec<u8>) {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || greet(&mut b, "a secret").is_ok());
        a.read_exact(&mut [0; 12]).unwrap();
        a.write_all(version).unwrap();
        if &version[8..11] >= b"007".as_slice() {
            let mut k = [0u8; 2];
            a.read_exact(&mut k).unwrap();
            assert_eq!(k, [1, 2]);
            a.write_all(&[2]).unwrap();
        } else {
            let mut k = [0u8; 4];
            a.read_exact(&mut k).unwrap();
            assert_eq!(k, [0, 0, 0, 2]);
        }
        let mut c = [0u8; 16];
        a.read_exact(&mut c).unwrap();
        a.write_all(&answer(password, &c)).unwrap();
        let ok = t.join().unwrap();
        let mut rest = vec![];
        a.read_to_end(&mut rest).unwrap();
        (ok, rest)
    }
    #[test]
    fn only_the_right_password_gets_in() {
        assert_eq!(try_in(b"RFB 003.003\n", "a secret"), (true, vec![0; 4]));
        assert_eq!(try_in(b"RFB 003.008\n", "a secret"), (true, vec![0; 4]));
        assert_eq!(try_in(b"RFB 003.003\n", "a Secret"), (false, vec![0, 0, 0, 1]));
        assert!(!try_in(b"RFB 003.008\n", "").0);
    }
}
