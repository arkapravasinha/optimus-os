//! The browser the AI uses. Pages become short numbered lists the model can act on, and
//! screenshots cover what a list cannot show.
use crate::cdp::{check_url, Cdp, Page};
use crate::config::Config;
use crate::util::{data_dir, Res};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Browser {
    cdp: Cdp,
    /// The chat whose tabs are in use.
    owner: u64,
    front: u64,
    /// The last page list of each chat. Numbers are only valid inside it.
    views: HashMap<u64, View>,
}
/// A page and the pages embedded in it, each with a script context the page cannot see.
#[derive(Clone)]
struct View {
    page: String,
    frames: Vec<Frame>,
}
#[derive(Clone)]
struct Frame {
    /// Empty for the page itself.
    id: String,
    session: String,
    ctx: i64,
    /// Number of its first control.
    base: u64,
}

/// Words on a button that mean money, messages to people, commitments, or lost data.
const RISKY: &[&str] = &[
    "buy", "purchase", "pay", "checkout", "order", "subscribe", "donate", "transfer", "withdraw", "bid", "book", "send", "post", "publish",
    "tweet", "reply", "comment", "share", "invite", "submit", "delete", "remove", "erase", "deactivate", "unsubscribe", "confirm", "authorize",
    "authorise", "allow", "grant", "agree", "accept", "register", "signup", "enroll", "apply", "sign up", "create account", "place your", "check out",
];

pub fn risky(text: &str) -> Option<&'static str> {
    // Splits camelCase and punctuation so "btnBuyNow" and "check-out" are seen.
    let mut s = String::from(" ");
    let mut low = false;
    for c in text.chars() {
        if c.is_uppercase() && low {
            s.push(' ');
        }
        low = c.is_lowercase();
        if c.is_alphanumeric() { s.extend(c.to_lowercase()) } else { s.push(' ') }
    }
    s.push(' ');
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = format!(" {s} ");
    RISKY.iter().find(|w| s.contains(&format!(" {w} "))).copied()
}

/// Why a click needs the owner's approval, judged from the real element and not the model's description.
pub fn click_guard(i: &Value) -> Option<String> {
    let label = i["label"].as_str().unwrap_or("");
    if i["frame"] == true {
        return Some("This click lands in content embedded from another site, which Optimus cannot inspect.".into());
    }
    let is_nav = i["tag"] == "a" && i["href"].as_str().is_some_and(|h| h.starts_with("http")) && i["role"] != "button";
    // Opening an article titled "How to buy a house" is not buying one; short link labels are actions.
    if !(is_nav && label.split_whitespace().count() > 3) {
        if let Some(w) = risky(&format!("{label} {}", if is_nav { "" } else { i["hints"].as_str().unwrap_or("") })) {
            return Some(format!("The word \"{w}\" suggests this may spend, send, agree to or delete something."));
        }
    }
    if i["submits"] == true && i["form"]["method"] == "post" && i["search"] != true {
        return Some(format!("{label:?} sends a form to the website."));
    }
    None
}

pub fn enter_guard(i: &Value) -> Option<String> {
    if i.is_null() || i["search"] == true && i["form"]["method"] != "post" {
        return None;
    }
    if i["frame"] == true {
        return Some("This key goes to content embedded from another site.".into());
    }
    if matches!(i["tag"].as_str(), Some("a" | "button")) || i["type"] == "submit" || i["role"] == "button" {
        return click_guard(i);
    }
    if i["tag"] == "input" && i["form"]["method"] == "get" {
        return None;
    }
    Some("Pressing Enter here may send what was typed.".into())
}

impl Browser {
    pub fn start(cfg: &Config, gate: u16) -> Res<Browser> {
        let bin = ["/usr/lib/chromium/chromium", "/usr/bin/chromium"].into_iter().find(|p| std::path::Path::new(p).exists()).ok_or("Chromium is not installed.")?;
        let dir = data_dir().join("browser");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let screen = std::env::var("WAYLAND_DISPLAY").is_ok();
        let mut args: Vec<String> = [
            "--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-sync",
            "--disable-background-networking", "--disable-component-update", "--disable-breakpad", "--disable-default-apps", "--password-store=basic",
            "--renderer-process-limit=4", "--disk-cache-size=52428800", "--js-flags=--max-old-space-size=256", "--window-size=1200,780",
        ].map(String::from).to_vec();
        args.push(format!("--user-data-dir={}", dir.display()));
        args.push(format!("--proxy-server=socks5://127.0.0.1:{gate}"));
        args.push("--proxy-bypass-list=<-loopback>".into());
        args.push("--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into());
        if crate::tools::theme() == "dark" {
            args.push("--force-dark-mode".into());
        }
        args.push(if screen { "--ozone-platform=wayland" } else { "--headless=new" }.into());
        args.push("about:blank".into());
        // A short list, so keys or tokens in our own environment never reach the browser.
        let envs = ["HOME", "PATH", "LANG", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"]
            .iter().filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v))).collect::<Vec<_>>();
        let cdp = Cdp::launch(bin, &args, &envs, cfg.browser.allow_private.clone())?;
        cdp.call(None, "Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}))?;
        cdp.call(None, "Browser.setDownloadBehavior", json!({"behavior": "deny"}))?;
        let b = Browser { cdp, owner: 0, front: 0, views: HashMap::new() };
        let end = Instant::now() + Duration::from_secs(15);
        while b.cdp.state(|s| s.pages.is_empty()) {
            if Instant::now() > end {
                return Err("The browser started but showed no page.".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(b)
    }
    pub fn alive(&self) -> bool {
        self.cdp.alive()
    }
    /// Points the browser at one chat's own tabs, opening its first one if asked to.
    pub fn enter(&mut self, chat: u64, create: bool) -> Res<()> {
        self.owner = chat;
        self.cdp.state(|s| s.acting = chat);
        if self.mine().is_empty() {
            if !create {
                return Err("No page is open.".into());
            }
            // The empty tab the browser started with goes to the first chat that needs one.
            let free = self.cdp.state(|s| s.pages.iter_mut().find(|p| p.owner == 0).map(|p| p.owner = chat).is_some());
            if !free {
                self.cdp.call(None, "Target.createTarget", json!({"url": "about:blank"}))?;
                let end = Instant::now() + Duration::from_secs(5);
                while self.mine().is_empty() {
                    if Instant::now() > end {
                        return Err("A new tab did not open.".into());
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        if self.front != chat {
            self.call("Page.bringToFront", json!({}))?;
            self.front = chat;
        }
        Ok(())
    }
    /// Closes a chat's tabs. One empty tab stays, because the browser ends with its last tab.
    pub fn leave(&mut self, chat: u64) {
        self.views.remove(&chat);
        self.owner = chat;
        for p in self.mine() {
            if self.cdp.state(|s| s.pages.len()) > 1 {
                let _ = self.cdp.call(None, "Target.closeTarget", json!({"targetId": p.target}));
                self.cdp.state(|s| s.pages.retain(|x| x.target != p.target));
            } else {
                let _ = self.cdp.call(Some(&p.session), "Page.navigate", json!({"url": "about:blank"}));
                self.cdp.state(|s| s.pages.iter_mut().for_each(|x| x.owner = 0));
            }
        }
        self.front = 0;
    }
    fn mine(&self) -> Vec<Page> {
        self.cdp.state(|s| s.pages.iter().filter(|p| p.owner == self.owner).cloned().collect())
    }
    fn session(&self) -> Res<String> {
        self.mine().pop().map(|p| p.session).ok_or("No page is open.".into())
    }
    fn call(&self, method: &str, params: Value) -> Res<Value> {
        self.cdp.call(Some(&self.session()?), method, params)
    }
    fn eval_in(&self, session: &str, ctx: i64, js: &str) -> Res<Value> {
        let r = self.cdp.call(Some(session), "Runtime.evaluate", json!({"contextId": ctx, "expression": js, "returnByValue": true}))?;
        match r["exceptionDetails"].is_object() {
            true => Err(format!("The page could not be read: {}", crate::util::clip(r["exceptionDetails"]["exception"]["description"].as_str().unwrap_or("script error"), 200))),
            false => Ok(r["result"]["value"].clone()),
        }
    }
    /// Prepares every frame of the page, including those from other sites that run in their own process.
    fn look(&self) -> Res<View> {
        fn walk(t: &Value, session: &str, out: &mut Vec<(String, String)>) {
            for c in t["childFrames"].as_array().into_iter().flatten() {
                out.push((c["frame"]["id"].as_str().unwrap_or("").into(), session.into()));
                walk(c, session, out);
            }
        }
        let page = self.session()?;
        let world = |id: &Value, session: &str| -> Res<i64> {
            let w = self.cdp.call(Some(session), "Page.createIsolatedWorld", json!({"frameId": id, "worldName": "optimus"}))?;
            let n = w["executionContextId"].as_i64().ok_or("The page is not ready.")?;
            self.eval_in(session, n, include_str!("browser.js"))?;
            Ok(n)
        };
        let tree = self.cdp.call(Some(&page), "Page.getFrameTree", json!({}))?;
        let mut frames = vec![Frame { id: String::new(), session: page.clone(), ctx: world(&tree["frameTree"]["frame"]["id"], &page)?, base: 0 }];
        let mut inner = vec![];
        walk(&tree["frameTree"], &page, &mut inner);
        let mut todo = vec![page.clone()];
        while let Some(s) = todo.pop() {
            for (id, session, _) in self.cdp.state(|st| st.frames.iter().filter(|f| f.2 == s).cloned().collect::<Vec<_>>()) {
                inner.push((id, session.clone()));
                if let Ok(t) = self.cdp.call(Some(&session), "Page.getFrameTree", json!({})) {
                    walk(&t["frameTree"], &session, &mut inner);
                }
                todo.push(session);
            }
        }
        // A frame that disappears meanwhile is skipped, not an error for the whole page.
        for (id, session) in inner.into_iter().take(15) {
            if let Ok(ctx) = world(&json!(id), &session) {
                frames.push(Frame { id, session, ctx, base: 0 });
            }
        }
        Ok(View { page, frames })
    }
    /// Where a frame sits inside the visible page, or nothing if it cannot be seen.
    fn offset(&self, f: &Frame) -> Option<(f64, f64)> {
        if f.id.is_empty() {
            return Some((0.0, 0.0));
        }
        let up = self.cdp.state(|s| s.frames.iter().find(|x| x.0 == f.id).cloned());
        // A frame in its own process is placed by the page around it, which may itself be placed by another.
        let host = up.as_ref().map_or(f.session.clone(), |u| u.2.clone());
        let o = self.cdp.call(Some(&host), "DOM.getFrameOwner", json!({"frameId": f.id})).ok()?;
        let b = self.cdp.call(Some(&host), "DOM.getBoxModel", json!({"backendNodeId": o["backendNodeId"]})).ok()?;
        let q = |i: usize| b["model"]["content"][i].as_f64();
        if b["model"]["width"].as_f64()? < 2.0 || b["model"]["height"].as_f64()? < 2.0 {
            return None;
        }
        let (mut x, mut y) = (q(0)?, q(1)?);
        if let Some(outer) = self.cdp.state(|s| s.frames.iter().find(|x| x.1 == host).cloned()) {
            let (a, b) = self.offset(&Frame { id: outer.0, session: outer.1, ctx: 0, base: 0 })?;
            (x, y) = (x + a, y + b);
        }
        Some((x, y))
    }
    fn view(&self) -> Res<&View> {
        let v = self.views.get(&self.owner).ok_or("Read the page first.")?;
        if v.page != self.session()? {
            return Err("A different tab is in front now. Read the page again.".into());
        }
        Ok(v)
    }
    /// Runs in the context of the last list, so a number can never point into a page that has since changed.
    fn eval(&self, js: &str) -> Res<Value> {
        let f = &self.view()?.frames[0];
        self.eval_in(&f.session, f.ctx, js).map_err(|_| "The page changed. Read it again before acting.".into())
    }
    fn locate(&self, n: u64) -> Res<(&Frame, u64)> {
        let f = self.view()?.frames.iter().rev().find(|f| f.base <= n).ok_or("Read the page first.")?;
        Ok((f, n - f.base))
    }
    /// Calls a page helper for one numbered control, in whichever frame it lives.
    fn on(&self, n: u64, func: &str, more: &str) -> Res<Value> {
        let (f, i) = self.locate(n)?;
        self.eval_in(&f.session, f.ctx, &format!("__optimus.{func}({i}{more})")).map_err(|_| "The page changed. Read it again before acting.".into())
    }
    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(120));
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            let r = self.call("Runtime.evaluate", json!({"expression": "document.readyState", "returnByValue": true}));
            if matches!(&r, Ok(v) if v["result"]["value"] == "complete") {
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    pub fn read(&mut self) -> Res<String> {
        let mut last = String::new();
        for _ in 0..3 {
            match self.snap() {
                Ok(v) if v.is_object() => return Ok(self.render(&v)),
                Ok(_) => last = "The page is empty.".into(),
                Err(e) => last = e,
            }
            self.settle();
        }
        Err(last)
    }
    /// One list for the page and everything embedded in it.
    fn snap(&mut self) -> Res<Value> {
        let mut v = self.look()?;
        let mut all = self.eval_in(&v.page, v.frames[0].ctx, "__optimus.snap(150,0,9000)")?;
        if !all.is_object() {
            return Ok(all);
        }
        let mut base = all["els"].as_array().map_or(0, |a| a.len()) as u64;
        let mut keep = vec![v.frames[0].clone()];
        for mut f in v.frames.drain(1..) {
            if self.offset(&f).is_none() {
                continue;
            }
            let Ok(x) = self.eval_in(&f.session, f.ctx, &format!("__optimus.snap(40,{base},1500)")) else { continue };
            let n = x["els"].as_array().map_or(0, |a| a.len());
            if n == 0 && x["text"].as_str().unwrap_or("").trim().is_empty() {
                continue;
            }
            let title = format!("Embedded from {}:", x["site"].as_str().filter(|s| !s.is_empty()).unwrap_or("this page"));
            let mut lines = vec![json!(title)];
            lines.extend(x["els"].as_array().cloned().unwrap_or_default());
            all["inner"].as_array_mut().unwrap().push(json!({"lines": lines, "text": x["text"]}));
            f.base = base;
            base += n as u64;
            keep.push(f);
        }
        v.frames = keep;
        self.views.insert(self.owner, v);
        Ok(all)
    }
    fn render(&self, v: &Value) -> String {
        let (notes, tabs) = (self.cdp.state(|s| std::mem::take(&mut s.notes)), self.mine().len());
        let mut o = String::new();
        for n in notes {
            o += &format!("Notice: {n}\n");
        }
        o += &format!("Page: {}\nAddress: {}\nTabs open: {tabs}. Scrolled {} of {}.\n", v["title"].as_str().unwrap_or(""), v["url"].as_str().unwrap_or(""), v["scroll"][0], v["scroll"][1]);
        o += "\nControls:\n";
        for e in v["els"].as_array().into_iter().flatten() {
            o += e.as_str().unwrap_or("");
            o.push('\n');
        }
        if v["more"].as_u64() > Some(0) {
            o += &format!("({} more controls not listed)\n", v["more"]);
        }
        for f in v["inner"].as_array().into_iter().flatten() {
            for l in f["lines"].as_array().into_iter().flatten() {
                o += &format!("{}\n", l.as_str().unwrap_or(""));
            }
            o += &format!("{}\n", crate::util::clip(f["text"].as_str().unwrap_or(""), 1500));
        }
        o += &format!("\nText:\n{}{}", v["text"].as_str().unwrap_or(""), if v["cut"] == true { "\n[more text below; scroll or search]" } else { "" });
        o
    }
    pub fn open(&mut self, url: &str, allow: &[String]) -> Res<String> {
        check_url(url, allow)?;
        let r = self.call("Page.navigate", json!({"url": url}))?;
        self.settle();
        if let Some(e) = r["errorText"].as_str() {
            let note = self.cdp.state(|s| s.notes.pop());
            return Err(note.or_else(|| crate::net::explain(e)).unwrap_or_else(|| format!("The page did not open: {e}")));
        }
        self.read()
    }
    pub fn describe(&self, n: u64) -> Res<Value> {
        match self.on(n, "describe", "")? {
            Value::Null => Err(format!("There is no control [{n}] any more. Read the page again.")),
            v => Ok(v),
        }
    }
    pub fn describe_at(&self, x: f64, y: f64) -> Res<Value> {
        self.eval(&format!("__optimus.describeAt({x},{y})"))
    }
    /// What has the keyboard, looking inside embedded pages too.
    pub fn describe_focus(&self) -> Res<Value> {
        let top = self.eval("__optimus.describeFocus()")?;
        if top["frame"] == true {
            for f in &self.view()?.frames[1..] {
                if let Ok(v) = self.eval_in(&f.session, f.ctx, "document.hasFocus() ? __optimus.describeFocus() : null") {
                    if v.is_object() && v["frame"] != true {
                        return Ok(v);
                    }
                }
            }
        }
        Ok(top)
    }
    /// Scrolls to a control and returns the point to click, unless something else covers it.
    fn aim(&self, n: u64) -> Res<(f64, f64)> {
        let covered = |by: &Value| format!("[{n}] is covered by {by}. Close that first.");
        let gone = || format!("There is no control [{n}] any more. Read the page again.");
        self.on(n, "point", "")?;
        std::thread::sleep(Duration::from_millis(40));
        let p = self.on(n, "point", "")?;
        match p["error"].as_str() {
            Some("covered") => return Err(covered(&p["by"])),
            Some(_) => return Err(gone()),
            None => {}
        }
        let f = self.locate(n)?.0.clone();
        let (dx, dy) = self.offset(&f).ok_or_else(gone)?;
        let (x, y) = (p["x"].as_f64().ok_or_else(gone)? + dx, p["y"].as_f64().ok_or_else(gone)? + dy);
        // The page around an embedded one could have put something on top of it.
        if !f.id.is_empty() && self.eval(&format!("__optimus.describeAt({x},{y})"))?["frame"] != true {
            return Err(covered(&json!("something on the page")));
        }
        Ok((x, y))
    }
    fn move_to(&self, x: f64, y: f64) -> Res<()> {
        self.call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": x, "y": y, "button": "none"})).map(|_| ())
    }
    fn press(&self, x: f64, y: f64, kind: &str) -> Res<()> {
        self.move_to(x, y)?;
        let (btn, bits) = if kind == "right" { ("right", 2) } else { ("left", 1) };
        for c in 1..=if kind == "double" { 2 } else { 1 } {
            for (t, b) in [("mousePressed", bits), ("mouseReleased", 0)] {
                self.call("Input.dispatchMouseEvent", json!({"type": t, "x": x, "y": y, "button": btn, "buttons": b, "clickCount": c}))?;
            }
        }
        Ok(())
    }
    fn unchanged(&self, n: u64, seen: &Value) -> Res<()> {
        if self.describe(n)? != *seen {
            return Err("The control changed before it could be clicked. Read the page again.".into());
        }
        Ok(())
    }
    /// `seen` is what the owner's rules were checked against. If the control changed since, nothing is clicked.
    pub fn click(&mut self, n: u64, seen: &Value, kind: &str) -> Res<String> {
        let (x, y) = self.aim(n)?;
        self.unchanged(n, seen)?;
        self.press(x, y, kind)?;
        self.settle();
        self.read()
    }
    pub fn click_at(&mut self, x: f64, y: f64, seen: &Value) -> Res<String> {
        if self.describe_at(x, y)? != *seen {
            return Err("The page changed before the click. Take another screenshot.".into());
        }
        self.press(x, y, "")?;
        self.settle();
        self.read()
    }
    pub fn hover(&mut self, n: u64) -> Res<String> {
        let (x, y) = self.aim(n)?;
        self.move_to(x, y)?;
        std::thread::sleep(Duration::from_millis(300));
        self.read()
    }
    pub fn has_text(&mut self, text: &str) -> Res<bool> {
        let v = self.look()?;
        let js = format!("(document.body?.innerText||'').toLowerCase().includes({}.toLowerCase())", json!(text));
        Ok(v.frames.iter().any(|f| self.eval_in(&f.session, f.ctx, &js).is_ok_and(|b| b == true)))
    }
    pub fn find(&mut self, text: &str) -> Res<String> {
        let v = self.look()?;
        let hits = self.eval_in(&v.page, v.frames[0].ctx, &format!("__optimus.find({})", json!(text)))?;
        let hits: Vec<&str> = hits.as_array().into_iter().flatten().filter_map(|h| h.as_str()).collect();
        if hits.is_empty() {
            return Err("That text is not on the page.".into());
        }
        let list = hits.join("\n---\n");
        Ok(format!("Found {} places:\n{list}\n\n{}", hits.len(), self.read()?))
    }
    pub fn upload(&mut self, n: u64, path: &Path, seen: &Value) -> Res<String> {
        self.unchanged(n, seen)?;
        if seen["type"] != "file" {
            return Err(format!("[{n}] is not a file field."));
        }
        if !path.is_file() {
            return Err("That file does not exist.".into());
        }
        let (f, i) = self.locate(n)?;
        let o = self.cdp.call(Some(&f.session), "Runtime.evaluate", json!({"contextId": f.ctx, "expression": format!("__optimus.get({i})")}))?;
        self.cdp.call(Some(&f.session), "DOM.setFileInputFiles", json!({"files": [path], "objectId": o["result"]["objectId"]}))?;
        self.settle();
        self.read()
    }
    /// Downloads are off except during this one approved click.
    pub fn download(&mut self, n: u64, to: &Path, seen: &Value) -> Res<String> {
        let (x, y) = self.aim(n)?;
        self.unchanged(n, seen)?;
        self.cdp.state(|s| s.downloads.clear());
        self.cdp.call(None, "Browser.setDownloadBehavior", json!({"behavior": "allow", "downloadPath": to, "eventsEnabled": true}))?;
        let clicked = self.press(x, y, "");
        let end = Instant::now() + Duration::from_secs(300);
        let mut got = None;
        while clicked.is_ok() && got.is_none() && Instant::now() < end && self.alive() {
            std::thread::sleep(Duration::from_millis(100));
            got = self.cdp.state(|s| s.downloads.pop());
            // A click that starts nothing should not hold the browser for minutes.
            if got.is_none() && end - Instant::now() < Duration::from_secs(285) && !self.cdp.state(|s| s.downloading()) {
                break;
            }
        }
        self.cdp.call(None, "Browser.setDownloadBehavior", json!({"behavior": "deny"}))?;
        clicked?;
        match got {
            Some((n, true)) => Ok(format!("Saved {n} in Downloads.")),
            Some((n, false)) => Err(format!("The download of {n} did not finish.")),
            None => Err("That did not start a download.".into()),
        }
    }
    pub fn type_text(&mut self, n: u64, text: &str) -> Res<String> {
        if self.describe(n)?["tag"] == "select" {
            return match self.on(n, "choose", &format!(",{}", json!(text)))? == true {
                true => self.read(),
                false => Err(format!("{text:?} is not one of the options.")),
            };
        }
        match self.on(n, "focus", "")?.as_str() {
            Some("ok") => {}
            Some("secret") => return Err("This is a password or payment field. Only the owner can fill it, on the screen. Ask them to, then continue.".into()),
            Some("gone") => return Err(format!("There is no control [{n}] any more. Read the page again.")),
            Some(o) => return Err(format!("[{n}] cannot be typed into: {o}.")),
            None => return Err("The page changed. Read it again.".into()),
        }
        // Text goes straight to the frame that owns the field, never to whatever else has the keyboard.
        let session = self.locate(n)?.0.session.clone();
        self.cdp.call(Some(&session), "Input.insertText", json!({"text": text}))?;
        std::thread::sleep(Duration::from_millis(150));
        self.read()
    }
    pub fn key(&mut self, key: &str) -> Res<String> {
        let (code, vk, text) = match key {
            "Enter" => ("Enter", 13, "\r"),
            "Tab" => ("Tab", 9, ""),
            "Escape" => ("Escape", 27, ""),
            "Backspace" => ("Backspace", 8, ""),
            "ArrowUp" => ("ArrowUp", 38, ""),
            "ArrowDown" => ("ArrowDown", 40, ""),
            "ArrowLeft" => ("ArrowLeft", 37, ""),
            "ArrowRight" => ("ArrowRight", 39, ""),
            _ => return Err("That key is not available.".into()),
        };
        let mut down = json!({"type": if text.is_empty() {"rawKeyDown"} else {"keyDown"}, "key": key, "code": code, "windowsVirtualKeyCode": vk});
        if !text.is_empty() {
            down["text"] = json!(text);
        }
        self.call("Input.dispatchKeyEvent", down)?;
        self.call("Input.dispatchKeyEvent", json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk}))?;
        self.settle();
        self.read()
    }
    pub fn scroll(&mut self, down: bool) -> Res<String> {
        self.call("Runtime.evaluate", json!({"expression": format!("scrollBy(0, {}innerHeight*0.85)", if down {""} else {"-"})}))?;
        std::thread::sleep(Duration::from_millis(250));
        self.read()
    }
    pub fn back(&mut self) -> Res<String> {
        let h = self.call("Page.getNavigationHistory", json!({}))?;
        let i = h["currentIndex"].as_u64().unwrap_or(0) as usize;
        let e = (i > 0).then(|| h["entries"][i - 1]["id"].clone()).ok_or("There is no earlier page.")?;
        self.call("Page.navigateToHistoryEntry", json!({"entryId": e}))?;
        self.settle();
        self.read()
    }
    pub fn tab(&mut self, n: usize, close: bool) -> Res<String> {
        let t = self.mine().get(n).cloned().ok_or(format!("There is no tab {n}."))?;
        if close {
            if self.mine().len() == 1 {
                return self.open("about:blank", &[]);
            }
            self.cdp.call(None, "Target.closeTarget", json!({"targetId": t.target}))?;
            self.cdp.state(|s| s.pages.retain(|p| p.target != t.target));
        } else {
            self.cdp.state(|s| {
                s.pages.retain(|p| p.target != t.target);
                s.pages.push(t.clone());
            });
        }
        self.call("Page.bringToFront", json!({}))?;
        self.read()
    }
    pub fn tabs(&self) -> Res<String> {
        let all = self.cdp.call(None, "Target.getTargets", json!({}))?;
        let pages = self.mine();
        Ok(pages.iter().enumerate().map(|(i, p)| {
            let t = all["targetInfos"].as_array().into_iter().flatten().find(|t| t["targetId"] == p.target).cloned().unwrap_or_default();
            format!("{i}: {} {}{}", t["title"].as_str().unwrap_or(""), t["url"].as_str().unwrap_or(""), if i + 1 == pages.len() { " (in front)" } else { "" })
        }).collect::<Vec<_>>().join("\n"))
    }
    pub fn screenshot(&mut self) -> Res<String> {
        if self.view().is_err() {
            self.snap()?;
        }
        let m = self.call("Runtime.evaluate", json!({"expression": "[innerWidth,innerHeight]", "returnByValue": true}))?;
        let (w, h) = (m["result"]["value"][0].clone(), m["result"]["value"][1].clone());
        // Scale 1 in page units keeps picture coordinates equal to click coordinates.
        let sc = self.call("Runtime.evaluate", json!({"expression": "[scrollX,scrollY]", "returnByValue": true}))?;
        let clip = json!({"x": sc["result"]["value"][0], "y": sc["result"]["value"][1], "width": w, "height": h, "scale": 1});
        let r = self.call("Page.captureScreenshot", json!({"format": "jpeg", "quality": 60, "clip": clip}))?;
        r["data"].as_str().map(String::from).ok_or("No picture was returned.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn risky_words_are_found_whole_and_in_code_names() {
        for s in ["Buy now", "btnBuyNow", "check-out", "PLACE YOUR ORDER", "Send", "Delete account", "I agree"] {
            assert!(risky(s).is_some(), "{s}");
        }
        for s in ["Bookmarks", "Payload docs", "Sender info", "Next", "Poster gallery", "Search"] {
            assert!(risky(s).is_none(), "{s}");
        }
    }
    #[test]
    fn misleading_labels_do_not_hide_a_purchase() {
        assert!(click_guard(&json!({"label": "Continue", "hints": "confirmPurchase", "tag": "button"})).is_some());
        assert!(click_guard(&json!({"label": "Go", "tag": "button", "submits": true, "form": {"method": "post"}})).is_some());
        assert!(click_guard(&json!({"label": "x", "frame": true})).is_some());
    }
    #[test]
    fn reading_and_searching_do_not_ask() {
        assert!(click_guard(&json!({"label": "How to buy a house in 2026", "tag": "a", "href": "https://x.y/z", "hints": ""})).is_none());
        assert!(click_guard(&json!({"label": "Search", "tag": "button", "submits": true, "form": {"method": "get"}, "hints": "search"})).is_none());
        assert!(enter_guard(&json!({"tag": "input", "search": true, "form": {"method": "get"}})).is_none());
        assert!(enter_guard(&json!({"tag": "textarea", "form": null})).is_some());
    }
}
