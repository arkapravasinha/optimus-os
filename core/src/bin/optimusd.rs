//! The Optimus service. Clients connect over a private socket and exchange one JSON object per line.
use optimus::{agent::{Hub, MAIN}, config::Config, control::{Control, Mode, Taint}, schedule, system, tools, util};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};

fn main() {
    // Files made by this service are private to the owner.
    unsafe { libc::umask(0o077) };
    if let Err(e) = serve() {
        eprintln!("optimusd: {e}");
        std::process::exit(1);
    }
}

fn serve() -> util::Res<()> {
    let ctl = Control::new(Config::load()?);
    let path = util::socket_path();
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    if UnixStream::connect(&path).is_ok() {
        return Err("already running".into());
    }
    system::lock_at_start();
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    let hub = Hub::new(ctl.clone());
    std::thread::spawn(system::display_apply);
    println!("optimusd ready, mode {}", ctl.mode().name());
    for s in l.incoming().flatten() {
        let h = hub.clone();
        let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || client(s, h));
    }
    Ok(())
}

/// Requests that only look, or only make things stricter. All others are ignored while the AI
/// is using the screen, because a click on the owner's controls could then be its own.
const SAFE: &[&str] = &["watch", "state", "stop", "history", "chat", "desk", "tasks", "hush", "memory", "voice", "store", "networks", "apps", "music", "songs", "lock", "calendar"];

fn client(s: UnixStream, hub: Arc<Hub>) {
    let Ok(w) = s.try_clone() else { return };
    let w = Arc::new(Mutex::new(w));
    let put = |v: Value| w.lock().unwrap().write_all(format!("{v}\n").as_bytes()).is_ok();
    let ctl = &hub.ctl;
    let mut r = BufReader::new(s);
    loop {
        let mut line = String::new();
        match r.by_ref().take(1 << 20).read_line(&mut line) {
            Ok(n) if n > 0 => {}
            _ => return,
        }
        let m: Value = serde_json::from_str(&line).unwrap_or_default();
        let text = m["text"].as_str().unwrap_or("").trim().to_string();
        let id = m["id"].as_u64().unwrap_or(0);
        let op = m["op"].as_str().unwrap_or("").to_string();
        let reply = |r: util::Res<String>| match r {
            Ok(t) => json!({"event": "ok", "text": t}),
            Err(t) => json!({"event": "error", "text": t}),
        };
        // Work that can take a while runs beside the reader, so the same client can approve or stop it.
        let beside = |f: Box<dyn FnOnce(&Arc<Hub>) -> util::Res<String> + Send>| {
            let (h, w, op, tool) = (hub.clone(), w.clone(), op.clone(), m["tool"].clone());
            std::thread::spawn(move || {
                let mut v = reply(f(&h));
                v["op"] = json!(op);
                v["tool"] = tool;
                let _ = w.lock().unwrap().write_all(format!("{v}\n").as_bytes());
            });
            true
        };
        let deny = op == "answer" && m["yes"] != true;
        if ctl.ai_input_recent() && !deny && !SAFE.contains(&op.as_str()) {
            if !put(reply(Err("Optimus is using the screen. Try again in a moment.".into()))) {
                return;
            }
            continue;
        }
        let ok = match op.as_str() {
            "ask" | "side" if text.is_empty() => put(reply(Err("Nothing was asked.".into()))),
            "ask" => {
                let chat = m["chat"].as_u64().unwrap_or(MAIN);
                beside(Box::new(move |h| h.ask(chat, &text)))
            }
            "side" => {
                let c = hub.new_chat("side", &text, None, Taint::default()).id;
                put(json!({"event": "opened", "chat": c}));
                beside(Box::new(move |h| h.ask(c, &text)))
            }
            // Buttons on the owner's screen use the same tools, checks and log as everything else.
            "do" => {
                let (t, a) = (m["tool"].as_str().unwrap_or("").to_string(), m["args"].clone());
                beside(Box::new(move |h| h.press(&t, &a)))
            }
            "run" => put(reply(hub.schedules.get(id).ok_or("There is no such schedule.".into()).map(|s| {
                hub.run_schedule(&s);
                "Started.".into()
            }))),
            "close" => put(reply(hub.close(id).map(|_| "Closed.".into()))),
            "dismiss" => {
                hub.dismiss(id);
                true
            }
            "answer" => put(reply(ctl.answer(id, m["yes"] == true, m["chat"] == true).map(|_| "Answered.".into()))),
            "stop" => {
                ctl.stop(m["chat"].as_u64());
                put(reply(Ok("Stopping.".into())))
            }
            "mode" => put(reply(Mode::parse(&text).and_then(|x| ctl.set_mode(x)).map(|_| format!("Mode is {text}.")))),
            "state" => put(json!({"event": "state", "mode": ctl.mode().name(), "ends": ctl.mode_event()["ends"], "waiting": ctl.waiting(), "model": hub.llm.models.current().name, "ready": hub.llm.models.ready(), "theme": tools::theme(), "lock": system::lock_status(), "chats": hub.list(), "feed": hub.feed(),
                "schedules": hub.schedules.all().iter().map(|s| json!({"id": s.id, "title": s.title, "task": s.task, "cron": s.cron, "on": s.on, "next": if s.on { schedule::when(s.next) } else { "Paused".into() }})).collect::<Vec<_>>(),
                "connectors": hub.connectors.list()})),
            "chat" => put(match hub.chat(id) {
                Ok(c) => json!({"event": "chat", "chat": id, "title": *c.title.lock().unwrap(), "log": *c.log.lock().unwrap()}),
                Err(e) => json!({"event": "error", "text": e}),
            }),
            "lock" => put(reply(system::lock().map(|_| "The screen is locked.".into()))),
            // The password and the lock belong to the owner. The AI has no tool for either, and passwords are not logged.
            "lock_set" => {
                let r = system::lock_set(m["start"].as_bool(), m["after"].as_u64());
                hub.changed("lock");
                put(reply(r.map(|_| "Saved.".into())))
            }
            "password" => {
                let g = |k: &str| m[k].as_str().unwrap_or("").to_string();
                let (old, new) = (g("old"), g("new"));
                beside(Box::new(move |h| {
                    let r = system::set_password(&old, &new);
                    h.changed("lock");
                    r.map(|_| "Password saved.".into())
                }))
            }
            "tasks" => put(optimus::tasks::snapshot()),
            "models" => put(json!({"event": "models", "items": hub.llm.models.list()})),
            // Keys go in here and never come back out.
            "model_set" | "model_offers" => {
                let g = |k: &str| m[k].as_str().unwrap_or("").to_string();
                let (id, url, model, effort, key, w) = (g("service"), g("base_url"), g("model"), g("effort"), g("key"), w.clone());
                let (h, save) = (hub.clone(), op == "model_set");
                std::thread::spawn(move || {
                    let mut v = if save {
                        reply(h.llm.models.set(&id, &url, &model, &effort, &key))
                    } else {
                        match h.llm.models.offered(&id, &url, &key) {
                            Ok(l) => json!({"event": "offers", "service": id, "items": l}),
                            Err(e) => json!({"event": "error", "text": e}),
                        }
                    };
                    v["op"] = json!(if save { "model_set" } else { "model_offers" });
                    let _ = w.lock().unwrap().write_all(format!("{v}\n").as_bytes());
                    h.changed("model");
                });
                true
            }
            "desk" => put(tools::desk(m["full"] == true)),
            "apps" => put(json!({"event": "apps", "items": tools::app_list()})),
            "memory" => put(hub.memory.list()),
            "calendar" => put(hub.calendar.view(&text)),
            "voice" => put(hub.voice.status(&hub)),
            // The owner's own switch needs no second question. The AI has to ask for this.
            "wake" => {
                let r = hub.voice.switches(None, Some(m["on"] == true));
                hub.changed("voice");
                put(reply(r.map(|_| if m["on"] == true { "Say \"hey Optimus\" to start." } else { "Optimus only listens when you press the microphone." }.into())))
            }
            "voice_set" => {
                let g = |k: &str| m[k].as_str().unwrap_or("");
                let key = g("key").trim();
                let r = if key.is_empty() { Ok(()) } else { hub.llm.models.keep_key(g("service"), key) }.and_then(|_| hub.voice.set(g("part"), g("service"), g("model"), g("voice"), !key.is_empty()));
                hub.changed("voice");
                let mut v = reply(r);
                v["op"] = json!("voice_set");
                put(v)
            }
            "listen" => {
                let chat = m["chat"].as_u64().unwrap_or(MAIN);
                beside(Box::new(move |h| h.voice.listen(h, chat)))
            }
            "hush" => {
                hub.voice.hush(&hub);
                put(reply(Ok("Quiet.".into())))
            }
            // Spotify's page opens for the owner to sign in. Waiting for them happens beside the reader.
            "spotify" => beside(Box::new(move |h| {
                let r = match text.as_str() {
                    "cancel" => Ok(h.music.spotify.cancel()).map(|_| "Cancelled.".into()),
                    "forget" => h.music.spotify.forget().map(|_| "Spotify is disconnected.".into()),
                    id => h.music.spotify.connect(h, id),
                };
                h.changed("music");
                r
            })),
            "music" | "songs" => {
                let (h, w, list, look, away) = (hub.clone(), w.clone(), op == "songs", m["look"] == true, m["from"] == "spotify");
                std::thread::spawn(move || {
                    let v = if !list {
                        h.music.status(look)
                    } else if away {
                        match h.music.spotify.list(&text) {
                            Ok(l) => json!({"event": "songs", "from": "spotify", "items": l, "devices": h.music.spotify.devices().unwrap_or_default()}),
                            Err(e) => json!({"event": "songs", "from": "spotify", "items": [], "note": e}),
                        }
                    } else {
                        h.music.songs(&text)
                    };
                    let _ = w.lock().unwrap().write_all(format!("{v}\n").as_bytes());
                });
                true
            }
            // These ask other programs or the radio, so they do not hold up the connection.
            "networks" | "store" => {
                let (w, nets, scan) = (w.clone(), op == "networks", m["scan"] == true);
                std::thread::spawn(move || {
                    let v = if nets { system::networks(scan) } else { system::store(&text) };
                    let _ = w.lock().unwrap().write_all(format!("{v}\n").as_bytes());
                });
                true
            }
            "history" => {
                let h = ctl.history();
                let n = m["count"].as_u64().unwrap_or(20) as usize;
                put(json!({"event": "history", "items": h[h.len().saturating_sub(n)..]}))
            }
            "watch" => {
                let (rx, w) = (ctl.subscribe(), w.clone());
                std::thread::spawn(move || {
                    for v in rx {
                        if w.lock().unwrap().write_all(format!("{v}\n").as_bytes()).is_err() {
                            break;
                        }
                    }
                });
                put(reply(Ok("Watching.".into())))
            }
            _ => put(reply(Err("Unknown request.".into()))),
        };
        if !ok {
            return;
        }
    }
}
