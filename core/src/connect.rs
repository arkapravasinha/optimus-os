//! Connected services. Each is an MCP server reached over HTTPS, with its access key kept in a private file.
use crate::util::{clip, config_dir, Res};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::Mutex;

const VERSION: &str = "2025-06-18";

#[derive(Default)]
struct Live {
    session: Option<String>,
    ready: bool,
    tools: Vec<Value>,
    error: Option<String>,
}
pub struct Connectors {
    list: Mutex<Vec<(String, String)>>,
    live: Mutex<HashMap<String, Live>>,
    http: ureq::Agent,
}

fn file() -> std::path::PathBuf {
    config_dir().join("connectors.json")
}
pub(crate) fn check(name: &str, url: &str) -> Res<()> {
    if name.is_empty() || name.len() > 30 || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err("Use a short name with small letters, digits and dashes.".into());
    }
    let u = url::Url::parse(url).map_err(|_| "That is not a valid address.")?;
    let local = matches!(u.host(), Some(url::Host::Ipv4(i)) if !crate::gate::is_public(i.into())) || u.host_str() == Some("localhost");
    if u.scheme() != "https" && !(u.scheme() == "http" && local) {
        return Err("The address must start with https://, so the access key stays private.".into());
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("Leave the login out of the address. The access key is entered separately.".into());
    }
    Ok(())
}

impl Connectors {
    pub fn load() -> Connectors {
        let m: Map<String, Value> = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let list = m.into_iter().filter_map(|(k, v)| v.as_str().map(|u| (k, u.to_string()))).filter(|(k, u)| check(k, u).is_ok()).collect();
        // Redirects are not followed: they could carry the access key to another site.
        let http = crate::net::agent(10, 90);
        Connectors { list: Mutex::new(list), live: Mutex::default(), http }
    }
    fn save(v: &[(String, String)]) -> Res<()> {
        let m: Map<String, Value> = v.iter().map(|(k, u)| (k.clone(), json!(u))).collect();
        crate::util::write_atomic(&file(), Value::Object(m).to_string().as_bytes(), 0o600)
    }
    pub fn add(&self, name: &str, url: &str) -> Res<String> {
        check(name, url)?;
        {
            let mut l = self.list.lock().unwrap();
            if l.iter().any(|(n, _)| n == name) {
                return Err(format!("{name} is already connected."));
            }
            l.push((name.into(), url.into()));
            Self::save(&l)?;
        }
        Ok(match self.open(name) {
            Ok(n) => format!("{name} is connected with {n} action{}.", if n == 1 { "" } else { "s" }),
            Err(e) => format!("{name} was added but is not working yet: {e}"),
        })
    }
    pub fn remove(&self, name: &str) -> Res<()> {
        let mut l = self.list.lock().unwrap();
        let n = l.len();
        l.retain(|(k, _)| k != name);
        if l.len() == n {
            return Err(format!("There is no connector called {name}."));
        }
        self.live.lock().unwrap().remove(name);
        let _ = std::fs::remove_file(config_dir().join("keys").join(format!("connector-{name}")));
        Self::save(&l)
    }
    fn url(&self, name: &str) -> Res<String> {
        self.list.lock().unwrap().iter().find(|(n, _)| n == name).map(|x| x.1.clone()).ok_or(format!("There is no connector called {name}."))
    }
    fn rpc(&self, name: &str, method: &str, params: Value, reply: bool) -> Res<Value> {
        let url = self.url(name)?;
        let session = self.live.lock().unwrap().get(name).and_then(|l| l.session.clone());
        let mut q = self.http.post(&url).set("accept", "application/json, text/event-stream").set("mcp-protocol-version", VERSION);
        if let Some(s) = &session {
            q = q.set("mcp-session-id", s);
        }
        if let Ok(k) = std::fs::read_to_string(config_dir().join("keys").join(format!("connector-{name}"))) {
            q = q.set("authorization", &format!("Bearer {}", k.trim()));
        }
        let mut body = json!({"jsonrpc": "2.0", "method": method, "params": params});
        if reply {
            body["id"] = json!(1);
        }
        let r = q.send_json(body).map_err(|e| match e {
            ureq::Error::Status(401 | 403, _) => format!("{name} needs an access key. Run: optimus key connector-{name}"),
            ureq::Error::Status(404, _) if session.is_some() => "session expired".into(),
            ureq::Error::Status(c, _) => format!("{name} returned an error ({c})."),
            e if crate::net::unsafe_link(&e).is_some() => crate::net::unsafe_link(&e).unwrap_or_default(),
            ureq::Error::Transport(_) => format!("{name} cannot be reached."),
        })?;
        if let Some(s) = r.header("mcp-session-id") {
            self.live.lock().unwrap().entry(name.into()).or_default().session = Some(s.into());
        }
        if !reply {
            return Ok(Value::Null);
        }
        let stream = r.content_type() == "text/event-stream";
        let mut rd = BufReader::new(r.into_reader().take(4 << 20));
        let finish = |v: Value| match v["error"]["message"].as_str() {
            Some(e) => Err(format!("{name}: {}", clip(e, 400))),
            None => Ok(v["result"].clone()),
        };
        let bad = || format!("{name} sent an unreadable answer.");
        if !stream {
            let mut b = vec![];
            rd.read_to_end(&mut b).map_err(|_| bad())?;
            return finish(serde_json::from_slice(&b).map_err(|_| bad())?);
        }
        let (mut line, mut data) = (String::new(), String::new());
        loop {
            line.clear();
            let n = rd.read_line(&mut line).map_err(|_| bad())?;
            let l = line.trim_end();
            if let Some(d) = l.strip_prefix("data:") {
                data += d.trim_start();
            } else if l.is_empty() && !data.is_empty() {
                if let Ok(v) = serde_json::from_str::<Value>(&data) {
                    if v["id"] == 1 && v["method"].is_null() {
                        return finish(v);
                    }
                }
                data.clear();
            }
            if n == 0 {
                return Err(bad());
            }
        }
    }
    /// Connects and loads the list of actions.
    fn open(&self, name: &str) -> Res<usize> {
        let r = (|| {
            self.live.lock().unwrap().insert(name.into(), Live::default());
            self.rpc(name, "initialize", json!({"protocolVersion": VERSION, "capabilities": {}, "clientInfo": {"name": "optimus", "version": env!("CARGO_PKG_VERSION")}}), true)?;
            self.rpc(name, "notifications/initialized", json!({}), false)?;
            let (mut tools, mut cur) = (vec![], Value::Null);
            for _ in 0..10 {
                let r = self.rpc(name, "tools/list", if cur.is_null() { json!({}) } else { json!({"cursor": cur}) }, true)?;
                tools.extend(r["tools"].as_array().cloned().unwrap_or_default());
                cur = r["nextCursor"].clone();
                if cur.is_null() {
                    break;
                }
            }
            Ok(tools)
        })();
        let mut l = self.live.lock().unwrap();
        let l = l.entry(name.into()).or_default();
        match r {
            Ok(t) => {
                let n = t.len();
                (l.ready, l.tools, l.error) = (true, t, None);
                Ok(n)
            }
            Err(e) => {
                let e: String = e;
                l.error = Some(e.clone());
                Err(e)
            }
        }
    }
    fn ensure(&self, name: &str) -> Res<()> {
        self.url(name)?;
        if !self.live.lock().unwrap().get(name).is_some_and(|l| l.ready) {
            self.open(name)?;
        }
        Ok(())
    }
    fn tool(&self, name: &str, action: &str) -> Res<Value> {
        self.ensure(name)?;
        self.live.lock().unwrap()[name].tools.iter().find(|t| t["name"] == action).cloned().ok_or(format!("{name} has no action called {action}."))
    }
    /// Only an action the service itself marks as read-only counts as one.
    pub fn read_only(&self, name: &str, action: &str) -> Res<bool> {
        Ok(self.tool(name, action)?["annotations"]["readOnlyHint"] == true)
    }
    pub fn describe(&self, name: &str) -> Res<String> {
        self.ensure(name)?;
        let l = self.live.lock().unwrap();
        let t: Vec<String> = l[name].tools.iter().map(|t| format!("{}: {}\n  arguments: {}", t["name"].as_str().unwrap_or(""), clip(t["description"].as_str().unwrap_or(""), 400), clip(&t["inputSchema"].to_string(), 1500))).collect();
        Ok(clip(&t.join("\n"), 40000))
    }
    pub fn call(&self, name: &str, action: &str, args: &Value) -> Res<String> {
        self.tool(name, action)?;
        let p = json!({"name": action, "arguments": args});
        let r = match self.rpc(name, "tools/call", p.clone(), true) {
            Err(e) if e == "session expired" => {
                self.open(name)?;
                self.rpc(name, "tools/call", p, true)?
            }
            r => r?,
        };
        let text = r["content"].as_array().into_iter().flatten().map(|c| c["text"].as_str().or(c["resource"]["text"].as_str()).map(String::from).unwrap_or(format!("[{} not shown]", c["type"].as_str().unwrap_or("item")))).collect::<Vec<_>>().join("\n");
        let text = clip(if text.is_empty() { "Done, with no text in the answer." } else { &text }, 60000);
        if r["isError"] == true { Err(text) } else { Ok(text) }
    }
    pub fn list(&self) -> Vec<Value> {
        let l = self.live.lock().unwrap();
        self.list.lock().unwrap().iter().map(|(n, u)| {
            let v = l.get(n);
            let state = match v {
                Some(v) if v.ready => format!("{} action{}", v.tools.len(), if v.tools.len() == 1 { "" } else { "s" }),
                Some(Live { error: Some(e), .. }) => e.clone(),
                _ => "Connects when first used".into(),
            };
            json!({"name": n, "url": u, "state": state, "ok": v.is_some_and(|v| v.ready)})
        }).collect()
    }
    pub fn text(&self) -> String {
        let l = self.list();
        if l.is_empty() {
            return "No services are connected.".into();
        }
        l.iter().map(|c| format!("{}: {}", c["name"].as_str().unwrap_or(""), c["state"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::check;
    #[test]
    fn keys_are_only_sent_over_safe_addresses() {
        assert!(check("github", "https://api.example.com/mcp").is_ok() && check("home", "http://192.168.1.5:8123/mcp").is_ok());
        for (n, u) in [("github", "http://api.example.com/mcp"), ("a/b", "https://x.y"), ("", "https://x.y"), ("x", "https://u:p@x.y"), ("x", "ftp://x.y"), ("x", "http://1.1.1.1/mcp")] {
            assert!(check(n, u).is_err(), "{n} {u}");
        }
    }
}
