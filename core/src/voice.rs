//! Talking with Optimus. Speech goes to a service the owner chose, or is handled on the device.
//! With the wake phrase on, sound is checked on the device and nothing leaves it until the phrase is heard.
//! Approvals are never taken by voice: a video or a visitor could say yes.
use crate::agent::Hub;
use crate::models::has_key;
use crate::util::{config_dir, run, runtime_dir, write_atomic, Res};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::SeqCst};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RATE: usize = 16000;
/// 20 milliseconds of sound.
const FRAME: usize = RATE / 50;
/// (service, model that listens, model that speaks, voice) until the owner enters others.
const SERVICES: &[(&str, &str, &str, &str)] = &[
    ("openai", "gpt-transcribe", "gpt-4o-mini-tts", "alloy"),
    ("groq", "whisper-large-v3-turbo", "canopylabs/orpheus-v1-english", ""),
    ("mistral", "voxtral-mini-latest", "", ""),
    ("local", "whisper-1", "tts-1", "alloy"),
    ("custom", "", "", ""),
];
const IDLE: u8 = 0;
const LISTEN: u8 = 1;
const FINISH: u8 = 2;
const CANCEL: u8 = 3;

pub struct Voice {
    cfg: Mutex<Value>,
    ear: AtomicU8,
    /// Goes up whenever speech is cut short, so sentences already on their way are dropped.
    turn: AtomicU64,
    /// Chats whose answers are read out.
    aloud: Mutex<HashSet<u64>>,
    player: Mutex<Option<Child>>,
    say: Sender<(u64, String)>,
    inbox: Mutex<Option<Receiver<(u64, String)>>>,
}

/// Decides when someone started and stopped speaking. Adapts to the noise of the room.
pub struct Ear {
    noise: f32,
    loud: usize,
    quiet: usize,
    seen: usize,
}
#[derive(PartialEq, Debug)]
pub enum Heard {
    Waiting,
    Speech,
    End,
}
impl Default for Ear {
    fn default() -> Ear {
        Ear { noise: 120.0, loud: 0, quiet: 0, seen: 0 }
    }
}
fn rms(f: &[i16]) -> f32 {
    (f.iter().map(|s| (*s as f32).powi(2)).sum::<f32>() / f.len().max(1) as f32).sqrt()
}
impl Ear {
    pub fn hear(&mut self, frame: &[i16]) -> Heard {
        let v = rms(frame);
        self.seen += 1;
        if v > (self.noise * 3.0).max(260.0) {
            self.loud += 1;
            self.quiet = 0;
        } else {
            // Rises slowly and falls quickly, so a fan is learned but a voice is not.
            self.noise += (v - self.noise) * if v < self.noise { 0.3 } else { 0.03 };
            self.quiet += 1;
            if self.loud < 6 && self.quiet > 15 {
                self.loud = 0; // A click or a knock, not speech.
            }
        }
        match self.loud {
            0..=5 => Heard::Waiting,
            _ if self.quiet > 42 => Heard::End,
            _ => Heard::Speech,
        }
    }
}

fn wav(s: &[i16]) -> Vec<u8> {
    let n = (s.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + s.len() * 2);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend(n.to_le_bytes());
    s.iter().for_each(|x| b.extend(x.to_le_bytes()));
    b
}
/// Rate, channels and sound of a WAV file. Sizes in streamed files are often wrong, so they are not trusted.
fn unwav(b: &[u8]) -> Res<(u32, u16, &[u8])> {
    let bad = "The voice service did not return sound that can be played.";
    if b.len() < 44 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad.into());
    }
    let (mut at, mut fmt) = (12, None);
    while at + 8 <= b.len() {
        let n = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..];
        match &b[at..at + 4] {
            b"fmt " if body.len() >= 16 => {
                let g = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                if g(0) != 1 && g(0) != 0xfffe || g(14) != 16 {
                    return Err(bad.into());
                }
                fmt = Some((u32::from_le_bytes(body[4..8].try_into().unwrap()), g(2)));
            }
            b"data" => return fmt.map(|(r, c)| (r, c, &body[..n.min(body.len())])).ok_or(bad.into()),
            _ => {}
        }
        at = at.saturating_add(8).saturating_add(n).saturating_add(n & 1);
    }
    Err(bad.into())
}

/// A running microphone. Dropping it closes the microphone.
struct Mic {
    child: Child,
    rx: Receiver<Vec<i16>>,
}
impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Mic {
    fn open() -> Res<Mic> {
        match crate::tools::mic_level() {
            None => return Err("No microphone is connected.".into()),
            Some((_, true)) => return Err("The microphone is muted. Turn it on first.".into()),
            _ => {}
        }
        let mut child = Command::new("pw-record").args(["--raw", "--rate", "16000", "--channels", "1", "--format", "s16", "--latency", "20ms", "-"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| "The sound system is not available.")?;
        let mut out = child.stdout.take().unwrap();
        let (tx, rx) = sync_channel(100);
        std::thread::spawn(move || {
            let mut b = [0u8; FRAME * 2];
            while out.read_exact(&mut b).is_ok() {
                if tx.send(b.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()).is_err() {
                    break;
                }
            }
        });
        Ok(Mic { child, rx })
    }
    fn next(&self) -> Res<Vec<i16>> {
        self.rx.recv_timeout(Duration::from_secs(3)).map_err(|_| "The microphone gives no sound.".into())
    }
}
/// True while anything plays through the speakers. A video saying the wake phrase must not be obeyed.
fn playing() -> bool {
    let sub = |p: &std::path::Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    sub("/proc/asound".as_ref()).iter().filter(|p| p.to_string_lossy().contains("/card")).flat_map(|c| sub(c)).filter(|p| p.to_string_lossy().ends_with('p') && p.is_dir())
        .flat_map(|p| sub(&p)).any(|s| std::fs::read_to_string(s.join("status")).is_ok_and(|t| t.contains("RUNNING")))
}
struct Temp(std::path::PathBuf);
impl Temp {
    fn new(kind: &str, data: &[u8]) -> Res<Temp> {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = runtime_dir().join(format!("optimus-{}-{kind}", N.fetch_add(1, SeqCst)));
        write_atomic(&p, data, 0o600)?;
        Ok(Temp(p))
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap_or("")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
/// Listens for "hey Optimus" on the device. Returns where the phrase ends, in seconds.
fn woke(s: &[i16]) -> Option<f32> {
    let mut b = vec![0i16; RATE / 4];
    b.extend(&s[..s.len().min(RATE * 5 / 2)]);
    b.extend(vec![0i16; RATE]);
    let (f, d) = (Temp::new("wake.wav", &wav(&b)).ok()?, Temp::new("wake.dict", b"hey HH EY\noptimus AA P T AH M AH S\n").ok()?);
    let o = run(&["pocketsphinx_continuous", "-infile", f.path(), "-dict", d.path(), "-keyphrase", "hey optimus", "-kws_threshold", "1e-12", "-time", "yes"], 15).ok()?;
    let end = o.lines().filter(|l| l.starts_with("hey optimus")).filter_map(|l| l.split_whitespace().nth(3)?.parse::<f32>().ok()).next();
    o.contains("hey optimus").then(|| (end.unwrap_or(0.0) - 0.25).max(0.0))
}

fn clean(t: &str) -> String {
    let t = t.trim();
    // Services write the phrase in many ways, such as "Hey, Optimus!".
    let low = t.to_lowercase();
    if let Some(i) = low.find("optimus").filter(|i| *i <= 6 && low.len() == t.len()) {
        let rest = t[i + 7..].trim_start_matches([',', '.', '!', '?', ' ']);
        return rest.to_string();
    }
    t.to_string()
}
/// Takes whole sentences off the front, so reading out starts before the answer is finished.
fn sentence(b: &mut String) -> Option<String> {
    let mut last = None;
    let c: Vec<(usize, char)> = b.char_indices().collect();
    for w in c.windows(2) {
        if (matches!(w[0].1, '.' | '!' | '?' | ':' | ';') && w[1].1.is_whitespace() || w[0].1 == '\n') && w[0].0 >= 14 {
            last = Some(w[1].0);
            break;
        }
    }
    let rest = b.split_off(last?);
    Some(std::mem::replace(b, rest))
}
/// What should be said for text that was written to be read.
fn speakable(t: &str) -> String {
    t.split_whitespace().map(|w| if w.starts_with("http") { "a link" } else { w }).collect::<Vec<_>>().join(" ").replace(['*', '`', '#', '_', '|'], "")
}

impl Default for Voice {
    fn default() -> Voice {
        let cfg = std::fs::read(config_dir().join("voice.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(json!({"hear": {"service": "device"}, "say": {"service": "device"}, "aloud": "voice", "wake": false}));
        let (say, inbox) = channel();
        Voice { cfg: Mutex::new(cfg), ear: AtomicU8::new(IDLE), turn: AtomicU64::new(0), aloud: Mutex::default(), player: Mutex::default(), say, inbox: Mutex::new(Some(inbox)) }
    }
}
impl Voice {
    fn get(&self, part: &str, k: &str) -> String {
        self.cfg.lock().unwrap()[part][k].as_str().unwrap_or("").into()
    }
    pub fn wake(&self) -> bool {
        self.cfg.lock().unwrap()["wake"] == true
    }
    pub fn aloud(&self) -> String {
        self.cfg.lock().unwrap()["aloud"].as_str().unwrap_or("voice").into()
    }
    pub fn status(&self, hub: &Hub) -> Value {
        let c = self.cfg.lock().unwrap().clone();
        let services: Vec<Value> = std::iter::once(json!({"id": "device", "name": "This device", "ready": true, "hear": "", "say": "", "voice": ""})).chain(SERVICES.iter().filter_map(|s| {
            let m = hub.llm.models.service(s.0)?;
            Some(json!({"id": s.0, "name": m.1, "ready": has_key(s.0) || s.0 == "local", "hear": s.1, "say": s.2, "voice": s.3}))
        })).collect();
        json!({"event": "voice", "hear": c["hear"], "say": c["say"], "aloud": c["aloud"], "wake": c["wake"], "services": services})
    }
    fn change(&self, f: impl FnOnce(&mut Value)) -> Res<()> {
        let mut c = self.cfg.lock().unwrap();
        let mut n = c.clone();
        f(&mut n);
        write_atomic(&config_dir().join("voice.json"), n.to_string().as_bytes(), 0o600)?;
        *c = n;
        Ok(())
    }
    /// The two switches the AI may ask to change. Which service hears the owner is theirs alone.
    pub fn switches(&self, aloud: Option<&str>, wake: Option<bool>) -> Res<()> {
        self.change(|c| {
            if let Some(a) = aloud {
                c["aloud"] = json!(a);
            }
            if let Some(w) = wake {
                c["wake"] = json!(w);
            }
        })
    }
    pub fn set(&self, part: &str, service: &str, model: &str, voice: &str, key: bool) -> Res<String> {
        if !["hear", "say"].contains(&part) {
            return Err("Unknown setting.".into());
        }
        let d = SERVICES.iter().find(|s| s.0 == service);
        if service != "device" {
            let d = d.ok_or("There is no such service.")?;
            if !key && !has_key(service) && service != "local" {
                return Err("This service needs an API key.".into());
            }
            if model.trim().is_empty() && if part == "hear" { d.1 } else { d.2 }.is_empty() {
                return Err("Enter the name of the speech model.".into());
            }
        }
        self.change(|c| c[part] = json!({"service": service, "model": model.trim(), "voice": voice.trim()}))?;
        Ok(if part == "hear" { "Optimus listens this way now." } else { "Optimus speaks this way now." }.into())
    }
    fn state(&self, hub: &Hub, s: &str) {
        hub.music.duck(s != "idle");
        hub.ctl.emit(json!({"event": "voice_state", "state": s}));
    }
    /// Stops listening and speaking at once.
    pub fn hush(&self, hub: &Hub) {
        let _ = self.ear.compare_exchange(LISTEN, CANCEL, SeqCst, SeqCst);
        self.turn.fetch_add(1, SeqCst);
        self.aloud.lock().unwrap().clear();
        if let Some(p) = self.player.lock().unwrap().as_mut() {
            let _ = p.kill();
        }
        self.state(hub, "idle");
    }
    pub fn speak(&self, text: &str) {
        let t = speakable(text);
        if t.chars().any(char::is_alphanumeric) {
            let _ = self.say.send((self.turn.load(SeqCst), t));
        }
    }

    // Listening

    fn transcribe(&self, hub: &Hub, sound: &[i16]) -> Res<String> {
        let id = self.get("hear", "service");
        let data = wav(sound);
        if id == "device" || id.is_empty() {
            let f = Temp::new("said.wav", &data)?;
            return run(&["pocketsphinx_continuous", "-infile", f.path()], 60).map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).map_err(|_| "Listening on this device is not installed.".into());
        }
        let (url, key) = hub.llm.models.speech(&id)?;
        let model = Some(self.get("hear", "model")).filter(|m| !m.is_empty()).unwrap_or(SERVICES.iter().find(|s| s.0 == id).map_or("", |s| s.1).into());
        let edge = format!("optimus-{:x}", Instant::now().elapsed().as_nanos() as u64 ^ crate::util::now().rotate_left(20));
        let mut b = Vec::with_capacity(data.len() + 512);
        for (k, v) in [("model", model.as_str()), ("response_format", "json")] {
            b.extend(format!("--{edge}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").bytes());
        }
        b.extend(format!("--{edge}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
        b.extend(data);
        b.extend(format!("\r\n--{edge}--\r\n").bytes());
        let mut q = http().post(&format!("{url}/audio/transcriptions")).set("content-type", &format!("multipart/form-data; boundary={edge}"));
        if !key.is_empty() {
            q = q.set("authorization", &format!("Bearer {key}"));
        }
        let v: Value = q.send_bytes(&b).map_err(explain)?.into_json().map_err(|_| "The speech service gave an answer that makes no sense.")?;
        Ok(v["text"].as_str().unwrap_or("").trim().to_string())
    }
    /// One spoken request, from an open microphone to the finished answer. Called again while listening, it ends early.
    pub fn listen(&self, hub: &Arc<Hub>, chat: u64) -> Res<String> {
        if crate::system::locked() {
            return Err("The screen is locked.".into());
        }
        if self.ear.load(SeqCst) == LISTEN {
            self.ear.store(FINISH, SeqCst);
            return Ok("Finished listening.".into());
        }
        self.hush(hub);
        if self.ear.compare_exchange(IDLE, LISTEN, SeqCst, SeqCst).is_err() {
            return Err("Optimus is still working out what you said.".into());
        }
        let r = self.record(hub);
        self.ear.store(IDLE, SeqCst);
        let sound = match r {
            Ok(Some(s)) => s,
            Ok(None) => {
                self.state(hub, "idle");
                return Ok("Nothing was heard.".into());
            }
            Err(e) => {
                self.state(hub, "idle");
                return Err(e);
            }
        };
        self.understand(hub, chat, &sound)
    }
    fn understand(&self, hub: &Arc<Hub>, chat: u64, sound: &[i16]) -> Res<String> {
        let turn = self.turn.load(SeqCst);
        self.state(hub, "hearing");
        let t = self.transcribe(hub, sound);
        if self.turn.load(SeqCst) != turn {
            return Ok("Cancelled.".into());
        }
        self.state(hub, "idle");
        let t = clean(&t?);
        if t.is_empty() {
            return Err("I did not catch that.".into());
        }
        // The device's own ear mishears, so only commands it is certain of run by themselves.
        if matches!(self.get("hear", "service").as_str(), "" | "device") && crate::fast::parse(&t).is_none() {
            hub.ctl.emit(json!({"event": "heard", "chat": chat, "text": t}));
            return Ok("Check the text and send it.".into());
        }
        if self.aloud() != "never" {
            self.aloud.lock().unwrap().insert(chat);
        }
        hub.ask(chat, &t)
    }
    /// Nothing if nobody spoke or the owner cancelled.
    fn record(&self, hub: &Hub) -> Res<Option<Vec<i16>>> {
        let mic = Mic::open()?;
        self.state(hub, "listening");
        let (mut ear, mut all, mut top, mut n, mut from) = (Ear::default(), vec![], 0f32, 0, None);
        loop {
            let f = mic.next()?;
            top = top.max(rms(&f));
            all.extend(&f);
            n += 1;
            if n % 4 == 0 {
                let db = 20.0 * (top.max(1.0) / 32768.0).log10();
                hub.ctl.emit(json!({"event": "level", "value": ((db + 55.0) / 42.0).clamp(0.0, 1.0)}));
                top = 0.0;
            }
            let h = ear.hear(&f);
            if h == Heard::Speech && from.is_none() {
                // Keeps a little of what came before, so the first sound is not cut off.
                from = Some(all.len().saturating_sub(RATE / 2));
            }
            match self.ear.load(SeqCst) {
                CANCEL => return Ok(None),
                FINISH => return Ok(from.map(|i| all[i..].to_vec())),
                _ => {}
            }
            if h == Heard::End || all.len() > RATE * 60 {
                return Ok(from.map(|i| all[i..].to_vec()));
            }
            if from.is_none() && all.len() > RATE * 7 {
                return Ok(None);
            }
        }
    }
    /// Waits for the wake phrase. Costs almost nothing while the room is quiet.
    fn stand_by(&self, hub: &Arc<Hub>) -> Res<()> {
        let mic = Mic::open()?;
        let (mut ear, mut all) = (Ear::default(), Vec::<i16>::new());
        while self.wake() && !crate::system::locked() && self.ear.load(SeqCst) == IDLE {
            let f = mic.next()?;
            all.extend(&f);
            match ear.hear(&f) {
                Heard::Waiting => {
                    let extra = all.len().saturating_sub(RATE / 2);
                    all.drain(..extra);
                }
                Heard::Speech if all.len() < RATE * 30 => {}
                _ => {
                    let said = std::mem::take(&mut all);
                    ear = Ear { noise: ear.noise, ..Ear::default() };
                    if playing() || self.player.lock().unwrap().is_some() {
                        continue;
                    }
                    let Some(end) = woke(&said) else { continue };
                    drop(mic);
                    let rest = &said[((end * RATE as f32) as usize).min(said.len())..];
                    // "Hey Optimus, volume forty" is one breath; "Hey Optimus" alone means more is coming.
                    let mut e = Ear::default();
                    let more = rest.chunks(FRAME).filter(|f| rms(f) > (e.hear(f), e.noise * 3.0).1.max(260.0)).count() > 15;
                    let r = if more { self.understand(hub, crate::agent::MAIN, rest) } else { self.listen(hub, crate::agent::MAIN) };
                    if let Err(e) = r {
                        hub.ctl.emit(json!({"event": "alert", "quiet": true, "text": e}));
                    }
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    // Speaking

    fn synth(&self, hub: &Hub, text: &str) -> Res<Vec<u8>> {
        let id = self.get("say", "service");
        if id == "device" || id.is_empty() {
            let v = Some(self.get("say", "voice")).filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-_".contains(&b))).unwrap_or("en-us".into());
            let o = Command::new("espeak-ng").args(["-v", &v, "-s", "165", "--stdout", "--", text]).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|_| "Speaking on this device is not installed.")?;
            return Ok(o.stdout);
        }
        let (url, key) = hub.llm.models.speech(&id)?;
        let d = SERVICES.iter().find(|s| s.0 == id).ok_or("There is no such service.")?;
        let or = |k: &str, d: &str| Some(self.get("say", k)).filter(|m| !m.is_empty()).unwrap_or(d.into());
        let mut q = http().post(&format!("{url}/audio/speech"));
        if !key.is_empty() {
            q = q.set("authorization", &format!("Bearer {key}"));
        }
        let r = q.send_json(json!({"model": or("model", d.2), "voice": or("voice", d.3), "input": text, "response_format": "wav"})).map_err(explain)?;
        let mut b = vec![];
        r.into_reader().take(24 << 20).read_to_end(&mut b).map_err(|_| "The speech service stopped halfway.")?;
        Ok(b)
    }
    /// Turns sentences into sound ahead of time, so there is no gap between them.
    fn prepare(&self, hub: &Hub, inbox: Receiver<(u64, String)>, ready: SyncSender<(u64, Vec<u8>)>) {
        for (turn, text) in inbox {
            if turn != self.turn.load(SeqCst) {
                continue;
            }
            match self.synth(hub, &text) {
                Ok(b) => drop(ready.send((turn, b))),
                Err(e) => {
                    self.hush(hub);
                    hub.ctl.emit(json!({"event": "alert", "quiet": true, "text": e}));
                }
            }
        }
    }
    fn play(&self, hub: &Hub, ready: Receiver<(u64, Vec<u8>)>) {
        let mut at = None;
        loop {
            // A pause between sentences keeps the player open; a longer one ends the speech.
            let next = if at.is_some() { ready.recv_timeout(Duration::from_millis(1500)) } else { ready.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match next {
                Ok((turn, b)) if turn == self.turn.load(SeqCst) => {
                    let Ok((rate, ch, sound)) = unwav(&b) else {
                        hub.ctl.emit(json!({"event": "alert", "quiet": true, "text": unwav(&b).unwrap_err()}));
                        continue;
                    };
                    if at != Some((turn, rate, ch)) {
                        self.end(false);
                        let c = Command::new("pw-play").args(["--raw", "--rate", &rate.to_string(), "--channels", &ch.to_string(), "--format", "s16", "-"])
                            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                        let Ok(c) = c else { continue };
                        *self.player.lock().unwrap() = Some(c);
                        at = Some((turn, rate, ch));
                        self.state(hub, "speaking");
                    }
                    let pipe = self.player.lock().unwrap().as_mut().and_then(|c| c.stdin.take());
                    if let Some(mut p) = pipe {
                        let _ = p.write_all(sound);
                        if let Some(c) = self.player.lock().unwrap().as_mut() {
                            c.stdin = Some(p);
                        }
                    }
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.end(true);
                    at = None;
                    if self.ear.load(SeqCst) == IDLE {
                        self.state(hub, "idle");
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
    /// Closes the player, after what it still holds has been heard unless it was cut short.
    fn end(&self, wait: bool) {
        let c = self.player.lock().unwrap().as_mut().map(|c| drop(c.stdin.take()));
        while wait && c.is_some() && self.player.lock().unwrap().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
            std::thread::sleep(Duration::from_millis(30));
        }
        if let Some(mut c) = self.player.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    /// Follows every chat and reads out the ones that should be heard.
    fn narrate(&self, hub: &Hub) {
        // Per chat: words not said yet, everything streamed since the last step, and characters said.
        let mut open: HashMap<u64, (String, String, usize)> = HashMap::new();
        for e in hub.ctl.subscribe() {
            let (chat, t) = (e["chat"].as_u64().unwrap_or(0), e["text"].as_str().unwrap_or(""));
            let kind = e["event"].as_str().unwrap_or("");
            if kind == "alert" && e["quiet"] != true && self.aloud() != "never" {
                self.speak(t);
            }
            if kind == "start" {
                open.remove(&chat);
                if chat == crate::agent::MAIN && self.aloud() == "always" {
                    self.aloud.lock().unwrap().insert(chat);
                }
            }
            if !self.aloud.lock().unwrap().contains(&chat) {
                continue;
            }
            let o = open.entry(chat).or_default();
            match kind {
                "delta" => {
                    o.0 += t;
                    o.1 += t;
                    while let Some(s) = sentence(&mut o.0) {
                        // Long answers are better read on the screen.
                        o.2 += s.len();
                        if o.2 < 1500 {
                            self.speak(&s);
                        }
                    }
                }
                "note" | "step" if !o.1.is_empty() => {
                    if o.2 < 1500 {
                        self.speak(&std::mem::take(&mut o.0));
                    }
                    *o = (String::new(), String::new(), o.2);
                }
                "done" | "failed" => {
                    let rest = if o.1.is_empty() { t.to_string() } else { format!("{}{}", o.0, t.strip_prefix(o.1.as_str()).unwrap_or("")) };
                    if o.2 < 1500 {
                        let mut rest = crate::util::clip(&rest, 700).replace("[cut]", "");
                        while let Some(s) = sentence(&mut rest) {
                            self.speak(&s);
                        }
                        self.speak(&rest);
                    }
                    open.remove(&chat);
                    self.aloud.lock().unwrap().remove(&chat);
                }
                "approval" => self.speak(&format!("I need your OK on the screen. {}", e["what"].as_str().unwrap_or("").lines().next().unwrap_or(""))),
                _ => {}
            }
        }
    }
}
fn http() -> ureq::Agent {
    crate::net::agent(8, 60)
}
fn explain(e: ureq::Error) -> String {
    match e {
        e if crate::net::unsafe_link(&e).is_some() => crate::net::unsafe_link(&e).unwrap_or_default(),
        ureq::Error::Status(401 | 403, _) => "The speech service refused the key.".into(),
        ureq::Error::Status(404, _) => "This service does not offer that kind of speech.".into(),
        ureq::Error::Status(c, r) => {
            let v: Value = r.into_json().unwrap_or_default();
            format!("The speech service returned an error ({c}). {}", crate::util::clip(v["error"]["message"].as_str().unwrap_or(""), 160)).trim().into()
        }
        _ => "The speech service cannot be reached.".into(),
    }
}

pub fn start(hub: &Arc<Hub>) {
    let (tx, rx) = sync_channel(3);
    let Some(inbox) = hub.voice.inbox.lock().unwrap().take() else { return };
    let small = || std::thread::Builder::new().stack_size(256 << 10);
    let (a, b, c, d) = (hub.clone(), hub.clone(), hub.clone(), hub.clone());
    let _ = small().spawn(move || a.voice.prepare(&a, inbox, tx));
    let _ = small().spawn(move || b.voice.play(&b, rx));
    let _ = small().spawn(move || c.voice.narrate(&c));
    let _ = small().spawn(move || loop {
        // Someone who cannot open the screen cannot give orders by voice either.
        if !d.voice.wake() || crate::system::locked() || d.voice.ear.load(SeqCst) != IDLE || d.voice.stand_by(&d).is_err() {
            std::thread::sleep(Duration::from_millis(1000));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(v: i16, ms: usize) -> Vec<Vec<i16>> {
        (0..ms / 20).map(|_| (0..FRAME).map(|i| if i % 8 < 4 { v } else { -v }).collect()).collect()
    }
    fn end(parts: &[(i16, usize)]) -> Option<usize> {
        let mut e = Ear::default();
        parts.iter().flat_map(|p| tone(p.0, p.1)).position(|f| e.hear(&f) == Heard::End).map(|i| i * 20)
    }
    #[test]
    fn speech_ends_after_a_pause_and_not_inside_one() {
        assert!((1700..2100).contains(&end(&[(40, 500), (4000, 700), (40, 1500)]).unwrap()));
        assert_eq!(end(&[(40, 300), (4000, 500), (40, 400), (4000, 500), (40, 500)]), None);
    }
    #[test]
    fn knocks_and_fans_are_not_speech() {
        assert_eq!(end(&[(40, 500), (9000, 60), (40, 3000)]), None);
        assert_eq!(end(&[(200, 6000)]), None);
    }
    #[test]
    fn sound_files_survive_a_round_trip_and_odd_headers() {
        let w = wav(&[1, -2, 3]);
        assert_eq!(unwav(&w).unwrap(), (16000, 1, &w[44..]));
        let mut s = w.clone();
        s[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(unwav(&s).unwrap().2.len(), 6);
        assert!(unwav(b"{\"error\":1}").is_err() && unwav(&[0; 60]).is_err());
    }
    #[test]
    fn the_wake_phrase_is_taken_off_the_request() {
        assert_eq!(clean("Hey, Optimus! Open the files."), "Open the files.");
        assert_eq!(clean("What did I say about Optimus?"), "What did I say about Optimus?");
        assert_eq!(clean("Hey Optimus."), "");
    }
    #[test]
    fn reading_out_goes_sentence_by_sentence() {
        let mut b = "It is 24.5 degrees outside. Take a h".to_string();
        assert_eq!(sentence(&mut b).unwrap().trim(), "It is 24.5 degrees outside.");
        assert_eq!((b.as_str(), sentence(&mut b.clone())), (" Take a h", None));
        assert_eq!(speakable("See **this**: https://a.example/x"), "See this: a link");
    }
}
