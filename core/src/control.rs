//! The control plane. It decides whether an action runs, waits for a person, or is refused,
//! and records what happened. The model can request actions; it cannot reach anything in here.
use crate::config::Config;
use crate::tools::{Check, Class, Tool};
use crate::util::{clip, data_dir, now, Res};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Acts alone; asks only for protected actions.
    Auto,
    /// Asks before every change.
    Ask,
    /// Reads only. Nothing can be changed.
    Locked,
    /// Never asks. Ends by itself, and a restart ends it too.
    Everything,
}
impl Mode {
    pub fn parse(s: &str) -> Res<Mode> {
        match s {
            "auto" => Ok(Mode::Auto),
            "ask" => Ok(Mode::Ask),
            "locked" => Ok(Mode::Locked),
            "everything" => Ok(Mode::Everything),
            _ => Err("mode must be auto, ask, locked or everything".into()),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Ask => "ask",
            Mode::Locked => "locked",
            Mode::Everything => "everything",
        }
    }
}

/// What the current conversation has been exposed to.
#[derive(Default, Clone, Copy, Debug)]
pub struct Taint {
    /// It read content written by someone other than the owner.
    pub untrusted: bool,
    /// It read the owner's private data.
    pub private: bool,
}

#[derive(PartialEq, Debug)]
pub enum Decision {
    Allow,
    Ask(String),
    Deny(String),
}

/// Tools whose effect outlasts the task. "Allow for this chat" does not cover them once outside content was read:
/// a web page could otherwise delete files, or plant software, a schedule or a memory.
const LASTING: &[&str] = &["file_trash", "app_remove", "package_install", "system_update", "schedule_add", "schedule_remove", "memory_save", "memory_forget", "calendar_remove"];

/// Pure policy, so every combination can be tested. `guard` is the tool's own reason for asking.
/// `trusted` means the owner allowed ordinary actions for this chat.
pub fn decide(mode: Mode, rule: Option<&str>, class: Class, guard: Option<String>, t: Taint, trusted: bool) -> Decision {
    if rule == Some("deny") {
        return Decision::Deny("You turned this action off in the settings.".into());
    }
    let changes = class != Class::Read;
    if mode == Mode::Locked && (changes || guard.is_some()) {
        return Decision::Deny("Optimus is locked. Nothing can be changed until you unlock it.".into());
    }
    if mode == Mode::Everything {
        return Decision::Allow;
    }
    // An owner's "allow" rule never overrides a protected action.
    if let Some(g) = guard {
        return Decision::Ask(g);
    }
    if rule == Some("ask") {
        return Decision::Ask("You asked to approve this action every time.".into());
    }
    if mode == Mode::Ask && changes && !trusted && rule != Some("allow") {
        return Decision::Ask("Approval mode is on.".into());
    }
    if class == Class::Send && (rule != Some("allow") || t.untrusted) {
        return Decision::Ask("This acts in one of your connected accounts.".into());
    }
    if class == Class::Change && t.untrusted && !trusted {
        return Decision::Ask("Optimus has read outside content in this task, so changes need your OK.".into());
    }
    // Class::App is absent on purpose: its first use in a conversation and its risky buttons always ask.
    if class == Class::Browse && t.private && !trusted {
        return Decision::Ask("Optimus has read your private data in this task and wants to use the web.".into());
    }
    Decision::Allow
}

/// One chat or agent as the control plane sees it. Exposure and stopping are tracked per scope,
/// so one agent reading a web page does not slow down or endanger another.
pub struct Scope {
    pub chat: u64,
    pub parent: Option<u64>,
    taint: Mutex<Taint>,
    /// Apps the owner let this conversation work in.
    granted: Mutex<std::collections::HashSet<String>>,
    /// The owner allowed ordinary actions in this conversation. Kept in memory only.
    trusted: AtomicBool,
    stop: AtomicBool,
}
impl Scope {
    pub fn granted(&self, app: &str) -> bool {
        self.granted.lock().unwrap().contains(app)
    }
    pub fn grant(&self, app: &str) {
        self.granted.lock().unwrap().insert(app.into());
    }
    pub fn taint(&self) -> Taint {
        *self.taint.lock().unwrap()
    }
    /// Exposure only ever grows, until the conversation itself is forgotten.
    pub fn expose(&self, t: Taint) {
        let mut m = self.taint.lock().unwrap();
        m.untrusted |= t.untrusted;
        m.private |= t.private;
    }
    pub fn forget(&self) {
        *self.taint.lock().unwrap() = Taint::default();
        self.granted.lock().unwrap().clear();
        self.trusted.store(false, SeqCst);
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(SeqCst)
    }
    pub fn resume(&self) {
        self.stop.store(false, SeqCst);
    }
}

struct Pending {
    chat: u64,
    event: Value,
    /// Whether allowing the chat would have made this question unnecessary.
    offer: bool,
    answer: Sender<bool>,
}

pub struct Control {
    pub cfg: Config,
    /// The saved mode, and until when "everything" replaces it.
    mode: Mutex<(Mode, Option<(Instant, u64)>)>,
    scopes: Mutex<HashMap<u64, Arc<Scope>>>,
    /// When the AI last clicked or typed on the screen, in milliseconds since start.
    ai_input: AtomicU64,
    born: Instant,
    next: AtomicU64,
    /// Approval numbers are short enough to read out and type.
    ticket: AtomicU64,
    subs: Mutex<Vec<Sender<Value>>>,
    pending: Mutex<HashMap<u64, Pending>>,
    journal: Mutex<()>,
}

impl Control {
    pub fn new(cfg: Config) -> Arc<Control> {
        let mode = std::fs::read_to_string(data_dir().join("mode")).ok().map_or(Mode::Auto, |s| {
            // An unreadable mode must not quietly grant more freedom.
            Mode::parse(s.trim()).unwrap_or(Mode::Ask)
        });
        Arc::new(Control {
            cfg,
            mode: Mutex::new((if mode == Mode::Everything { Mode::Ask } else { mode }, None)),
            scopes: Mutex::default(),
            ai_input: AtomicU64::new(0),
            born: Instant::now(),
            next: AtomicU64::new(now() << 12),
            ticket: AtomicU64::new(100 + std::process::id() as u64 % 900),
            subs: Mutex::default(),
            pending: Mutex::default(),
            journal: Mutex::default(),
        })
    }
    pub fn mode(&self) -> Mode {
        let m = self.mode.lock().unwrap();
        if m.1.is_some_and(|(end, _)| Instant::now() < end) { Mode::Everything } else { m.0 }
    }
    /// The mode for the owner's screen, with the time of day at which "everything" ends.
    pub fn mode_event(&self) -> Value {
        let ends = self.mode.lock().unwrap().1.filter(|(end, _)| Instant::now() < *end).map(|(_, at)| crate::schedule::clock(at));
        json!({"event": "mode", "mode": self.mode().name(), "ends": ends})
    }
    pub fn set_mode(self: &Arc<Self>, m: Mode) -> Res<()> {
        if m == Mode::Everything {
            // Never saved, so a restart cannot bring it back. The mode before it returns when the time is up.
            let long = Duration::from_secs(self.cfg.everything_s);
            let end = Instant::now() + long;
            self.mode.lock().unwrap().1 = Some((end, now() + self.cfg.everything_s));
            let c = self.clone();
            std::thread::spawn(move || {
                std::thread::sleep(long + Duration::from_millis(20));
                let over = c.mode.lock().unwrap().1.is_some_and(|(e, _)| e == end);
                if over {
                    c.emit(c.mode_event());
                }
            });
        } else {
            crate::util::write_atomic(&data_dir().join("mode"), m.name().as_bytes(), 0o600)?;
            *self.mode.lock().unwrap() = (m, None);
        }
        if m == Mode::Ask || m == Mode::Locked {
            // Being stricter again also takes back what single chats were allowed.
            self.scopes.lock().unwrap().values().for_each(|s| s.trusted.store(false, SeqCst));
        }
        if m == Mode::Locked {
            self.stop(None);
        }
        self.emit(self.mode_event());
        Ok(())
    }
    pub fn scope(&self, chat: u64, parent: Option<u64>, taint: Taint) -> Arc<Scope> {
        let s = Arc::new(Scope { chat, parent, taint: Mutex::new(taint), granted: Mutex::default(), trusted: AtomicBool::new(false), stop: AtomicBool::new(false) });
        self.scopes.lock().unwrap().insert(chat, s.clone());
        s
    }
    pub fn drop_scope(&self, chat: u64) {
        self.scopes.lock().unwrap().remove(&chat);
    }
    /// Stops one chat and the agents it started, or everything, and turns down what they were waiting for.
    pub fn stop(&self, chat: Option<u64>) {
        let hit: Vec<u64> = self.scopes.lock().unwrap().values().filter(|s| chat.is_none() || chat == Some(s.chat) || chat == s.parent)
            .map(|s| {
                s.stop.store(true, SeqCst);
                s.chat
            }).collect();
        self.pending.lock().unwrap().retain(|_, p| {
            let gone = hit.contains(&p.chat);
            if gone {
                let _ = p.answer.send(false);
            }
            !gone
        });
    }
    /// Called around every AI click or key press on the screen.
    pub fn mark_ai_input(&self) {
        self.ai_input.store(self.born.elapsed().as_millis() as u64 + 1, SeqCst);
    }
    /// True while a screen event could have come from the AI. The owner's controls ignore input then,
    /// so the AI can never approve itself or loosen its own limits by clicking.
    pub fn ai_input_recent(&self) -> bool {
        let t = self.ai_input.load(SeqCst);
        t > 0 && self.born.elapsed().as_millis() as u64 <= t + 1500
    }
    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<Value> {
        let (tx, rx) = channel();
        for p in self.pending.lock().unwrap().values() {
            let _ = tx.send(p.event.clone());
        }
        self.subs.lock().unwrap().push(tx);
        rx
    }
    pub fn emit(&self, v: Value) {
        self.subs.lock().unwrap().retain(|s| s.send(v.clone()).is_ok());
    }
    /// `chat` also allows ordinary actions for the rest of that conversation.
    pub fn answer(&self, id: u64, yes: bool, chat: bool) -> Res<()> {
        let mut q = self.pending.lock().unwrap();
        let p = q.get(&id).ok_or("That approval is no longer waiting.")?;
        if yes && chat {
            if !p.offer {
                return Err("This can only be allowed once.".into());
            }
            if let Some(s) = self.scopes.lock().unwrap().get(&p.chat) {
                s.trusted.store(true, SeqCst);
            }
        }
        let p = q.remove(&id).unwrap();
        drop(q);
        p.answer.send(yes).map_err(|_| "That approval is no longer waiting.".to_string())
    }
    pub fn waiting(&self) -> Vec<Value> {
        self.pending.lock().unwrap().values().map(|p| p.event.clone()).collect()
    }
    /// Puts an action in front of the owner. No answer in time means no.
    fn ask(&self, scope: &Scope, tool: &Tool, what: &str, why: &str, offer: bool) -> bool {
        let id = self.ticket.fetch_add(1, SeqCst);
        let (tx, rx) = channel();
        let event = json!({"event": "approval", "id": id, "chat": scope.chat, "tool": tool.name, "what": what, "why": why, "offer": offer,
            "expires": now() + self.cfg.approval_timeout_s});
        self.pending.lock().unwrap().insert(id, Pending { chat: scope.chat, event: event.clone(), offer, answer: tx });
        self.emit(event);
        let end = Instant::now() + Duration::from_secs(self.cfg.approval_timeout_s);
        let yes = loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(v) => break v && !scope.stopped(),
                Err(RecvTimeoutError::Disconnected) => break false,
                Err(RecvTimeoutError::Timeout) if scope.stopped() || Instant::now() > end => break false,
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        self.pending.lock().unwrap().remove(&id);
        self.emit(json!({"event": "answered", "id": id, "chat": scope.chat, "yes": yes}));
        yes
    }
    /// The only way to get permission to act.
    /// `direct` means the owner typed or said this exact command, so only protected actions ask.
    pub fn authorize(&self, scope: &Scope, tool: &Tool, check: Check, what: &str, direct: bool) -> Res<&'static str> {
        if scope.stopped() {
            return Err("Stopped by the owner.".into());
        }
        let rule = check.rule.as_ref().and_then(|r| self.cfg.rules.get(r)).or(self.cfg.rules.get(tool.name)).map(|s| s.as_str());
        let (taint, class, mode) = (scope.taint(), check.class.unwrap_or(tool.class), self.mode());
        let verdict = |mode: Mode, trusted: bool| {
            let trusted = trusted && !(taint.untrusted && LASTING.contains(&tool.name));
            let guard = check.why.clone().filter(|_| !(trusted && check.soft));
            match direct && !matches!(mode, Mode::Locked | Mode::Everything) && rule != Some("deny") {
                true => guard.map_or(Decision::Allow, Decision::Ask),
                false => decide(mode, rule, class, guard, taint, trusted),
            }
        };
        match verdict(mode, scope.trusted.load(SeqCst)) {
            // The log says when only a wider permission let this through.
            Decision::Allow if mode == Mode::Everything => Ok(if verdict(Mode::Auto, false) == Decision::Allow { "policy" } else { "everything" }),
            Decision::Allow => Ok(if verdict(mode, false) == Decision::Allow { "policy" } else { "chat" }),
            Decision::Deny(r) => Err(r),
            Decision::Ask(why) => {
                if self.ask(scope, tool, what, &why, verdict(mode, true) == Decision::Allow) {
                    Ok("owner")
                } else {
                    Err("The owner did not approve this. Do not try another way to do the same thing.".into())
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn record(&self, chat: u64, request: &str, tool: &str, args: &Value, by: &str, result: &Res<String>, undo: Option<Value>) {
        let _g = self.journal.lock().unwrap();
        let line = json!({"id": self.next.fetch_add(1, SeqCst), "time": now(), "chat": chat, "request": clip(request, 300), "tool": tool,
            "args": redact(args), "approved_by": by, "ok": result.is_ok(),
            "result": clip(match result { Ok(s) => s, Err(s) => s }, 200), "undo": undo});
        let path = data_dir().join("journal.jsonl");
        let write = || -> std::io::Result<()> {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::create_dir_all(data_dir())?;
            let mut f = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&path)?;
            f.write_all(format!("{line}\n").as_bytes())
        };
        if let Err(e) = write() {
            self.emit(json!({"event": "warning", "text": format!("Could not write the action log: {e}")}));
        }
    }
    pub fn history(&self) -> Vec<Value> {
        let t = std::fs::read_to_string(data_dir().join("journal.jsonl")).unwrap_or_default();
        t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }
    /// The most recent action that can still be undone. The main chat can undo any; others only their own.
    pub fn last_undoable(&self, chat: u64) -> Option<Value> {
        let h = self.history();
        let undone: Vec<u64> = h.iter().filter(|e| e["ok"] == true).filter_map(|e| e["args"]["undoes"].as_u64()).collect();
        h.into_iter().rev().find(|e| (chat == 1 || e["chat"] == chat) && e["ok"] == true && e["undo"].is_object() && !undone.contains(&e["id"].as_u64().unwrap_or(0)))
    }
}

/// Keeps passwords and typed text out of the log.
pub fn redact(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| {
                    let hide = ["password", "secret", "text", "content"].contains(&k.as_str());
                    (k.clone(), if hide && v.is_string() { json!(format!("[{} characters]", v.as_str().unwrap().chars().count())) } else { redact(v) })
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(redact).collect()),
        o => o.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: Taint = Taint { untrusted: false, private: false };
    const U: Taint = Taint { untrusted: true, private: false };
    const P: Taint = Taint { untrusted: false, private: true };
    fn asks(d: Decision) -> bool {
        matches!(d, Decision::Ask(_))
    }
    fn denies(d: Decision) -> bool {
        matches!(d, Decision::Deny(_))
    }
    #[test]
    fn ordinary_changes_run_alone_in_auto() {
        assert_eq!(decide(Mode::Auto, None, Class::Change, None, T, false), Decision::Allow);
    }
    #[test]
    fn protected_actions_always_ask_even_with_an_allow_rule() {
        assert!(asks(decide(Mode::Auto, Some("allow"), Class::Browse, Some("spends money".into()), T, false)));
        assert!(asks(decide(Mode::Auto, Some("allow"), Class::Change, None, U, false)));
    }
    #[test]
    fn outside_content_and_private_data_raise_the_bar() {
        assert!(asks(decide(Mode::Auto, None, Class::Change, None, U, false)));
        assert!(asks(decide(Mode::Auto, None, Class::Browse, None, P, false)));
        assert_eq!(decide(Mode::Auto, None, Class::Browse, None, U, false), Decision::Allow);
        assert_eq!(decide(Mode::Auto, None, Class::Read, None, U, false), Decision::Allow);
    }
    #[test]
    fn locked_and_deny_refuse_without_asking() {
        assert!(denies(decide(Mode::Locked, Some("allow"), Class::Change, None, T, false)));
        assert!(denies(decide(Mode::Locked, None, Class::Browse, Some("x".into()), T, false)));
        assert!(denies(decide(Mode::Auto, Some("deny"), Class::Read, None, T, false)));
        assert_eq!(decide(Mode::Locked, None, Class::Read, None, T, false), Decision::Allow);
    }
    #[test]
    fn ask_mode_asks_for_changes_not_reads() {
        assert!(asks(decide(Mode::Ask, None, Class::Browse, None, T, false)));
        assert_eq!(decide(Mode::Ask, None, Class::Read, None, T, false), Decision::Allow);
    }
    #[test]
    fn a_trusted_chat_still_asks_for_protected_actions() {
        for (m, c, t) in [(Mode::Auto, Class::Change, U), (Mode::Auto, Class::Browse, P), (Mode::Ask, Class::Change, T)] {
            assert!(asks(decide(m, None, c, None, t, false)));
            assert_eq!(decide(m, None, c, None, t, true), Decision::Allow);
        }
        assert!(asks(decide(Mode::Auto, None, Class::Browse, Some("spends money".into()), T, true)));
        assert!(asks(decide(Mode::Auto, None, Class::Send, None, T, true)));
        assert!(asks(decide(Mode::Auto, Some("ask"), Class::Change, None, T, true)));
        assert!(denies(decide(Mode::Locked, None, Class::Change, None, T, true)));
    }
    #[test]
    fn everything_never_asks_but_a_deny_rule_holds() {
        for c in [Class::Change, Class::Browse, Class::App, Class::Send] {
            assert_eq!(decide(Mode::Everything, Some("ask"), c, Some("spends money".into()), Taint { untrusted: true, private: true }, false), Decision::Allow);
        }
        assert!(denies(decide(Mode::Everything, Some("deny"), Class::Change, None, T, true)));
    }
    #[test]
    fn secrets_stay_out_of_the_log() {
        let r = redact(&json!({"ssid": "Home", "password": "hunter22", "a": [{"text": "hi"}]})).to_string();
        assert!(!r.contains("hunter22") && !r.contains("\"hi\"") && r.contains("Home"));
    }
}
