//! A small client for the message bus, enough to ask apps about themselves.
//! Questions are sent in bulk, so reading a large window takes milliseconds.
//! Everything received comes from other programs, so every length is checked.
use crate::util::Res;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// The service allows 128 open questions for each connection.
const AT_ONCE: usize = 64;
const LARGEST: usize = 16 << 20;

pub enum Arg<'a> {
    S(&'a str),
    I(i32),
    /// Yes or no, wrapped the way settings expect it.
    Flag(bool),
    /// A number, wrapped the same way.
    Num(f64),
}
pub struct Call<'a> {
    pub to: &'a str,
    pub path: &'a str,
    pub iface: &'a str,
    pub member: &'a str,
    pub args: Vec<Arg<'a>>,
}
impl<'a> Call<'a> {
    pub fn get(to: &'a str, path: &'a str, iface: &'a str, what: &'a str) -> Call<'a> {
        Call { to, path, iface: "org.freedesktop.DBus.Properties", member: "Get", args: vec![Arg::S(iface), Arg::S(what)] }
    }
}
pub const LATE: &str = "The app did not answer.";
pub struct Bus {
    sock: UnixStream,
    serial: u32,
}

#[derive(Default)]
struct Out(Vec<u8>);
impl Out {
    fn pad(&mut self, n: usize) {
        while self.0.len() % n != 0 {
            self.0.push(0);
        }
    }
    fn int(&mut self, v: u32) {
        self.pad(4);
        self.0.extend(v.to_le_bytes());
    }
    fn text(&mut self, s: &str) {
        self.int(s.len() as u32);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }
    fn sig(&mut self, s: &str) {
        self.0.push(s.len() as u8);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }
}
fn message(c: &Call, serial: u32) -> Vec<u8> {
    let (mut body, mut sig) = (Out::default(), String::new());
    for a in &c.args {
        match a {
            Arg::S(s) => (sig.push('s'), body.text(s)).1,
            Arg::I(i) => (sig.push('i'), body.int(*i as u32)).1,
            Arg::Flag(b) => (sig.push('v'), body.sig("b"), body.int(*b as u32)).2,
            Arg::Num(n) => (sig.push('v'), body.sig("d"), body.pad(8), body.0.extend(n.to_le_bytes())).3,
        }
    }
    let mut fields = Out::default();
    for (code, kind, v) in [(1, "o", c.path), (2, "s", c.iface), (3, "s", c.member), (6, "s", c.to), (8, "g", sig.as_str())] {
        if code == 8 && v.is_empty() {
            continue;
        }
        fields.pad(8);
        fields.0.push(code);
        fields.sig(kind);
        if kind == "g" { fields.sig(v) } else { fields.text(v) }
    }
    let mut m = Out(vec![b'l', 1, 0, 1]);
    m.int(body.0.len() as u32);
    m.int(serial);
    m.int(fields.0.len() as u32);
    m.0.extend(&fields.0);
    m.pad(8);
    m.0.extend(body.0);
    m.0
}

struct In<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let r = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(r)
    }
    fn pad(&mut self, n: usize) {
        self.at = self.at.next_multiple_of(n);
    }
    fn int(&mut self) -> Option<u32> {
        self.pad(4);
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn long(&mut self) -> Option<[u8; 8]> {
        self.pad(8);
        self.take(8)?.try_into().ok()
    }
    fn text(&mut self, n: usize) -> Option<Value> {
        let s = String::from_utf8_lossy(self.take(n)?).into_owned();
        self.take(1)?;
        Some(Value::String(s))
    }
    /// Reads one value of the first type in `sig`.
    fn value(&mut self, sig: &[u8], deep: usize) -> Option<Value> {
        if deep > 16 {
            return None;
        }
        Some(match *sig.first()? {
            b'y' => json!(self.take(1)?[0]),
            b'b' => json!(self.int()? != 0),
            b'n' | b'q' => {
                self.pad(2);
                json!(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
            }
            b'i' => json!(self.int()? as i32),
            b'u' | b'h' => json!(self.int()?),
            b'x' => json!(i64::from_le_bytes(self.long()?)),
            b't' => json!(u64::from_le_bytes(self.long()?)),
            b'd' => json!(f64::from_le_bytes(self.long()?)),
            b's' | b'o' => {
                let n = self.int()? as usize;
                self.text(n)?
            }
            b'g' => {
                let n = self.take(1)?[0] as usize;
                self.text(n)?
            }
            b'v' => {
                let n = self.take(1)?[0] as usize;
                let s = self.take(n)?;
                self.take(1)?;
                (one(s)? == s.len()).then_some(())?;
                self.value(s, deep + 1)?
            }
            b'(' | b'{' => {
                self.pad(8);
                Value::Array(self.all(&sig[1..one(sig)? - 1], deep + 1)?)
            }
            b'a' => {
                let (n, item) = (self.int()? as usize, sig.get(1..one(sig)?)?);
                if matches!(item[0], b'(' | b'{' | b'x' | b't' | b'd') {
                    self.pad(8);
                }
                let end = self.at.checked_add(n).filter(|e| *e <= self.b.len())?;
                let mut l = vec![];
                while self.at < end {
                    l.push(self.value(item, deep + 1)?);
                }
                Value::Array(l)
            }
            _ => return None,
        })
    }
    fn all(&mut self, mut sig: &[u8], deep: usize) -> Option<Vec<Value>> {
        let mut l = vec![];
        while !sig.is_empty() {
            l.push(self.value(sig, deep)?);
            sig = &sig[one(sig)?..];
        }
        Some(l)
    }
}
/// How long the first complete type in a signature is.
fn one(sig: &[u8]) -> Option<usize> {
    let mut i = 0;
    while *sig.get(i)? == b'a' {
        i += 1;
    }
    if !matches!(sig[i], b'(' | b'{') {
        return Some(i + 1);
    }
    let mut open = 0;
    for (n, c) in sig.iter().enumerate().skip(i) {
        match c {
            b'(' | b'{' => open += 1,
            b')' | b'}' => open -= 1,
            _ => {}
        }
        if open == 0 {
            return (n > i + 1).then_some(n + 1);
        }
    }
    None
}
/// The question a message answers, and the answer. None when it is not an answer.
fn answer(kind: u8, fields: &[u8], body: &[u8]) -> Option<(u32, Res<Value>)> {
    let (mut f, mut to, mut sig) = (In { b: fields, at: 0 }, None, String::new());
    while f.at < f.b.len() {
        f.pad(8);
        let Some(code) = f.take(1) else { break };
        let v = f.value(b"v", 0)?;
        match code[0] {
            5 => to = v.as_u64(),
            8 => sig = v.as_str()?.to_string(),
            _ => {}
        }
    }
    let to = to? as u32;
    let l = In { b: body, at: 0 }.all(sig.as_bytes(), 0);
    Some((to, match (kind, l) {
        (2, Some(l)) => Ok(Value::Array(l)),
        (3, l) => Err(l.and_then(|l| l.first().and_then(|t| t.as_str().map(String::from))).unwrap_or("The app refused.".into())),
        _ => Err("The app's answer could not be understood.".into()),
    }))
}

impl Bus {
    pub fn session() -> Res<Bus> {
        let a = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_else(|_| format!("unix:path=/run/user/{}/bus", unsafe { libc::getuid() }));
        Bus::open(&a)
    }
    pub fn open(address: &str) -> Res<Bus> {
        let e = |x: std::io::Error| x.to_string();
        let mut last = "The message bus has no usable address.".to_string();
        for a in address.split(';') {
            let Some(rest) = a.strip_prefix("unix:") else { continue };
            for part in rest.split(',') {
                let sock = match part.split_once('=') {
                    Some(("path", p)) => UnixStream::connect(p),
                    Some(("abstract", p)) => {
                        use std::os::linux::net::SocketAddrExt;
                        std::os::unix::net::SocketAddr::from_abstract_name(p).and_then(|a| UnixStream::connect_addr(&a))
                    }
                    _ => continue,
                };
                match sock {
                    Ok(sock) => {
                        sock.set_read_timeout(Some(Duration::from_secs(3))).map_err(e)?;
                        sock.set_write_timeout(Some(Duration::from_secs(3))).map_err(e)?;
                        let mut b = Bus { sock, serial: 0 };
                        b.greet().map_err(e)?;
                        b.call(&Call { to: "org.freedesktop.DBus", path: "/org/freedesktop/DBus", iface: "org.freedesktop.DBus", member: "Hello", args: vec![] })?;
                        return Ok(b);
                    }
                    Err(x) => last = e(x),
                }
            }
        }
        Err(last)
    }
    fn greet(&mut self) -> std::io::Result<()> {
        let id: String = unsafe { libc::getuid() }.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        self.sock.write_all(format!("\0AUTH EXTERNAL {id}\r\n").as_bytes())?;
        let (mut line, mut c) = (vec![], [0]);
        while !line.ends_with(b"\r\n") && line.len() < 500 {
            self.sock.read_exact(&mut c)?;
            line.push(c[0]);
        }
        if !line.starts_with(b"OK ") {
            return Err(std::io::Error::other("The message bus refused the connection."));
        }
        self.sock.write_all(b"BEGIN\r\n")
    }
    /// How long to wait for an answer. An app showing a question to its user answers only when that is closed.
    pub fn patience(&self, ms: u64) {
        let _ = self.sock.set_read_timeout(Some(Duration::from_millis(ms)));
    }
    pub fn call(&mut self, c: &Call) -> Res<Value> {
        self.ask(std::slice::from_ref(c)).pop().unwrap_or(Err("No answer.".into()))
    }
    /// Asks many questions together. The answers are in the same order.
    pub fn ask(&mut self, calls: &[Call]) -> Vec<Res<Value>> {
        calls.chunks(AT_ONCE).flat_map(|c| self.some(c)).collect()
    }
    fn some(&mut self, calls: &[Call]) -> Vec<Res<Value>> {
        let (mut out, mut wait) = (vec![], HashMap::new());
        for (n, c) in calls.iter().enumerate() {
            self.serial += 1;
            wait.insert(self.serial, n);
            out.extend(message(c, self.serial));
        }
        let mut got: Vec<Res<Value>> = calls.iter().map(|_| Err(LATE.into())).collect();
        if self.sock.write_all(&out).is_err() {
            return got;
        }
        while !wait.is_empty() {
            let Some(m) = self.next() else { break };
            if let Some((to, v)) = m {
                if let Some(n) = wait.remove(&to) {
                    got[n] = v;
                }
            }
        }
        got
    }
    /// The next message, or None when nothing came or the connection is broken.
    fn next(&mut self) -> Option<Option<(u32, Res<Value>)>> {
        let mut h = [0; 16];
        self.sock.read_exact(&mut h).ok()?;
        let n = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as usize;
        let (body, fields) = (n(4), n(12));
        if h[0] != b'l' || body > LARGEST || fields > LARGEST {
            // The rest cannot be told apart any more.
            let _ = self.sock.shutdown(std::net::Shutdown::Both);
            return None;
        }
        let mut m = vec![0; fields.next_multiple_of(8) + body];
        self.sock.read_exact(&mut m).ok()?;
        Some(answer(h[1], &m[..fields], &m[fields.next_multiple_of(8)..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn types_are_measured() {
        for (s, n) in [("s", 1), ("a(so)s", 5), ("aas", 3), ("(s(ii))u", 7), ("a{sv}", 5)] {
            assert_eq!(one(s.as_bytes()), Some(n), "{s}");
        }
        for s in ["", "a", "(s", "()", "a("] {
            assert_eq!(one(s.as_bytes()), None, "{s}");
        }
    }
    #[test]
    fn a_list_of_controls_is_understood() {
        let mut o = Out::default();
        o.int(0);
        o.pad(8);
        for (b, p) in [(":1.4", "/a/1"), (":1.12", "/a/22")] {
            o.pad(8);
            o.text(b);
            o.text(p);
        }
        let n = (o.0.len() - 8) as u32;
        o.0[..4].copy_from_slice(&n.to_le_bytes());
        assert_eq!(In { b: &o.0, at: 0 }.all(b"a(so)", 0), Some(vec![json!([[":1.4", "/a/1"], [":1.12", "/a/22"]])]));
    }
    #[test]
    fn a_question_reads_back_as_written() {
        let m = message(&Call::get("org.x", "/p", "org.i", "Name"), 7);
        assert_eq!((m[0], m[1], m[8]), (b'l', 1, 7));
        let body = u32::from_le_bytes(m[4..8].try_into().unwrap()) as usize;
        assert_eq!(In { b: &m[m.len() - body..], at: 0 }.all(b"ss", 0), Some(vec![json!("org.i"), json!("Name")]));
    }
    #[test]
    fn damaged_answers_do_no_harm() {
        let mut o = Out::default();
        o.text("hello");
        o.int(9);
        // Every shortened and every altered form must end without a crash.
        for sig in ["s", "su", "a(so)", "v", "aay", "ax", "(ss)", "a{sv}", "g", "vvvv"] {
            for n in 0..o.0.len() {
                let _ = In { b: &o.0[..n], at: 0 }.all(sig.as_bytes(), 0);
                for v in [0, 1, 40, 118, 255] {
                    let mut b = o.0.clone();
                    b[n] = v;
                    let _ = In { b: &b, at: 0 }.all(sig.as_bytes(), 0);
                    let _ = answer(2, &b, &b);
                }
            }
        }
        // Boxes inside boxes stop at a sensible depth.
        let nested: Vec<u8> = [1, b'v', 0].repeat(5000);
        assert!(In { b: &nested, at: 0 }.value(b"v", 0).is_none());
        // Items that take no room must not be counted for ever.
        assert!(In { b: &[255, 255, 255, 255], at: 0 }.value(b"as", 0).is_none());
    }
}
