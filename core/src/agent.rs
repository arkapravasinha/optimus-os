//! Chats and agents. Each has its own conversation, exposure and stop switch; all share one device,
//! one browser and one control plane.
use crate::browser::Browser;
use crate::connect::Connectors;
use crate::control::{Control, Scope, Taint};
use crate::config::Model;
use crate::llm::Llm;
use crate::schedule::{Schedule, Schedules};
use crate::tools::{self, Env, Out, Timer};
use crate::util::{clip, data_dir, now, Res};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

/// The main chat always exists.
pub const MAIN: u64 = 1;
/// The main chat starts fresh after this long, so an old topic does not colour a new one.
const MAIN_MEMORY: Duration = Duration::from_secs(1800);
const BROWSER_IDLE: Duration = Duration::from_secs(600);
const KEEP_CHATS: usize = 100;
const KEEP_LINES: usize = 80;

pub struct Chat {
    pub id: u64,
    /// "main", "side", "agent" or "scheduled".
    pub kind: String,
    pub title: Mutex<String>,
    pub scope: Arc<Scope>,
    pub busy: AtomicBool,
    pub log: Mutex<Vec<Value>>,
    talk: Mutex<Talk>,
    result: Mutex<Option<Res<String>>>,
}
struct Talk {
    /// What was remembered when the conversation began. Fixed, so the service can keep its place in it.
    about: String,
    /// Service and model that wrote the conversation so far.
    by: String,
    messages: Vec<Value>,
    last: Instant,
}

pub struct Hub {
    pub ctl: Arc<Control>,
    pub browser: Mutex<Option<Browser>>,
    pub timers: Mutex<Vec<Timer>>,
    pub schedules: Schedules,
    pub calendar: crate::calendar::Calendar,
    pub connectors: Connectors,
    gate: OnceLock<u16>,
    pub llm: Llm,
    pub memory: crate::memory::Memory,
    pub voice: crate::voice::Voice,
    pub apps: crate::ax::Apps,
    pub music: crate::music::Music,
    chats: Mutex<BTreeMap<u64, Arc<Chat>>>,
    feed: Mutex<Vec<Value>>,
    next: AtomicU64,
    used: Mutex<Instant>,
}

/// Who a request comes from. Only the owner's own words may skip the exposure rules.
#[derive(Clone, Copy, PartialEq)]
enum From {
    Owner,
    Agent,
}

impl Hub {
    pub fn new(ctl: Arc<Control>) -> Arc<Hub> {
        let (mut chats, mut main) = (BTreeMap::new(), vec![]);
        let mut files: Vec<Value> = std::fs::read_dir(data_dir().join("chats")).into_iter().flatten().flatten()
            .filter_map(|f| serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()).collect();
        files.sort_by_key(|v: &Value| v["id"].as_u64());
        for v in files {
            let id = v["id"].as_u64().unwrap_or(0);
            let log = v["log"].as_array().cloned().unwrap_or_default();
            if id <= MAIN {
                main = log;
                continue;
            }
            // What an old chat had read is unknown, so it is treated as exposed to everything.
            let scope = ctl.scope(id, None, Taint { untrusted: true, private: true });
            chats.insert(id, Arc::new(Chat::new(id, v["kind"].as_str().unwrap_or("side"), v["title"].as_str().unwrap_or("Chat"), scope, log)));
        }
        let next = chats.keys().max().copied().unwrap_or(MAIN) + 1;
        chats.insert(MAIN, Arc::new(Chat::new(MAIN, "main", "Main", {
            let old = std::fs::metadata(data_dir().join("chats/1.json")).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|t| t > MAIN_MEMORY);
            if old && main.last().is_some_and(|e| e["kind"] != "break") {
                main.push(json!({"kind": "break", "text": ""}));
            }
            // Words from a moment ago may quote things that were read then.
            let t = !old && !main.is_empty();
            ctl.scope(MAIN, None, Taint { untrusted: t, private: t })
        }, main)));
        let feed = std::fs::read(data_dir().join("feed.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let feed: Vec<Value> = feed;
        let feed_top = feed.iter().filter_map(|i| i["id"].as_u64()).max().unwrap_or(0);
        let calendar = crate::calendar::Calendar::load().unwrap_or_else(|e| {
            eprintln!("{e}");
            crate::calendar::Calendar::empty()
        });
        let hub = Arc::new(Hub {
            calendar,
            llm: Llm::new(ctl.cfg.clone()),
            memory: crate::memory::Memory::load(),
            voice: Default::default(),
            apps: Default::default(),
            browser: Mutex::default(),
            timers: Mutex::default(),
            schedules: Schedules::load(),
            connectors: Connectors::load(),
            gate: OnceLock::new(),
            chats: Mutex::new(chats),
            feed: Mutex::new(feed),
            next: AtomicU64::new(next.max(feed_top + 1)),
            used: Mutex::new(Instant::now()),
            music: crate::music::Music::load(&ctl.cfg.music),
            ctl,
        });
        let h = hub.clone();
        std::thread::spawn(move || h.clock());
        crate::voice::start(&hub);
        hub
    }
    /// Timers, schedules and clean-up, all from one thread.
    fn clock(self: Arc<Self>) {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let t = now();
            let mut done = vec![];
            self.timers.lock().unwrap().retain(|x| {
                if x.at <= t {
                    done.push(x.label.clone());
                }
                x.at > t
            });
            for l in done {
                self.ctl.emit(json!({"event": "alert", "text": format!("{l} is done.")}));
                self.post("alert", &l, "Time is up.", 0);
            }
            // Events have minutes, so looking every other second is plenty.
            if t % 2 == 0 {
                for r in self.calendar.due() {
                    self.ctl.emit(json!({"event": "alert", "text": format!("{}. {}", r.title, r.text)}));
                    self.post("calendar", &r.title, &r.text, 0);
                }
            }
            for s in self.schedules.due() {
                self.run_schedule(&s);
            }
            if self.used.lock().unwrap().elapsed() > BROWSER_IDLE && !self.any_busy() && !self.music.needs_browser() {
                self.browser.lock().unwrap_or_else(|p| p.into_inner()).take();
            }
        }
    }
    pub fn gate(&self) -> Res<u16> {
        if let Some(p) = self.gate.get() {
            return Ok(*p);
        }
        let p = crate::gate::start(self.ctl.cfg.browser.allow_private.clone())?;
        Ok(*self.gate.get_or_init(|| p))
    }
    pub fn changed(&self, what: &str) {
        self.ctl.emit(json!({"event": "changed", "what": what}));
    }
    fn any_busy(&self) -> bool {
        self.chats.lock().unwrap().values().any(|c| c.busy.load(SeqCst))
    }
    fn working(&self) -> usize {
        self.chats.lock().unwrap().values().filter(|c| matches!(c.kind.as_str(), "agent" | "scheduled") && c.busy.load(SeqCst)).count()
    }
    pub fn chat(&self, id: u64) -> Res<Arc<Chat>> {
        self.chats.lock().unwrap().get(&id).cloned().ok_or("That chat is closed.".into())
    }

    // Feed

    pub fn post(&self, kind: &str, title: &str, text: &str, chat: u64) {
        let item = json!({"id": self.next.fetch_add(1, SeqCst), "time": now(), "kind": kind, "title": title, "text": clip(text, 1500), "chat": chat});
        let mut f = self.feed.lock().unwrap();
        f.push(item);
        let extra = f.len().saturating_sub(60);
        f.drain(..extra);
        let _ = crate::util::write_atomic(&data_dir().join("feed.json"), json!(*f).to_string().as_bytes(), 0o600);
        drop(f);
        self.changed("feed");
    }
    pub fn feed(&self) -> Vec<Value> {
        self.feed.lock().unwrap().iter().rev().map(|i| {
            let mut i = i.clone();
            i["when"] = json!(crate::schedule::when(i["time"].as_u64().unwrap_or(0)));
            i
        }).collect()
    }
    pub fn dismiss(&self, id: u64) {
        let mut f = self.feed.lock().unwrap();
        f.retain(|i| i["id"] != id);
        let _ = crate::util::write_atomic(&data_dir().join("feed.json"), json!(*f).to_string().as_bytes(), 0o600);
        drop(f);
        self.changed("feed");
    }

    // Chats

    pub fn new_chat(&self, kind: &str, title: &str, parent: Option<u64>, taint: Taint) -> Arc<Chat> {
        let id = self.next.fetch_add(1, SeqCst);
        let c = Arc::new(Chat::new(id, kind, &clip(title.trim(), 60), self.ctl.scope(id, parent, taint), vec![]));
        let mut m = self.chats.lock().unwrap();
        m.insert(id, c.clone());
        let old: Vec<u64> = m.values().filter(|c| c.id != MAIN && c.id != id && !c.busy.load(SeqCst)).map(|c| c.id).take(m.len().saturating_sub(KEEP_CHATS)).collect();
        drop(m);
        old.into_iter().for_each(|i| drop(self.close(i)));
        self.changed("chats");
        c
    }
    pub fn close(&self, id: u64) -> Res<()> {
        if id == MAIN {
            // The main chat cannot be closed, only started over. What was said moves to the list of chats.
            let c = self.chat(MAIN)?;
            let mut t = c.talk.try_lock().map_err(|_| "Stop the main chat first.")?;
            t.messages.clear();
            let said = std::mem::take(&mut *c.log.lock().unwrap());
            c.scope.forget();
            c.save();
            if let Some(first) = said.iter().find(|e| e["kind"] == "you") {
                // It may quote anything it had read, just like a chat from before a restart.
                let old = self.new_chat("side", first["text"].as_str().unwrap_or("Chat"), None, Taint { untrusted: true, private: true });
                *old.log.lock().unwrap() = said;
                old.save();
            }
        } else {
            self.ctl.stop(Some(id));
            self.chats.lock().unwrap().remove(&id).ok_or("That chat is closed.")?;
            self.ctl.drop_scope(id);
            let _ = std::fs::remove_file(data_dir().join("chats").join(format!("{id}.json")));
        }
        self.leave_browser(id);
        self.changed("chats");
        Ok(())
    }
    fn leave_browser(&self, id: u64) {
        if let Some(b) = self.browser.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            b.leave(id);
        }
    }
    pub fn list(&self) -> Vec<Value> {
        self.chats.lock().unwrap().values().rev().map(|c| {
            let log = c.log.lock().unwrap();
            let last = log.iter().rev().find(|l| l["kind"] != "step").map(|l| clip(l["text"].as_str().unwrap_or(""), 140)).unwrap_or_default();
            json!({"id": c.id, "kind": c.kind, "title": *c.title.lock().unwrap(), "busy": c.busy.load(SeqCst), "last": last})
        }).collect()
    }
    pub fn list_text(&self) -> String {
        self.list().iter().filter(|c| c["id"] != MAIN).map(|c| format!("{}: {} ({}){}", c["id"], c["title"].as_str().unwrap_or(""), c["kind"].as_str().unwrap_or(""), if c["busy"] == true { ", working" } else { "" })).collect::<Vec<_>>().join("\n")
    }

    // Agents

    /// An agent starts with everything its parent was exposed to, because the parent wrote its task.
    pub fn start_agent(self: &Arc<Self>, parent: &Scope, title: &str, task: &str) -> Res<u64> {
        if self.chat(parent.chat)?.kind == "agent" {
            return Err("An agent cannot start more agents. Do this part yourself.".into());
        }
        if task.trim().is_empty() {
            return Err("The agent needs a task.".into());
        }
        if self.working() >= self.ctl.cfg.max_agents {
            return Err(format!("{} agents are already working. Wait for one to finish.", self.ctl.cfg.max_agents));
        }
        let c = self.new_chat("agent", title, Some(parent.chat), parent.taint());
        let id = c.id;
        self.background(c, task.into());
        Ok(id)
    }
    pub fn run_schedule(self: &Arc<Self>, s: &Schedule) {
        if self.working() >= self.ctl.cfg.max_agents {
            self.post("failed", &s.title, "Skipped this time, because too many agents were working.", 0);
            return;
        }
        let c = self.new_chat("scheduled", &s.title, None, Taint { untrusted: s.untrusted, private: s.private });
        self.background(c, s.task.clone());
        self.changed("schedules");
    }
    fn background(self: &Arc<Self>, c: Arc<Chat>, task: String) {
        // Marked before the thread starts, so a wait right after it cannot miss it.
        c.busy.store(true, SeqCst);
        let h = self.clone();
        std::thread::spawn(move || {
            let r = h.turn(&c, &task, From::Agent);
            let title = c.title.lock().unwrap().clone();
            match &r {
                Ok(t) => h.post("result", &title, t, c.id),
                Err(t) => h.post("failed", &title, t, c.id),
            }
            h.leave_browser(c.id);
            *c.result.lock().unwrap() = Some(r);
        });
    }
    /// Results carry the agent's exposure back to whoever reads them.
    pub fn wait_agents(&self, me: &Scope, ids: &[u64]) -> Res<(String, Taint)> {
        let mine: Vec<Arc<Chat>> = ids.iter().map(|i| self.chat(*i)).collect::<Res<_>>()?;
        if mine.is_empty() || mine.iter().any(|c| c.scope.parent != Some(me.chat)) {
            return Err("Give the numbers of agents you started.".into());
        }
        let end = Instant::now() + Duration::from_secs(1200);
        while mine.iter().any(|c| c.result.lock().unwrap().is_none()) {
            if me.stopped() {
                return Err("Stopped by the owner.".into());
            }
            if Instant::now() > end {
                return Err("The agents are still working. Their results will appear in the feed.".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut t = Taint::default();
        let text = mine.iter().map(|c| {
            let x = c.scope.taint();
            t.untrusted |= x.untrusted;
            t.private |= x.private;
            let r = c.result.lock().unwrap();
            format!("Agent {} ({}):\n{}", c.id, c.title.lock().unwrap(), match r.as_ref().unwrap() { Ok(s) => s.clone(), Err(e) => format!("Failed: {e}") })
        }).collect::<Vec<_>>().join("\n\n");
        Ok((text, t))
    }

    // Turns

    /// A request typed or spoken by the owner.
    pub fn ask(self: &Arc<Self>, id: u64, text: &str) -> Res<String> {
        let c = self.chat(id)?;
        self.turn(&c, text, From::Owner)
    }
    fn turn(self: &Arc<Self>, c: &Arc<Chat>, text: &str, from: From) -> Res<String> {
        let mut talk = match c.talk.try_lock() {
            Ok(t) => t,
            Err(TryLockError::Poisoned(p)) => {
                // A crash mid-turn may have left half an exchange behind.
                let mut t = p.into_inner();
                t.messages.clear();
                c.talk.clear_poison();
                t
            }
            Err(TryLockError::WouldBlock) => return Err("This chat is busy with another request. Stop it first, or use a side chat.".into()),
        };
        c.scope.resume();
        c.busy.store(true, SeqCst);
        *self.used.lock().unwrap() = Instant::now();
        if c.id == MAIN && talk.last.elapsed() > MAIN_MEMORY {
            talk.messages.clear();
            c.scope.forget();
            c.say(&self.ctl, "break", "", json!({"event": "break"}));
        }
        c.say(&self.ctl, "you", text, json!({"event": "start"}));
        let env = Env { hub: self.clone(), scope: c.scope.clone() };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match crate::fast::parse(text) {
            Some(("undo", _)) if from == From::Owner => self.undo(&env, c),
            Some((tool, args)) if tool != "undo" => self.act(&env, c, text, tool, &args, from == From::Owner).map(|o| o.text),
            _ => self.think(&env, c, &mut talk, text),
        })).unwrap_or_else(|_| {
            talk.messages.clear();
            Err("Something went wrong inside Optimus. This chat was started over.".into())
        });
        talk.last = Instant::now();
        *self.used.lock().unwrap() = Instant::now();
        c.busy.store(false, SeqCst);
        drop(talk);
        match &r {
            Ok(t) => {
                self.memory.keep_talk(c.id, &c.title.lock().unwrap(), text, t);
                c.say(&self.ctl, "answer", t, json!({"event": "done"}))
            }
            Err(t) => c.say(&self.ctl, "bad", t, json!({"event": "failed"})),
        }
        c.save();
        r
    }
    fn undo(&self, env: &Env, c: &Chat) -> Res<String> {
        let e = self.ctl.last_undoable(c.id).ok_or("There is nothing to undo.")?;
        let (tool, args) = (e["undo"]["tool"].as_str().unwrap_or("").to_string(), e["undo"]["args"].clone());
        let r = self.act(env, c, "undo", &tool, &args, true).map(|o| o.text);
        // Marks the original as undone, so a second "undo" goes one step further back.
        self.ctl.record(c.id, "undo", "undo", &json!({"undoes": e["id"]}), "owner", &r, None);
        r.map(|t| format!("Undone. {t}"))
    }
    /// A button on the owner's screen, such as a volume control.
    pub fn press(self: &Arc<Self>, name: &str, args: &Value) -> Res<String> {
        let scope = self.ctl.scope(0, None, Taint::default());
        let c = Chat::new(0, "main", "", scope.clone(), vec![]);
        self.act(&Env { hub: self.clone(), scope }, &c, "button", name, args, true).map(|o| o.text)
    }
    /// Every action, from any source, passes through here.
    fn act(&self, env: &Env, c: &Chat, request: &str, name: &str, args: &Value, direct: bool) -> Res<Out> {
        let t = tools::find(name).filter(|t| direct || !t.hidden).ok_or(format!("There is no tool called {name}."))?;
        tools::validate(t, args)?;
        let check = (t.check)(env, args)?;
        let (what, seen) = (tools::describe(t, args, &check.seen), check.seen.clone());
        let line = what.lines().next().unwrap_or("").to_string();
        let by = match self.ctl.authorize(&c.scope, t, check, &what, direct) {
            Ok(by) => by,
            Err(e) => {
                c.say(&self.ctl, "step", &format!("Not allowed: {line}"), json!({"event": "step", "state": "refused", "tool": name, "what": what}));
                self.ctl.record(c.id, request, name, args, "nobody", &Err(e.clone()), None);
                return Err(e);
            }
        };
        c.say(&self.ctl, "step", &line, json!({"event": "step", "state": "running", "tool": name, "what": what}));
        let r = (t.run)(env, args, &seen);
        // Error messages can quote a page too, so exposure counts either way.
        c.scope.expose(Taint { untrusted: t.untrusted, private: t.private });
        if let Ok(o) = &r {
            c.scope.expose(o.taint);
        }
        let short = match &r {
            Ok(_) if t.untrusted || t.private => Ok("ok".to_string()),
            Ok(o) => Ok(o.text.clone()),
            Err(e) => Err(e.clone()),
        };
        self.ctl.record(c.id, request, name, args, by, &short, r.as_ref().ok().and_then(|o| o.undo.clone()).filter(|_| request != "undo"));
        self.ctl.emit(json!({"event": "step", "chat": c.id, "state": if r.is_ok() { "done" } else { "failed" }, "tool": name, "what": what,
            "text": clip(match &short { Ok(s) => s, Err(s) => s }, 200)}));
        r
    }
    fn think(&self, env: &Env, c: &Chat, talk: &mut Talk, text: &str) -> Res<String> {
        let model = self.llm.models.current();
        let by = format!("{} {}", model.key, model.name);
        let messages = &mut talk.messages;
        if talk.by != by {
            // Another model cannot use these private working notes.
            for m in messages.iter_mut().filter(|m| m["role"] == "assistant") {
                if let Some(b) = m["content"].as_array_mut() {
                    b.retain(|b| matches!(b["type"].as_str(), Some("text" | "tool_use")));
                }
            }
            talk.by = by;
        }
        if messages.is_empty() {
            talk.about = self.memory.along();
            messages.extend(c.recall());
        }
        let keep = messages.len();
        messages.push(json!({"role": "user", "content": text}));
        let r = self.steps(env, c, &model, &talk.about, messages, text);
        if r.is_err() {
            // Drops an unfinished exchange, so the next request starts from a valid conversation.
            // What was read stays counted: forgetting text does not make later actions safer.
            messages.truncate(keep);
        }
        r
    }
    fn steps(&self, env: &Env, c: &Chat, model: &Model, about: &str, messages: &mut Vec<Value>, text: &str) -> Res<String> {
        for _ in 0..self.ctl.cfg.max_steps {
            if c.scope.stopped() {
                return Err("Stopped.".into());
            }
            let (mut wait, mut sent) = (String::new(), None::<Instant>);
            let reply = self.llm.send(model, about, messages, &mut |t| {
                wait += t;
                // Many tiny pieces are joined, so the screen redraws about 25 times a second at most.
                if !wait.is_empty() && sent.is_none_or(|s| s.elapsed() > Duration::from_millis(40)) {
                    self.ctl.emit(json!({"event": "delta", "chat": c.id, "text": std::mem::take(&mut wait)}));
                    sent = Some(Instant::now());
                }
                !c.scope.stopped()
            })?;
            if c.scope.stopped() {
                return Err("Stopped.".into());
            }
            let words = reply.content.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
            messages.push(json!({"role": "assistant", "content": reply.content.clone()}));
            if !reply.tools {
                return Ok(words);
            }
            if !words.is_empty() {
                c.say(&self.ctl, "step", &words, json!({"event": "note"}));
            }
            let mut results = vec![];
            for b in reply.content.iter().filter(|b| b["type"] == "tool_use") {
                let name = b["name"].as_str().unwrap_or("");
                let r = self.act(env, c, text, name, &b["input"], false);
                let mut outside = tools::find(name).is_some_and(|t| t.untrusted);
                let (body, bad, img) = match r {
                    Ok(o) => {
                        outside |= o.taint.untrusted;
                        (o.text, false, o.image)
                    }
                    Err(e) => (e, true, None),
                };
                let mut k = vec![json!({"type": "text", "text": if outside { fence(&body) } else { body }})];
                if let Some((mime, data)) = img {
                    k.push(json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}}));
                }
                results.push(json!({"type": "tool_result", "tool_use_id": b["id"], "content": k, "is_error": bad}));
            }
            messages.push(json!({"role": "user", "content": results}));
        }
        Err("This took too many steps, so it was stopped. Try a smaller request.".into())
    }
}

impl Chat {
    fn new(id: u64, kind: &str, title: &str, scope: Arc<Scope>, log: Vec<Value>) -> Chat {
        Chat { id, kind: kind.into(), title: Mutex::new(title.into()), scope, busy: AtomicBool::new(false), log: Mutex::new(log),
            talk: Mutex::new(Talk { about: String::new(), by: String::new(), messages: vec![], last: Instant::now() }), result: Mutex::default() }
    }
    /// Adds a line to the visible conversation and tells every screen about it.
    fn say(&self, ctl: &Control, kind: &str, text: &str, mut event: Value) {
        let mut l = self.log.lock().unwrap();
        l.push(json!({"kind": kind, "text": clip(text, 6000)}));
        let extra = l.len().saturating_sub(KEEP_LINES);
        l.drain(..extra);
        event["chat"] = json!(self.id);
        event["text"] = json!(text);
        ctl.emit(event);
    }
    fn save(&self) {
        if self.id >= MAIN {
            let v = json!({"id": self.id, "kind": self.kind, "title": *self.title.lock().unwrap(), "log": *self.log.lock().unwrap()});
            let _ = crate::util::write_atomic(&data_dir().join("chats").join(format!("{}.json", self.id)), v.to_string().as_bytes(), 0o600);
        }
    }
    /// After a restart, an old chat continues from what was said, without the working details.
    fn recall(&self) -> Vec<Value> {
        let l = self.log.lock().unwrap();
        let mut out: Vec<Value> = vec![];
        // Nothing before a break comes back, because what was read then is no longer counted.
        let from = l.iter().rposition(|e| e["kind"] == "break").map_or(0, |i| i + 1);
        for e in &l[from..] {
            match e["kind"].as_str() {
                Some("you") if out.len() % 2 == 1 => *out.last_mut().unwrap() = json!({"role": "user", "content": e["text"]}),
                Some("you") => out.push(json!({"role": "user", "content": e["text"]})),
                Some("answer") if out.len() % 2 == 1 => out.push(json!({"role": "assistant", "content": e["text"]})),
                _ => {}
            }
        }
        // The current request is already the last line and is added by the caller.
        out.truncate(out.len() / 2 * 2);
        out
    }
}

/// Marks outside text, and stops it from closing the marker itself.
fn fence(s: &str) -> String {
    let safe = s.replace("outside_content", "outside content");
    format!("<outside_content>\n{safe}\n</outside_content>")
}
