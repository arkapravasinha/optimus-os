//! Chromium driver over a private pipe. No debugging port is opened, so no other program
//! or web page can take control of the browser.
use crate::util::Res;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Page {
    pub target: String,
    pub session: String,
    /// The chat that opened it. Each chat sees only its own tabs.
    pub owner: u64,
}
#[derive(Default)]
pub struct State {
    /// Oldest first. A chat works in the last one it owns.
    pub pages: Vec<Page>,
    /// Embedded pages that run in their own process: (frame, session, session of the page around it).
    pub frames: Vec<(String, String, String)>,
    /// Chat whose action is running, for tabs that open without a parent.
    pub acting: u64,
    /// Finished downloads: (file name, whether it completed).
    pub downloads: Vec<(String, bool)>,
    names: HashMap<String, String>,
    /// Things the owner and the model should hear about, such as a blocked address.
    pub notes: Vec<String>,
}

impl State {
    pub fn downloading(&self) -> bool {
        !self.names.is_empty()
    }
}

struct Link {
    out: Mutex<File>,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Value>>>,
    state: Mutex<State>,
    dead: AtomicBool,
    allow_private: Vec<String>,
}

pub struct Cdp {
    link: Arc<Link>,
    child: Child,
}

fn pipe() -> Res<(OwnedFd, OwnedFd)> {
    let mut p = [0i32; 2];
    // SAFETY: p is a valid two-element array; on success both descriptors are owned by us.
    unsafe {
        if libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok((OwnedFd::from_raw_fd(p[0]), OwnedFd::from_raw_fd(p[1])))
    }
}

impl Link {
    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Res<u64> {
        let id = self.next.fetch_add(1, SeqCst);
        self.send_as(id, session, method, params).map(|_| id)
    }
    fn send_as(&self, id: u64, session: Option<&str>, method: &str, params: Value) -> Res<()> {
        let mut m = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        let mut b = m.to_string().into_bytes();
        b.push(0);
        self.out.lock().unwrap().write_all(&b).map_err(|_| "The browser closed.".to_string())
    }
    fn event(self: &Arc<Self>, m: &Value) {
        let (method, p) = (m["method"].as_str().unwrap_or(""), &m["params"]);
        let session = m["sessionId"].as_str();
        match method {
            "Target.attachedToTarget" => {
                let s = p["sessionId"].as_str().unwrap_or("");
                let kind = p["targetInfo"]["type"].as_str().unwrap_or("");
                if kind == "page" || kind == "iframe" {
                    // The target is paused until these are in force, so nothing loads unchecked.
                    let _ = self.send(Some(s), "Fetch.enable", json!({"patterns": [{"urlPattern": "*", "resourceType": "Document"}]}));
                    let _ = self.send(Some(s), "Page.enable", json!({}));
                    let _ = self.send(Some(s), "Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}));
                }
                let t = p["targetInfo"]["targetId"].as_str().unwrap_or("").to_string();
                let mut st = self.state.lock().unwrap();
                if kind == "page" && !st.pages.iter().any(|x| x.target == t) {
                    // A pop-up belongs to whoever owns the page that opened it.
                    let from = p["targetInfo"]["openerId"].as_str().unwrap_or("");
                    let owner = st.pages.iter().find(|x| x.target == from).map_or(st.acting, |x| x.owner);
                    st.pages.push(Page { target: t.clone(), session: s.to_string(), owner });
                }
                if kind == "iframe" {
                    st.frames.push((t, s.to_string(), session.unwrap_or("").to_string()));
                }
                drop(st);
                let _ = self.send(Some(s), "Runtime.runIfWaitingForDebugger", json!({}));
            }
            "Target.detachedFromTarget" => {
                let s = p["sessionId"].as_str().unwrap_or("");
                let mut st = self.state.lock().unwrap();
                st.pages.retain(|x| x.session != s);
                st.frames.retain(|x| x.1 != s && x.2 != s);
            }
            "Browser.downloadWillBegin" => {
                let (id, n) = (p["guid"].as_str().unwrap_or(""), p["suggestedFilename"].as_str().unwrap_or("file"));
                self.state.lock().unwrap().names.insert(id.into(), n.into());
            }
            "Browser.downloadProgress" if p["state"] != "inProgress" => {
                let mut st = self.state.lock().unwrap();
                let n = st.names.remove(p["guid"].as_str().unwrap_or("")).unwrap_or("file".into());
                st.downloads.push((n, p["state"] == "completed"));
            }
            "Fetch.requestPaused" => {
                let (me, s) = (self.clone(), session.map(String::from));
                let (id, url) = (p["requestId"].clone(), p["request"]["url"].as_str().unwrap_or("").to_string());
                // Looking up a name can block, so it must not hold up the reader.
                std::thread::spawn(move || {
                    let r = check_url(&url, &me.allow_private);
                    let _ = match r {
                        Ok(()) => me.send(s.as_deref(), "Fetch.continueRequest", json!({"requestId": id})),
                        Err(e) => {
                            me.state.lock().unwrap().notes.push(e);
                            me.send(s.as_deref(), "Fetch.failRequest", json!({"requestId": id, "errorReason": "BlockedByClient"}))
                        }
                    };
                });
            }
            "Page.javascriptDialogOpening" => {
                let leave = p["type"] == "beforeunload";
                if !leave {
                    let msg = crate::util::clip(p["message"].as_str().unwrap_or(""), 200);
                    self.state.lock().unwrap().notes.push(format!("The page showed a pop-up, which was dismissed: {msg:?}"));
                }
                let _ = self.send(session, "Page.handleJavaScriptDialog", json!({"accept": leave}));
            }
            _ => {}
        }
    }
}

impl Cdp {
    pub fn launch(bin: &str, args: &[String], envs: &[(String, String)], allow_private: Vec<String>) -> Res<Cdp> {
        let (cmd_r, cmd_w) = pipe()?;
        let (evt_r, evt_w) = pipe()?;
        let (r, w) = (cmd_r.as_raw_fd(), evt_w.as_raw_fd());
        let mut c = Command::new(bin);
        c.args(args).env_clear().envs(envs.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: only async-signal-safe calls run between fork and exec.
        // No parent-death signal: it follows the starting thread, not the service. Chromium
        // quits by itself when the pipe closes.
        unsafe {
            c.pre_exec(move || {
                // Move both out of the way first, in case they already sit on 3 or 4.
                let (a, b) = (libc::fcntl(r, libc::F_DUPFD, 10), libc::fcntl(w, libc::F_DUPFD, 10));
                if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(a);
                libc::close(b);
                Ok(())
            });
        }
        let child = c.spawn().map_err(|e| format!("Could not start the browser: {e}"))?;
        drop((cmd_r, evt_w));
        let link = Arc::new(Link {
            out: Mutex::new(File::from(cmd_w)),
            next: AtomicU64::new(1),
            pending: Mutex::default(),
            state: Mutex::default(),
            dead: AtomicBool::new(false),
            allow_private,
        });
        let me = link.clone();
        std::thread::spawn(move || {
            let mut rd = BufReader::with_capacity(1 << 16, File::from(evt_r));
            let mut buf = Vec::new();
            while matches!(rd.read_until(0, &mut buf), Ok(n) if n > 0) {
                buf.pop();
                if let Ok(m) = serde_json::from_slice::<Value>(&buf) {
                    match m["id"].as_u64() {
                        Some(id) => {
                            if let Some(tx) = me.pending.lock().unwrap().remove(&id) {
                                let _ = tx.send(m);
                            }
                        }
                        None => me.event(&m),
                    }
                }
                buf.clear();
            }
            me.dead.store(true, SeqCst);
            me.pending.lock().unwrap().clear();
        });
        Ok(Cdp { link, child })
    }
    pub fn alive(&self) -> bool {
        !self.link.dead.load(SeqCst)
    }
    pub fn call(&self, session: Option<&str>, method: &str, params: Value) -> Res<Value> {
        let id = self.link.next.fetch_add(1, SeqCst);
        let (tx, rx) = channel();
        self.link.pending.lock().unwrap().insert(id, tx);
        if let Err(e) = self.link.send_as(id, session, method, params) {
            self.link.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        let m = rx.recv_timeout(Duration::from_secs(25)).map_err(|_| {
            self.link.pending.lock().unwrap().remove(&id);
            if self.alive() { format!("The browser did not answer in time ({method}).") } else { "The browser closed.".to_string() }
        })?;
        match m["error"]["message"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(m["result"].clone()),
        }
    }
    pub fn state<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.link.state.lock().unwrap())
    }
}
impl Drop for Cdp {
    fn drop(&mut self) {
        let _ = self.link.send(None, "Browser.close", json!({}));
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Checks a page address early, to give a clear reason; `gate` enforces the same rule on every connection.
/// Allows public web pages only. Local files, browser settings pages and devices on the
/// home network are off limits, so a hostile page cannot use the browser to reach them.
pub fn check_url(raw: &str, allow_private: &[String]) -> Res<()> {
    if raw == "about:blank" || raw == "about:srcdoc" {
        return Ok(());
    }
    let u = url::Url::parse(raw).map_err(|_| format!("Not a valid address: {}", crate::util::clip(raw, 100)))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(format!("Blocked: {}: addresses are not allowed. Only web pages can be opened.", u.scheme()));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("Blocked: the address contains a login.".into());
    }
    let host = u.host_str().ok_or("Blocked: the address has no host.")?.to_string();
    let port = u.port_or_known_default().unwrap_or(443);
    crate::gate::resolve(&host, port, allow_private)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_and_private_addresses_are_blocked() {
        for u in [
            "file:///etc/passwd", "chrome://settings", "javascript:alert(1)", "data:text/html,x", "http://127.0.0.1/", "http://localhost/",
            "http://192.168.1.1/", "http://10.0.0.1", "http://169.254.169.254/latest", "http://[::1]/", "http://[::ffff:192.168.1.1]/",
            "http://[64:ff9b::c0a8:101]/", "http://[fe80::1]/", "http://[fd00::1]/", "http://2130706433/", "http://0x7f.1/", "http://100.64.0.1/",
            "http://0.0.0.0/", "https://user:pw@1.1.1.1/", "view-source:https://1.1.1.1",
        ] {
            assert!(check_url(u, &[]).is_err(), "{u} got through");
        }
    }
    #[test]
    fn public_and_owner_allowed_addresses_open() {
        assert!(check_url("https://1.1.1.1/", &[]).is_ok());
        assert!(check_url("about:blank", &[]).is_ok());
        assert!(check_url("http://127.0.0.1:8080/x", &["127.0.0.1:8080".into()]).is_ok());
        assert!(check_url("http://127.0.0.1:8081/x", &["127.0.0.1:8080".into()]).is_err());
    }
}
