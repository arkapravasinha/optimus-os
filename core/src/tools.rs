//! Everything the AI can do. A tool states what it touches; the control plane decides if it may run.
use crate::browser::{click_guard, enter_guard, Browser};
use crate::agent::Hub;
use crate::control::{Scope, Taint};
use crate::util::{clip, data_dir, home, now, run, Res};
use base64::Engine as _;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, MutexGuard};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Class {
    Read,
    Change,
    /// Acts on the web. Allowed after reading web pages, but not after reading private data.
    Browse,
    /// Works named controls in an app. The first time in each app and risky names always ask.
    App,
    /// Acts in the owner's accounts elsewhere. Asks every time unless the owner made a rule for it.
    Send,
}

pub struct Out {
    pub text: String,
    pub image: Option<(&'static str, String)>,
    pub undo: Option<Value>,
    /// Exposure that depends on what came back, on top of the tool's own.
    pub taint: Taint,
}
fn say(s: impl Into<String>) -> Res<Out> {
    Ok(Out { text: s.into(), image: None, undo: None, taint: Taint::default() })
}
fn undoable(s: impl Into<String>, tool: &str, args: Value) -> Res<Out> {
    Ok(Out { text: s.into(), image: None, undo: Some(json!({"tool": tool, "args": args})), taint: Taint::default() })
}

/// An overlap names another event, so the chat then knows something private.
fn planned(what: &str, text: String, clash: Vec<String>, tool: &str, args: Value) -> Res<Out> {
    let private = !clash.is_empty();
    let over = if private { format!("\nAt the same time: {}.", clash.join(", ")) } else { String::new() };
    Ok(Out { taint: Taint { untrusted: false, private }, ..undoable(format!("{what}: {text}{over}"), tool, args)? })
}

/// What a tool found out about a request before running it.
#[derive(Default)]
pub struct Check {
    pub why: Option<String>,
    /// The reason is only that this app is new to the conversation, so allowing the chat covers it.
    pub soft: bool,
    pub seen: Value,
    /// Replaces the tool's class, for tools that can both read and change.
    pub class: Option<Class>,
    /// Name of a more specific owner rule.
    pub rule: Option<String>,
}

pub struct Tool {
    pub name: &'static str,
    pub desc: &'static str,
    /// "name:type:help" parts separated by ";". A "?" after the type makes it optional; "a|b" lists choices.
    pub params: &'static str,
    pub class: Class,
    pub untrusted: bool,
    pub private: bool,
    /// Hidden tools are used for undo and never offered to the model.
    pub hidden: bool,
    pub check: fn(&Env, &Value) -> Res<Check>,
    pub run: fn(&Env, &Value, &Value) -> Res<Out>,
}

#[derive(Clone)]
pub struct Timer {
    pub id: u64,
    pub at: u64,
    pub label: String,
}

/// Where a tool runs: the shared system, and the chat or agent it runs for.
pub struct Env {
    pub hub: Arc<Hub>,
    pub scope: Arc<Scope>,
}

fn s<'a>(a: &'a Value, k: &str) -> &'a str {
    a[k].as_str().unwrap_or("")
}
fn none(_: &Env, _: &Value) -> Res<Check> {
    Ok(Check::default())
}
fn why(w: impl Into<String>) -> Res<Check> {
    Ok(Check { why: Some(w.into()), ..Check::default() })
}

const fn read(name: &'static str, desc: &'static str, params: &'static str, run: fn(&Env, &Value, &Value) -> Res<Out>) -> Tool {
    Tool { name, desc, params, class: Class::Read, untrusted: false, private: false, hidden: false, check: none, run }
}
const fn change(name: &'static str, desc: &'static str, params: &'static str, run: fn(&Env, &Value, &Value) -> Res<Out>) -> Tool {
    Tool { name, desc, params, class: Class::Change, untrusted: false, private: false, hidden: false, check: none, run }
}
const fn web(name: &'static str, desc: &'static str, params: &'static str, class: Class, check: fn(&Env, &Value) -> Res<Check>, run: fn(&Env, &Value, &Value) -> Res<Out>) -> Tool {
    Tool { name, desc, params, class, untrusted: true, private: false, hidden: false, check, run }
}

pub static TOOLS: &[Tool] = &[
    read("system_status", "Memory, temperature, disk, uptime, network and sound at a glance.", "", |_, _, _| system_status()),
    // Sound and microphone
    read("tasks_list", "Running programs with processor and memory use.", "", |_, _, _| say(crate::tasks::list_text())),
    Tool { check: |_, a| why(format!("Unsaved work in {} would be lost.", s(a, "name"))), ..change("task_end", "Closes a running program.", "name:string:name from tasks_list", |_, a, _| say(crate::tasks::end(s(a, "name"))?)) },
    change("appearance", "Switches the screen between light and dark.", "style:light|dark:which one", |e, a, _| {
        let old = theme();
        crate::util::write_atomic(&data_dir().join("theme"), s(a, "style").as_bytes(), 0o600)?;
        e.hub.changed("theme");
        undoable(format!("The screen is {} now.", s(a, "style")), "appearance", json!({"style": old}))
    }),
    read("models_list", "Model services that are set up, and the one in use.", "", |e, _, _| {
        let v = e.hub.llm.models.list();
        say(v.iter().filter(|m| m["key"] == true || m["active"] == true).map(|m| format!("{}: {}{}", s(m, "id"), s(m, "model"), if m["active"] == true { " (in use)" } else { "" })).collect::<Vec<_>>().join("\n"))
    }),
    Tool { check: |_, _| why("Another model service would receive your requests and what Optimus reads for them."), ..change("model_use", "Switches to another model or model service the owner has already set up.", "service:string:id from models_list;model:string?:exact model name", |e, a, _| {
        let (t, old) = e.hub.llm.models.switch(s(a, "service"), s(a, "model"))?;
        e.hub.changed("model");
        undoable(t, "model_use", old)
    }) },
    read("audio_status", "Speaker and microphone level, mute state and the list of audio devices with their ids.", "", |_, _, _| audio_status()),
    change("audio_set", "Sets the speaker or microphone level, or mutes and unmutes it.", "target:speaker|mic:which one;percent:int?:0 to 100;muted:bool?:true to mute", |_, a, _| audio_set(a)),
    change("audio_use", "Switches to another speaker or microphone.", "id:int:device id from audio_status", |_, a, _| {
        run(&["wpctl", "set-default", &a["id"].to_string()], 5)?;
        say(audio_status()?.text)
    }),
    change("media", "Controls whatever is playing: the owner's songs, Spotify or a video.", "action:play|pause|next|previous|stop:what to do", |e, a, _| {
        let r = e.hub.music.control(s(a, "action"));
        e.hub.changed("music");
        say(r?)
    }),
    // The answer never contains titles: anyone can publish a song whose name is an instruction.
    Tool { check: music_check, ..change("music_play", "Finds music and plays it: first among the owner's own songs, then on Spotify if it is connected.", "query:string?:song, artist, album, kind or playlist. Leave out for the owner's songs, mixed;from:any|mine|spotify?:where to look;mix:bool?:random order", |e, a, _| {
        let (m, q) = (&e.hub.music, s(a, "query"));
        let mine = if s(a, "from") == "spotify" { Err(String::new()) } else { m.play_mine(q, a["mix"].as_bool()) };
        let r = match mine {
            Ok(n) => Ok(format!("Playing {n} of the owner's songs. The title is on the screen.")),
            Err(_) if s(a, "from") != "mine" && (m.spotify.connected() || s(a, "from") == "spotify") => m.play_spotify(q).map(|_| "Playing on Spotify. The title is on the screen.".into()),
            Err(x) => Err(x),
        };
        e.hub.changed("music");
        say(r?)
    }) },
    Tool { untrusted: true, ..read("music_status", "What is playing now: title, artist, album and position.", "", |e, _, _| {
        let mut v = e.hub.music.status(true);
        ["event", "cover", "spotify", "id"].iter().for_each(|k| drop(v.as_object_mut().unwrap().remove(*k)));
        say(if v["title"].is_null() { "Nothing is playing.".into() } else { v.to_string() })
    }) },
    Tool { untrusted: true, check: music_check, ..read("music_search", "Lists music without playing it. With no query: all of the owner's songs, or their Spotify playlists.", "query:string?:words;from:mine|spotify:where to look", |e, a, _| {
        let v = if s(a, "from") == "spotify" { e.hub.music.spotify.list(s(a, "query"))? } else { e.hub.music.songs(s(a, "query"))["items"].take() };
        let l: Vec<String> = v.as_array().into_iter().flatten().take(60).map(|i| format!("{} - {}", i["title"].as_str().unwrap_or(""), i["artist"].as_str().unwrap_or(""))).collect();
        say(if l.is_empty() { "Nothing found.".into() } else { l.join("\n") })
    }) },
    // Buttons on the Music page.
    Tool { hidden: true, ..change("music_pick", "", "id:string:;query:string?:", |e, a, _| {
        let r = if s(a, "id").starts_with("spotify:") { e.hub.music.pick_spotify(s(a, "id")) } else { e.hub.music.pick(s(a, "id"), s(a, "query")) };
        e.hub.changed("music");
        say(r.map(|_| "Playing.")?)
    }) },
    Tool { hidden: true, ..change("music_seek", "", "to:int:", |e, a, _| {
        e.hub.music.seek(a["to"].as_u64().unwrap_or(0))?;
        e.hub.changed("music");
        say("Done.")
    }) },
    Tool { hidden: true, ..change("music_device", "", "id:string?:", |e, a, _| {
        let r = if s(a, "id").is_empty() { e.hub.music.spotify.play_here(&e.hub) } else { e.hub.music.spotify.to_device(s(a, "id")) };
        e.hub.changed("music");
        say(r.map(|_| "Playing there.")?)
    }) },
    // Network
    Tool { untrusted: true, ..read("wifi_list", "Nearby Wi-Fi networks and the current one.", "", |_, _, _| say(run(&["nmcli", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list"], 30)?)) },
    change("wifi_connect", "Joins a Wi-Fi network. Goes back to the old one if the new one does not work.", "ssid:string:network name;password:string?:only if the owner gave it", |_, a, _| wifi_connect(a)),
    Tool { check: wifi_power_check, ..change("wifi_power", "Turns Wi-Fi on or off.", "on:bool:true for on", |_, a, _| {
        let on = if a["on"] == true { "on" } else { "off" };
        let old = run(&["nmcli", "radio", "wifi"], 5)?;
        run(&["nmcli", "radio", "wifi", on], 10)?;
        undoable(format!("Wi-Fi is {}.", run(&["nmcli", "radio", "wifi"], 5)?), "wifi_power", json!({"on": old == "enabled"}))
    }) },
    Tool { untrusted: true, check: |_, a| Ok(Check { class: matches!(s(a, "action"), "scan" | "devices").then_some(Class::Read), ..Check::default() }), ..change("bluetooth", "Controls Bluetooth. Scan first to get device addresses.", "action:on|off|scan|devices|connect|disconnect|pair:what to do;address:string?:device address for connect, disconnect and pair", |_, a, _| bluetooth(a)) },
    // Apps and screen
    read("apps_list", "Installed apps that can be opened.", "", |_, _, _| say(apps().into_iter().map(|a| a.0).collect::<Vec<_>>().join("\n"))),
    change("app_open", "Opens an installed app by name. For web pages use browser_open.", "name:string:app name", |_, a, _| app_open(s(a, "name"))),
    Tool { untrusted: true, ..read("windows_list", "Open windows as 'app: title'.", "", |_, _, _| say(run(&["wlrctl", "toplevel", "list"], 5)?)) },
    change("window", "Brings a window to the front, closes, maximizes or minimizes it.", "action:focus|close|maximize|minimize:what to do;app:string:app part from windows_list", |_, a, _| {
        run(&["wlrctl", "toplevel", s(a, "action"), &format!("app_id:{}", s(a, "app"))], 5)?;
        std::thread::sleep(std::time::Duration::from_millis(200));
        say(format!("Open windows now:\n{}", run(&["wlrctl", "toplevel", "list"], 5).unwrap_or_default()))
    }),
    Tool { hidden: true, ..change("show_home", "", "", |_, _, _| {
        for l in run(&["wlrctl", "toplevel", "list"], 5).unwrap_or_default().lines() {
            if let Some((app, _)) = l.split_once(": ").filter(|(a, _)| !a.contains("optimus")) {
                let _ = run(&["wlrctl", "toplevel", "minimize", &format!("app_id:{}", app.trim())], 5);
            }
        }
        say("Home.")
    }) },
    Tool { untrusted: true, private: true, ..read("screen_view", "Picture of the whole screen. Only for apps that app_read says it cannot read, such as games.", "", |_, _, _| screen_view()) },
    Tool { check: screen_check, untrusted: true, private: true, ..change("screen_click", "Clicks the screen at a point from the last screen_view and returns a new picture. Not for web pages.", "x:int:pixels from left;y:int:pixels from top;double:bool?:double click", |e, a, _| screen_click(e, a)) },
    Tool { check: screen_check, untrusted: true, private: true, ..change("screen_type", "Types text into the focused app. Not for web pages.", "text:string:what to type", |e, a, _| {
        unlocked()?;
        e.hub.ctl.mark_ai_input();
        // A new keyboard needs a moment, or the first letter is lost.
        let r = run(&["wtype", "-s", "120", "--", s(a, "text")], 30);
        e.hub.ctl.mark_ai_input();
        r?;
        after_keys(e)
    }) },
    Tool { check: screen_check, untrusted: true, private: true, ..change("screen_key", "Presses a key or shortcut in the focused app, such as Return, ctrl+s or alt+F4.", "key:string:key name", |e, a, _| screen_key(e, s(a, "key"))) },
    // Apps, worked by the names of their controls
    Tool { untrusted: true, private: true, ..read("app_read", "Text and numbered controls of an open app, including its menus. Use this first for any app that is not the browser.", "app:string?:app or window name, else the one in front;find:string?:only lines with this word, for apps with long menus", |e, a, _| say(e.hub.apps.read(e.scope.chat, s(a, "app"), s(a, "find"))?)) },
    Tool { untrusted: true, private: true, class: Class::App, check: |e, a| {
        let (seen, why) = e.hub.apps.check(e.scope.chat, a["number"].as_u64().unwrap_or(0), false)?;
        let soft = why.is_none();
        let why = why.or(app_ok(e, &seen));
        Ok(Check { why, soft, seen, ..Check::default() })
    }, ..change("app_press", "Presses a numbered control or menu item from app_read and returns the app after it.", "number:int:number from app_read", |e, a, seen| {
        e.scope.grant(seen["site"].as_str().unwrap_or(""));
        say(e.hub.apps.press(e.scope.chat, a["number"].as_u64().unwrap_or(0))?)
    }) },
    Tool { class: Class::App, check: |e, a| {
        let (seen, why) = e.hub.apps.check(e.scope.chat, a["number"].as_u64().unwrap_or(0), true)?;
        let soft = why.is_none();
        let why = why.or(app_ok(e, &seen));
        Ok(Check { why, soft, seen, ..Check::default() })
    }, ..change("app_type", "Replaces the text in a numbered field from app_read, or sets a slider to a number.", "number:int:number from app_read;text:string:full new text", |e, a, seen| {
        e.scope.grant(seen["site"].as_str().unwrap_or(""));
        let (n, t) = (a["number"].as_u64().unwrap_or(0), s(a, "text"));
        say(e.hub.apps.write(e.scope.chat, n, t).or_else(|w| by_keys(e, n, t).map_err(|k| format!("{w} {k}")))?)
    }) },
    change("app_remove", "Uninstalls an app by its name.", "name:string:name from apps_list", |_, a, _| {
        let p = app_package(s(a, "name"))?;
        privileged(&["remove", &p], 600)?;
        undoable(format!("Removed {}.", s(a, "name")), "package_install", json!({"name": p}))
    }),
    Tool { untrusted: true, private: true, ..read("clipboard_read", "Text that was copied last.", "", |_, _, _| say(clip(&run(&["wl-paste", "-n", "-t", "text"], 5).map_err(|_| "Nothing has been copied.")?, 20000))) },
    change("clipboard_write", "Copies text, so the owner can paste it.", "text:string:what to copy", |_, a, _| {
        crate::system::clipboard_write(s(a, "text"))?;
        say("Copied.")
    }),
    change("screenshot", "Saves a picture of the screen in Pictures.", "", |_, _, _| {
        let p = crate::system::screenshot()?;
        undoable(format!("Saved {p}."), "file_trash", json!({"path": p}))
    }),
    // Memory
    change("memory_save", "Remembers one lasting fact about the owner for all later conversations.", "text:string:one short sentence", |e, a, _| {
        let id = e.hub.memory.save(s(a, "text"), e.scope.taint().private)?;
        e.hub.changed("memory");
        undoable("Remembered.", "memory_forget", json!({"id": id}))
    }),
    read("memory_search", "Looks through what is remembered about the owner.", "query:string:words, or empty for the newest", |e, a, _| {
        let (t, private) = e.hub.memory.search(s(a, "query"));
        let mut o = say(if t.is_empty() { "Nothing is remembered about that.".into() } else { t })?;
        o.taint.private = private;
        Ok(o)
    }),
    change("memory_forget", "Forgets one remembered fact.", "id:int:number from memory_search", |e, a, _| {
        let old = e.hub.memory.forget(a["id"].as_u64().unwrap_or(0))?;
        e.hub.changed("memory");
        undoable("Forgotten.", "memory_save", json!({"text": old["text"]}))
    }),
    Tool { hidden: true, ..change("memory_switch", "", "on:bool:", |e, a, _| {
        e.hub.memory.turn(a["on"] == true)?;
        e.hub.changed("memory");
        say(if a["on"] == true { "Optimus remembers things now." } else { "Optimus no longer remembers new things." })
    }) },
    Tool { hidden: true, ..change("talks_forget", "", "", |e, _, _| {
        e.hub.memory.forget_talks()?;
        e.hub.changed("memory");
        say("Past conversations were deleted.")
    }) },
    Tool { untrusted: true, private: true, ..read("conversations_search", "Finds earlier conversations with the owner by words.", "query:string:words", |_, a, _| {
        let t = crate::memory::search_talks(s(a, "query"));
        say(if t.is_empty() { "No earlier conversation mentions that.".into() } else { t })
    }) },
    // Voice
    read("voice_status", "Whether answers are read aloud and whether Optimus listens for its name.", "", |e, _, _| say(format!("Answers are read aloud: {}. Listening for \"hey Optimus\": {}.", match e.hub.voice.aloud().as_str() { "always" => "always", "never" => "never", _ => "when the owner spoke" }, if e.hub.voice.wake() { "on" } else { "off" }))),
    Tool { check: |_, a| if a["wake"] == true { why("The microphone would stay on to hear \"hey Optimus\". Sound is checked on this device, and only a request after the phrase is passed on.") } else { Ok(Check::default()) },
        ..change("voice_set", "Chooses when answers are read aloud, and whether Optimus listens for \"hey Optimus\".", "aloud:voice|always|never?:voice means only when the owner spoke;wake:bool?:listen for the phrase", |e, a, _| {
        let old = json!({"aloud": e.hub.voice.aloud(), "wake": e.hub.voice.wake()});
        e.hub.voice.switches(a["aloud"].as_str(), a["wake"].as_bool())?;
        e.hub.changed("voice");
        undoable("Done.", "voice_set", old)
    }) },
    change("say", "Says something out loud, such as a reminder. Answers are already read out when the owner spoke.", "text:string:what to say", |e, a, _| {
        e.hub.voice.speak(&clip(s(a, "text"), 1000));
        say("Said.")
    }),
    // Screen
    read("display_status", "Size of the screen and when it turns off.", "", |_, _, _| say(crate::system::display_status().to_string())),
    change("display_set", "Changes how large things are, when the screen turns off, and whether app notifications are quiet.", "scale:100|125|150|200|300?:percent;off_after:int?:minutes, 0 for never;quiet:bool?:true hides notifications", |e, a, _| {
        let (t, old) = crate::system::display_set(a["scale"].as_str().and_then(|s| s.parse().ok()), a["off_after"].as_u64(), a["quiet"].as_bool())?;
        e.hub.changed("display");
        undoable(t, "display_set", json!({"scale": old["scale"].to_string(), "off_after": old["off_after"], "quiet": old["quiet"]}))
    }),
    change("lock_screen", "Locks the screen until the owner enters their password.", "", |_, _, _| {
        crate::system::lock()?;
        say("The screen is locked.")
    }),
    // Files
    Tool { private: true, ..read("files_list", "Lists a folder in the owner's home.", "path:string:folder relative to home, or . for home", |_, a, _| files_list(s(a, "path"))) },
    Tool { private: true, untrusted: true, ..read("file_read", "Reads a text file in the owner's home.", "path:string:file relative to home", |_, a, _| {
        let p = safe_path(s(a, "path"))?;
        let b = std::fs::read(&p).map_err(|e| e.to_string())?;
        say(clip(&String::from_utf8(b).map_err(|_| "This is not a text file.")?, 60000))
    }) },
    change("file_write", "Creates or replaces a text file in the owner's home. The old version is kept for undo.", "path:string:file relative to home;content:string:full new content", |_, a, _| file_write(a)),
    change("file_move", "Moves or renames a file or folder in the owner's home. Never overwrites.", "from:string:current path;to:string:new path", |_, a, _| {
        let (f, t) = (safe_path(s(a, "from"))?, safe_path(s(a, "to"))?);
        move_new(&f, &t)?;
        undoable(format!("Moved to {}.", s(a, "to")), "file_move", json!({"from": s(a, "to"), "to": s(a, "from")}))
    }),
    change("file_trash", "Moves a file or folder to the trash. It can be undone.", "path:string:path relative to home", |_, a, _| {
        let p = safe_path(s(a, "path"))?;
        let id = format!("{}-{}", now(), p.file_name().and_then(|n| n.to_str()).unwrap_or("item"));
        move_new(&p, &data_dir().join("trash").join(&id))?;
        undoable(format!("{} is in the trash.", s(a, "path")), "restore", json!({"from": id, "kind": "trash", "path": s(a, "path")}))
    }),
    Tool { hidden: true, ..change("restore", "", "from:string:;kind:trash|versions:;path:string:", |_, a, _| restore(a)) },
    Tool { untrusted: true, private: true, ..change("shell_run", "Runs a shell command in a sandbox: no network, no access to the owner's files, may only write to the ~/Optimus folder (shown as /work). Good for calculations and processing files there.", "command:string:command line", |_, a, _| shell_run(s(a, "command"))) },
    // Time
    change("timer_set", "Starts a timer that alerts the owner.", "seconds:int:how long;label:string?:what for", |e, a, _| {
        let sec = a["seconds"].as_u64().filter(|n| (1..=604800).contains(n)).ok_or("A timer can run from 1 second to 7 days.")?;
        let mut t = e.hub.timers.lock().unwrap();
        let id = t.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        t.push(Timer { id, at: now() + sec, label: a["label"].as_str().unwrap_or("Timer").into() });
        undoable(format!("Timer {id} set for {}.", span(sec)), "timer_cancel", json!({"id": id}))
    }),
    read("timers_list", "Running timers.", "", |e, _, _| {
        let t = e.hub.timers.lock().unwrap();
        say(if t.is_empty() { "No timers are running.".into() } else { t.iter().map(|t| format!("{}: {} - {} left", t.id, t.label, span(t.at.saturating_sub(now())))).collect::<Vec<_>>().join("\n") })
    }),
    change("timer_cancel", "Cancels a timer.", "id:int:timer id", |e, a, _| {
        let mut t = e.hub.timers.lock().unwrap();
        let n = t.len();
        t.retain(|t| Some(t.id) != a["id"].as_u64());
        if t.len() == n { Err("There is no such timer.".into()) } else { say("Timer cancelled.") }
    }),
    read("clock", "Current local date and time.", "", |_, _, _| say(run(&["date", "+%A %e %B %Y, %H:%M %Z"], 5)?)),
    // System
    read("packages_search", "Searches software that can be installed.", "query:string:words", |_, a, _| say(clip(&run(&["apt-cache", "search", "--", s(a, "query")], 20)?, 4000))),
    change("package_install", "Installs software from the system's official sources.", "name:string:exact package name", |_, a, _| {
        let n = s(a, "name");
        let had = run(&["dpkg-query", "-W", "-f=${Status}", n], 10).is_ok_and(|t| t.contains("ok installed"));
        if had {
            return say(format!("{n} is already installed."));
        }
        privileged(&["install", n], 900)?;
        run(&["dpkg-query", "-W", "-f=${Version}", n], 10).and_then(|v| undoable(format!("Installed {n} {v}."), "package_remove", json!({"name": n})))
    }),
    Tool { check: |_, a| why(format!("This removes {} and may remove its settings.", s(a, "name"))), ..change("package_remove", "Removes installed software.", "name:string:exact package name", |_, a, _| {
        privileged(&["remove", s(a, "name")], 600)?;
        say(format!("Removed {}.", s(a, "name")))
    }) },
    change("system_update", "Installs all available system updates.", "", |_, _, _| {
        privileged(&["update"], 3000)?;
        say("The system is up to date.")
    }),
    change("timezone_set", "Sets the time zone, such as Asia/Kolkata.", "zone:string:zone name", |_, a, _| {
        let old = run(&["timedatectl", "show", "-p", "Timezone", "--value"], 5)?;
        privileged(&["timezone", s(a, "zone")], 20)?;
        undoable(format!("Time zone is {}.", run(&["timedatectl", "show", "-p", "Timezone", "--value"], 5)?), "timezone_set", json!({"zone": old}))
    }),
    Tool { check: |_, a| why(format!("This will {} the device and end everything that is running.", s(a, "action"))), ..change("power", "Restarts or shuts down the device.", "action:restart|shutdown:what to do", |_, a, _| {
        privileged(&["power", s(a, "action")], 20)?;
        say("Done.")
    }) },
    // Browser
    web("browser_open", "Opens a web address and returns its text and numbered controls. For a search use https://duckduckgo.com/html/?q=words", "url:string:full address", Class::Browse, none, |e, a, _| {
        let allow = e.hub.ctl.cfg.browser.allow_private.clone();
        let raw = s(a, "url");
        let url = if raw.contains("://") || raw.starts_with("about:") { raw.to_string() } else { format!("https://{raw}") };
        say(browser(e)?.open(&url, &allow)?)
    }),
    web("browser_read", "Reads the current page again.", "", Class::Read, none, |e, _, _| say(open_browser(e)?.read()?)),
    web("browser_click", "Clicks a numbered control and returns the page after it.", "ref:int:control number;kind:double|right?:only for a double or right click", Class::Browse, |e, a| {
        let d = open_browser(e)?.describe(a["ref"].as_u64().unwrap_or(0))?;
        Ok(Check { why: click_guard(&d), seen: d, ..Check::default() })
    }, |e, a, seen| say(open_browser(e)?.click(a["ref"].as_u64().unwrap_or(0), seen, s(a, "kind"))?)),
    web("browser_type", "Replaces the text in a numbered field, or picks an option in a list. Password and payment fields are for the owner only.", "ref:int:control number;text:string:text or option", Class::Browse, none, |e, a, _| {
        say(open_browser(e)?.type_text(a["ref"].as_u64().unwrap_or(0), s(a, "text"))?)
    }),
    web("browser_key", "Presses a key in the page.", "key:Enter|Tab|Escape|Backspace|ArrowUp|ArrowDown|ArrowLeft|ArrowRight:key", Class::Browse, |e, a| {
        if s(a, "key") != "Enter" {
            return Ok(Check::default());
        }
        let d = open_browser(e)?.describe_focus()?;
        Ok(Check { why: enter_guard(&d), seen: d, ..Check::default() })
    }, |e, a, seen| {
        let mut b = open_browser(e)?;
        if s(a, "key") == "Enter" && b.describe_focus()? != *seen {
            return Err("The page changed. Read it again before pressing Enter.".into());
        }
        say(b.key(s(a, "key"))?)
    }),
    web("browser_scroll", "Scrolls the page.", "direction:up|down:which way", Class::Read, none, |e, a, _| say(open_browser(e)?.scroll(s(a, "direction") == "down")?)),
    web("browser_back", "Goes back one page.", "", Class::Browse, none, |e, _, _| say(open_browser(e)?.back()?)),
    web("browser_tabs", "Lists open tabs.", "", Class::Read, none, |e, _, _| say(open_browser(e)?.tabs()?)),
    web("browser_tab", "Switches to or closes a tab.", "action:switch|close:what to do;tab:int:tab number", Class::Browse, none, |e, a, _| say(open_browser(e)?.tab(a["tab"].as_u64().unwrap_or(0) as usize, s(a, "action") == "close")?)),
    web("browser_screenshot", "Picture of the visible page. Use when the text list is not enough.", "", Class::Read, none, |e, _, _| {
        Ok(Out { text: "The visible page. Points in this picture work with browser_click_at.".into(), image: Some(("image/jpeg", open_browser(e)?.screenshot()?)), undo: None, taint: Taint::default() })
    }),
    web("browser_click_at", "Clicks a point in the last browser_screenshot. Prefer browser_click.", "x:int:pixels from left;y:int:pixels from top", Class::Browse, |e, a| {
        let d = open_browser(e)?.describe_at(a["x"].as_f64().unwrap_or(0.0), a["y"].as_f64().unwrap_or(0.0))?;
        Ok(Check { why: click_guard(&d), seen: d, ..Check::default() })
    }, |e, a, seen| say(open_browser(e)?.click_at(a["x"].as_f64().unwrap_or(0.0), a["y"].as_f64().unwrap_or(0.0), seen)?)),
    web("browser_hover", "Moves the mouse over a numbered control, for menus that open on hover.", "ref:int:control number", Class::Browse, none, |e, a, _| say(open_browser(e)?.hover(a["ref"].as_u64().unwrap_or(0))?)),
    web("browser_wait", "Waits until a text appears on the page, or for a number of seconds.", "seconds:int:1 to 20;text:string?:text to wait for", Class::Read, none, |e, a, _| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(a["seconds"].as_u64().unwrap_or(5).clamp(1, 20));
        loop {
            // The browser is released between looks, so other agents can go on working.
            std::thread::sleep(std::time::Duration::from_millis(400));
            let late = std::time::Instant::now() > end || e.scope.stopped();
            if late || (!s(a, "text").is_empty() && open_browser(e)?.has_text(s(a, "text"))?) {
                return say(open_browser(e)?.read()?);
            }
        }
    }),
    web("browser_find", "Finds text anywhere on the page, including parts not shown in the page text, and scrolls to it.", "text:string:text to find", Class::Read, none, |e, a, _| say(open_browser(e)?.find(s(a, "text"))?)),
    web("browser_upload", "Puts one of the owner's files into a numbered file field.", "ref:int:control number;path:string:file relative to home", Class::Browse, |e, a| {
        safe_path(s(a, "path"))?;
        let d = open_browser(e)?.describe(a["ref"].as_u64().unwrap_or(0))?;
        Ok(Check { why: Some(format!("This gives your file to the website {}.", d["site"].as_str().unwrap_or(""))), seen: d, ..Check::default() })
    }, |e, a, seen| say(open_browser(e)?.upload(a["ref"].as_u64().unwrap_or(0), &safe_path(s(a, "path"))?, seen)?)),
    web("browser_download", "Clicks a numbered link or button that downloads a file, and saves it in the Downloads folder.", "ref:int:control number", Class::Browse, |e, a| {
        let d = open_browser(e)?.describe(a["ref"].as_u64().unwrap_or(0))?;
        Ok(Check { why: Some(format!("This saves a file from {} on your device.", d["site"].as_str().unwrap_or(""))), seen: d, ..Check::default() })
    }, |e, a, seen| {
        let to = home().join("Downloads");
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        say(open_browser(e)?.download(a["ref"].as_u64().unwrap_or(0), &to, seen)?)
    }),
    // Agents
    change("agent_start", "Starts a helper agent that works on its own in the background, in its own side chat. Use several for independent parts of a bigger job. Give each everything it needs to know; it does not see this chat.", "title:string:a few words;task:string:complete instructions", |e, a, _| {
        let id = e.hub.start_agent(&e.scope, s(a, "title"), s(a, "task"))?;
        say(format!("Agent {id} has started. Its result will appear in the feed. Use agent_wait if you need it now."))
    }),
    read("agent_wait", "Waits for agents to finish and returns their results.", "agents:string:agent numbers separated by commas", |e, a, _| {
        let ids: Vec<u64> = s(a, "agents").split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let (text, taint) = e.hub.wait_agents(&e.scope, &ids)?;
        Ok(Out { text, image: None, undo: None, taint })
    }),
    read("agents_list", "Agents and side chats, and whether they are working.", "", |e, _, _| say(e.hub.list_text())),
    // Schedules
    change("schedule_add", "Runs a task by itself at set times. The result is posted to the feed.", "title:string:a few words;task:string:complete instructions for each run;cron:string:five cron fields in local time, such as 0 8 * * 1-5;once:bool?:true to run a single time", |e, a, _| {
        let t = e.scope.taint();
        let (id, next) = e.hub.schedules.add(s(a, "title"), s(a, "task"), s(a, "cron"), a["once"] == true, t)?;
        e.hub.changed("schedules");
        undoable(format!("Schedule {id} is set. Next run: {next}."), "schedule_remove", json!({"id": id}))
    }),
    read("schedules_list", "All schedules with their next run.", "", |e, _, _| say(e.hub.schedules.text())),
    change("schedule_remove", "Removes a schedule.", "id:int:schedule number", |e, a, _| {
        let old = e.hub.schedules.remove(a["id"].as_u64().unwrap_or(0))?;
        e.hub.changed("schedules");
        undoable(format!("Removed the schedule {:?}.", old.title), "schedule_add", json!({"title": old.title, "task": old.task, "cron": old.cron, "once": old.once}))
    }),
    change("schedule_pause", "Pauses or resumes a schedule.", "id:int:schedule number;on:bool:true to resume", |e, a, _| {
        let on = a["on"] == true;
        e.hub.schedules.set(a["id"].as_u64().unwrap_or(0), on)?;
        e.hub.changed("schedules");
        undoable(if on { "The schedule is on." } else { "The schedule is paused." }, "schedule_pause", json!({"id": a["id"], "on": !on}))
    }),
    // Calendar
    Tool { private: true, ..read("calendar_list", "Events in the owner's calendar, with their numbers. Without options: the next 7 days.", "from:string?:first day, such as 2026-12-30, today or tomorrow;days:int?:how many days;query:string?:only events with these words, up to a year ahead", |e, a, _| {
        let (text, untrusted) = e.hub.calendar.text(s(a, "from"), a["days"].as_u64().unwrap_or(0), s(a, "query"))?;
        Ok(Out { text, image: None, undo: None, taint: Taint { untrusted, private: true } })
    }) },
    change("calendar_add", "Adds an event to the owner's calendar. Check the date with clock first if it was given as a weekday.", "title:string:short name;start:string:2026-12-30 14:00, or only the date for an all-day event;end:string?:a time, or a date and time, or the last day of an all-day event. One hour if left out;place:string?:where;notes:string?:details;repeat:never|daily|weekdays|weekly|monthly|yearly?:how often;until:string?:last day it repeats;remind:string?:minutes before, or none. 10 if left out", |e, a, _| {
        let (text, clash, id) = e.hub.calendar.add(a, e.scope.taint())?;
        e.hub.changed("calendar");
        planned("Added", text, clash, "calendar_remove", json!({"id": id}))
    }),
    change("calendar_change", "Changes an event. Only what is given changes. A repeating event changes on all its days.", "id:int:number from calendar_list;title:string?:;start:string?:2026-12-30 14:00, or only the date for all day;end:string?:as in calendar_add;place:string?:;notes:string?:;repeat:never|daily|weekdays|weekly|monthly|yearly?:;until:string?:last day it repeats, or none;remind:string?:minutes before, or none", |e, a, _| {
        let (text, clash, old) = e.hub.calendar.change(a["id"].as_u64().unwrap_or(0), a, e.scope.taint())?;
        e.hub.changed("calendar");
        planned("Changed", text, clash, "calendar_put", json!({"event": old}))
    }),
    change("calendar_remove", "Removes an event from the calendar.", "id:int:number from calendar_list;day:string?:for a repeating event, the only day to remove", |e, a, _| {
        let (text, old) = e.hub.calendar.remove(a["id"].as_u64().unwrap_or(0), s(a, "day"))?;
        e.hub.changed("calendar");
        undoable(text, "calendar_put", json!({"event": old}))
    }),
    Tool { hidden: true, ..change("calendar_put", "", "event:object:", |e, a, _| {
        let t = e.hub.calendar.put(&a["event"])?;
        e.hub.changed("calendar");
        say(t)
    }) },
    // Connectors
    read("connectors_list", "The owner's connected services.", "", |e, _, _| say(e.hub.connectors.text())),
    Tool { untrusted: true, ..read("connector_tools", "What a connected service can do, with the arguments each action takes.", "connector:string:name", |e, a, _| say(e.hub.connectors.describe(s(a, "connector"))?)) },
    Tool { check: |e, a| {
        let read_only = e.hub.connectors.read_only(s(a, "connector"), s(a, "action"))?;
        Ok(Check { class: Some(if read_only { Class::Browse } else { Class::Send }), rule: Some(format!("connector:{}.{}", s(a, "connector"), s(a, "action"))), ..Check::default() })
    }, untrusted: true, private: true, ..change("connector_call", "Runs an action of a connected service. Look it up with connector_tools first.", "connector:string:name;action:string:action name;arguments:object:arguments for the action", |e, a, _| {
        say(e.hub.connectors.call(s(a, "connector"), s(a, "action"), &a["arguments"])?)
    }) },
    Tool { check: |_, a| why(format!("This connects Optimus to {}. That service will receive what Optimus sends it.", s(a, "url"))), ..change("connector_add", "Connects a service that offers an MCP address. The owner enters its access key separately.", "name:string:short name, letters and digits;url:string:https address", |e, a, _| {
        let t = e.hub.connectors.add(s(a, "name"), s(a, "url"))?;
        e.hub.changed("connectors");
        undoable(t, "connector_remove", json!({"name": a["name"]}))
    }) },
    change("connector_remove", "Disconnects a service.", "name:string:name", |e, a, _| {
        e.hub.connectors.remove(s(a, "name"))?;
        e.hub.changed("connectors");
        say(format!("{} is disconnected.", s(a, "name")))
    }),
    Tool { class: Class::Browse, ..change("browser_close", "Closes the browser and frees its memory.", "", |e, _, _| {
        e.hub.browser.lock().unwrap().take();
        say("The browser is closed.")
    }) },
];

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

struct Param<'a> {
    name: &'a str,
    kind: &'a str,
    optional: bool,
    help: &'a str,
}
fn params(spec: &str) -> impl Iterator<Item = Param<'_>> {
    spec.split(';').filter(|p| !p.is_empty()).map(|p| {
        let mut i = p.splitn(3, ':');
        let (name, kind, help) = (i.next().unwrap(), i.next().unwrap(), i.next().unwrap());
        Param { name, kind: kind.trim_end_matches('?'), optional: kind.ends_with('?'), help }
    })
}
/// Tool list sent to the model. The order never changes, which keeps the provider's cache warm.
pub fn schemas() -> Vec<Value> {
    TOOLS.iter().filter(|t| !t.hidden).map(|t| {
        let (mut props, mut req) = (Map::new(), vec![]);
        for p in params(t.params) {
            let mut v = match p.kind {
                "string" => json!({"type": "string"}),
                "int" => json!({"type": "integer"}),
                "bool" => json!({"type": "boolean"}),
                "object" => json!({"type": "object"}),
                c => json!({"type": "string", "enum": c.split('|').collect::<Vec<_>>()}),
            };
            v["description"] = json!(p.help);
            props.insert(p.name.into(), v);
            if !p.optional {
                req.push(p.name);
            }
        }
        json!({"name": t.name, "description": t.desc, "input_schema": {"type": "object", "properties": props, "required": req, "additionalProperties": false}})
    }).collect()
}
/// Model output is never assumed to match the schema.
pub fn validate(t: &Tool, a: &Value) -> Res<()> {
    let m = a.as_object().ok_or("Arguments must be an object.")?;
    for p in params(t.params) {
        match m.get(p.name) {
            None if p.optional => {}
            None => return Err(format!("{} is missing.", p.name)),
            Some(v) => {
                let ok = match p.kind {
                    "string" => v.is_string(),
                    "int" => v.is_u64(),
                    "bool" => v.is_boolean(),
                    "object" => v.is_object(),
                    c => v.as_str().is_some_and(|s| c.split('|').any(|x| x == s)),
                };
                if !ok {
                    return Err(format!("{} must be {}.", p.name, p.kind.replace('|', " or ")));
                }
            }
        }
    }
    match m.keys().find(|k| !params(t.params).any(|p| p.name == *k)) {
        Some(k) => Err(format!("{k} is not an option of {}.", t.name)),
        None => Ok(()),
    }
}
/// A search on Spotify leaves the device, so it follows the rules for the web.
fn music_check(e: &Env, a: &Value) -> Res<Check> {
    let out = s(a, "from") == "spotify" || s(a, "from") != "mine" && e.hub.music.spotify.connected() && !s(a, "query").is_empty();
    Ok(Check { class: out.then_some(Class::Browse), ..Check::default() })
}
/// Plain words for the approval card, built from the real arguments.
pub fn describe(t: &Tool, a: &Value, seen: &Value) -> String {
    // The first line is the action in plain words; the rest are details.
    let (label, site) = (seen["label"].as_str().filter(|l| !l.is_empty()).unwrap_or("an unlabeled control"), seen["site"].as_str().unwrap_or(""));
    let known = match t.name {
        "browser_open" => Some(format!("Open {}", clip(s(a, "url"), 200))),
        "browser_click" | "browser_click_at" => Some(format!("Click {label:?}\n  on {site}")),
        "browser_key" if s(a, "key") == "Enter" && !site.is_empty() => Some(format!("Press Enter in {label:?}\n  on {site}")),
        "browser_read" => Some("Read the page".into()),
        "browser_screenshot" => Some("Look at the page".into()),
        "agent_start" => Some(format!("Start an agent: {}\n  {}", s(a, "title"), clip(s(a, "task"), 600))),
        "agent_wait" => Some("Wait for agents".into()),
        "schedule_add" => Some(format!("Schedule: {}\n  when: {}\n  {}", s(a, "title"), s(a, "cron"), clip(s(a, "task"), 600))),
        "file_write" => Some(format!("Save {}\n  {}", s(a, "path"), clip(s(a, "content"), 400))),
        "file_move" => Some(format!("Move {}\n  to {}", s(a, "from"), s(a, "to"))),
        "file_trash" => Some(format!("Move {} to the trash", s(a, "path"))),
        "calendar_add" => Some(format!("Add to the calendar: {}\n  {} {}", s(a, "title"), s(a, "start"), s(a, "repeat"))),
        "calendar_change" => Some("Change an event in the calendar".into()),
        "calendar_remove" => Some("Remove an event from the calendar".into()),
        "calendar_list" => Some("Look in the calendar".into()),
        "connector_call" => Some(format!("{}: {}\n  {}", s(a, "connector"), s(a, "action"), clip(&a["arguments"].to_string(), 800))),
        "browser_upload" => Some(format!("Upload {}\n  to {site}", s(a, "path"))),
        "browser_download" => Some(format!("Download {label:?}\n  from {site}")),
        "screen_view" => Some("Look at the screen".into()),
        "app_read" => Some("Read the app".into()),
        "app_press" => Some(format!("Press {label:?}\n  in {site}")),
        "app_type" => Some(format!("Type in {label:?}\n  in {site}\n  {}", clip(s(a, "text"), 400))),
        "memory_save" => Some(format!("Remember: {}", s(a, "text"))),
        "memory_search" | "conversations_search" => Some("Look in memory".into()),
        "say" => Some("Speak".into()),
        "music_play" if s(a, "query").is_empty() => Some("Play music".into()),
        "music_play" => Some(format!("Play {}", s(a, "query"))),
        "music_status" => Some("See what is playing".into()),
        "music_search" => Some("Look for music".into()),
        "media" => Some(match s(a, "action") { "play" => "Play", "pause" => "Pause", "next" => "Next song", "previous" => "Previous song", _ => "Stop the music" }.into()),
        "system_status" => Some("Check the system".into()),
        _ => None,
    };
    if let Some(k) = known {
        return k;
    }
    let mut o = t.name.replace('_', " ");
    let hide = ["password"];
    for (k, v) in a.as_object().into_iter().flatten() {
        let shown = if hide.contains(&k.as_str()) { "(hidden)".into() } else { v.as_str().map(|s| clip(s, 300)).unwrap_or(v.to_string()) };
        o += &format!("\n  {k}: {shown}");
    }
    o
}

/// The browser, reserved for one action and pointed at the caller's own tabs.
struct Tabs<'a>(MutexGuard<'a, Option<Browser>>);
impl Deref for Tabs<'_> {
    type Target = Browser;
    fn deref(&self) -> &Browser {
        self.0.as_ref().unwrap()
    }
}
impl DerefMut for Tabs<'_> {
    fn deref_mut(&mut self) -> &mut Browser {
        self.0.as_mut().unwrap()
    }
}
fn browser(e: &Env) -> Res<Tabs<'_>> {
    let mut g = e.hub.browser.lock().unwrap_or_else(|p| p.into_inner());
    if !g.as_ref().is_some_and(|b| b.alive()) {
        *g = None;
        *g = Some(Browser::start(&e.hub.ctl.cfg, e.hub.gate()?)?);
    }
    g.as_mut().unwrap().enter(e.scope.chat, true)?;
    Ok(Tabs(g))
}
fn open_browser(e: &Env) -> Res<Tabs<'_>> {
    let none = "The browser is not open. Use browser_open first.";
    let mut g = e.hub.browser.lock().unwrap_or_else(|p| p.into_inner());
    g.as_mut().filter(|b| b.alive()).ok_or(none)?.enter(e.scope.chat, false).map_err(|_| none)?;
    Ok(Tabs(g))
}

fn privileged(args: &[&str], timeout: u64) -> Res<String> {
    let mut v = vec!["sudo", "-n", "/usr/local/libexec/optimus-priv"];
    v.extend(args);
    run(&v, timeout)
}

fn system_status() -> Res<Out> {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mem = read("/proc/meminfo");
    let kb = |k: &str| mem.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0);
    let up = read("/proc/uptime").split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut o = format!("Memory: {} of {} MB used\nUp for: {}\n", (kb("MemTotal") - kb("MemAvailable")) / 1024, kb("MemTotal") / 1024, span(up));
    if let Ok(t) = read("/sys/class/thermal/thermal_zone0/temp").trim().parse::<f64>() {
        o += &format!("Temperature: {:.0} C\n", t / 1000.0);
    }
    o += &format!("Load: {}\n", read("/proc/loadavg").split(' ').take(3).collect::<Vec<_>>().join(" "));
    if let Ok(d) = run(&["df", "-h", "--output=used,size,avail", "/"], 5) {
        let v: Vec<&str> = d.lines().last().unwrap_or("").split_whitespace().collect();
        if v.len() == 3 {
            o += &format!("Disk: {} of {} used, {} free\n", v[0], v[1], v[2]);
        }
    }
    if let Ok(n) = run(&["nmcli", "-t", "-f", "TYPE,STATE,CONNECTION", "dev"], 5) {
        o += &n.lines().filter(|l| l.contains(":connected:")).map(|l| format!("Network: {}\n", l.replace(":connected:", " "))).collect::<String>();
    }
    say(o.trim_end())
}

pub fn mic_level() -> Option<(u64, bool)> {
    level("mic").ok()
}
fn level(target: &str) -> Res<(u64, bool)> {
    let (id, name) = if target == "mic" { ("@DEFAULT_AUDIO_SOURCE@", "microphone") } else { ("@DEFAULT_AUDIO_SINK@", "speaker") };
    let t = run(&["wpctl", "get-volume", id], 5).map_err(|_| format!("No {name} is connected."))?;
    // Without a microphone the sound system offers what the speaker plays instead. Muting that would mute the speaker.
    if target == "mic" && run(&["wpctl", "inspect", id], 5).is_ok_and(|i| i.contains("\"Audio/Sink\"")) {
        return Err("No microphone is connected.".into());
    }
    let v = t.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()).ok_or(format!("No {name} is connected."))?;
    Ok(((v * 100.0).round() as u64, t.contains("MUTED")))
}
fn show_level(target: &str) -> String {
    let n = if target == "mic" { "Microphone" } else { "Speaker" };
    match level(target) {
        Ok((v, m)) => format!("{n}: {v}%{}", if m { ", muted" } else { "" }),
        Err(e) => e,
    }
}
fn audio_status() -> Res<Out> {
    let st = run(&["wpctl", "status"], 5).map_err(|_| "The sound system is not running.".to_string())?;
    let audio: Vec<&str> = st.lines().skip_while(|l| !l.starts_with("Audio")).take_while(|l| !l.starts_with("Video")).collect();
    say(format!("{}\n{}\n\n{}", show_level("speaker"), show_level("mic"), audio.join("\n")))
}
fn audio_set(a: &Value) -> Res<Out> {
    let t = s(a, "target");
    let id = if t == "mic" { "@DEFAULT_AUDIO_SOURCE@" } else { "@DEFAULT_AUDIO_SINK@" };
    let (old, was) = level(t)?;
    if a["percent"].is_null() && a["muted"].is_null() {
        return Err("Give a level or a mute setting.".into());
    }
    if let Some(p) = a["percent"].as_u64() {
        if p > 100 {
            return Err("The level goes from 0 to 100.".into());
        }
        run(&["wpctl", "set-volume", id, &format!("{p}%")], 5)?;
    }
    if let Some(m) = a["muted"].as_bool() {
        run(&["wpctl", "set-mute", id, if m { "1" } else { "0" }], 5)?;
    }
    let (v, m) = level(t)?;
    // Reports what the device says now, not what was requested.
    if a["percent"].as_u64().is_some_and(|p| p.abs_diff(v) > 1) || a["muted"].as_bool().is_some_and(|x| x != m) {
        return Err(format!("The change did not take effect. {}", show_level(t)));
    }
    undoable(show_level(t), "audio_set", json!({"target": t, "percent": old, "muted": was}))
}

fn wifi_active() -> Option<String> {
    run(&["nmcli", "-t", "-f", "TYPE,NAME", "con", "show", "--active"], 5).ok()?.lines().find_map(|l| l.strip_prefix("802-11-wireless:").map(String::from))
}
fn wifi_power_check(_: &Env, a: &Value) -> Res<Check> {
    if a["on"] == false && wifi_active().is_some() {
        return why("Turning Wi-Fi off disconnects this device, including remote screens. You would need a cable or keyboard to turn it back on.");
    }
    Ok(Check::default())
}
fn wifi_connect(a: &Value) -> Res<Out> {
    let (ssid, old) = (s(a, "ssid"), wifi_active());
    let mut c = vec!["nmcli", "-w", "40", "dev", "wifi", "connect", ssid];
    if !s(a, "password").is_empty() {
        c.extend(["password", s(a, "password")]);
    }
    let r = run(&c, 50);
    let online = r.is_ok() && matches!(run(&["nmcli", "networking", "connectivity", "check"], 15).as_deref(), Ok("full" | "portal"));
    if online {
        let t = format!("Connected to {}.", wifi_active().unwrap_or_default());
        return match old {
            Some(o) if o != ssid => undoable(t, "wifi_connect", json!({"ssid": o})),
            _ => say(t),
        };
    }
    let e = r.err().unwrap_or("The network has no internet access.".into());
    match old {
        Some(o) => {
            let back = run(&["nmcli", "-w", "40", "con", "up", &o], 50).is_ok();
            Err(format!("Could not use {ssid}: {e} {}", if back { format!("Went back to {o}.") } else { format!("Could not go back to {o} either.") }))
        }
        None => Err(e),
    }
}
fn bluetooth(a: &Value) -> Res<Out> {
    let addr = s(a, "address");
    let act = s(a, "action");
    if matches!(act, "connect" | "disconnect" | "pair") && !(addr.len() == 17 && addr.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')) {
        return Err("Give a device address such as AA:BB:CC:DD:EE:FF.".into());
    }
    match act {
        "on" | "off" => {
            run(&["bluetoothctl", "power", act], 10)?;
            undoable(format!("Bluetooth is {act}."), "bluetooth", json!({"action": if act == "on" { "off" } else { "on" }}))
        }
        "scan" => {
            let _ = run(&["bluetoothctl", "--timeout", "8", "scan", "on"], 15);
            say(run(&["bluetoothctl", "devices"], 5)?)
        }
        "devices" => say(run(&["bluetoothctl", "devices"], 5)?),
        _ => {
            run(&["bluetoothctl", act, addr], 40)?;
            let i = run(&["bluetoothctl", "info", addr], 5)?;
            say(i.lines().filter(|l| ["Name", "Paired", "Connected"].iter().any(|k| l.trim().starts_with(k))).collect::<Vec<_>>().join("\n"))
        }
    }
}

/// The main part of an app's description. Comments may come before it, other parts after it.
fn entry(t: &str) -> &str {
    let from = t.find("[Desktop Entry]").map_or(t.len(), |n| n + 15);
    t[from..].split("\n[").next().unwrap_or("")
}
/// (name, desktop file) for each app that wants to be shown.
fn apps() -> Vec<(String, String)> {
    let mut v = vec![];
    for d in [PathBuf::from("/usr/share/applications"), home().join(".local/share/applications")] {
        for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let t = std::fs::read_to_string(f.path()).unwrap_or_default();
            let main = entry(&t);
            let get = |k: &str| main.lines().find_map(|l| l.strip_prefix(k)).map(|s| s.trim().to_string());
            // The normal browser is left out: web pages go through the secure one.
            if get("NoDisplay=").as_deref() == Some("true") || get("Type=").as_deref() != Some("Application") || get("Exec=").is_some_and(|e| e.contains("chromium")) {
                continue;
            }
            if let Some(n) = get("Name=") {
                v.push((n, f.path().display().to_string()));
            }
        }
    }
    v.sort();
    v
}
pub fn theme() -> String {
    std::fs::read_to_string(data_dir().join("theme")).ok().filter(|t| t == "dark").unwrap_or("light".into())
}
/// Apps with their pictures, for the launcher.
pub fn app_list() -> Vec<Value> {
    apps().into_iter().filter(|a| shown(&a.0)).map(|(n, f)| {
        let t = std::fs::read_to_string(&f).unwrap_or_default();
        let i = t.lines().find_map(|l| l.strip_prefix("Icon=")).and_then(|i| crate::system::icon(i.trim()));
        json!({"name": n, "icon": i})
    }).collect()
}
/// Helpers of other apps are not apps anyone starts by hand.
fn shown(n: &str) -> bool {
    !matches!(n, "Foot Client" | "Foot Server" | "Desktop Preferences" | "Mousepad Settings" | "Text Editor Settings")
}
/// The package an app came with. Apps that are part of the system stay.
fn app_package(name: &str) -> Res<String> {
    let all = apps();
    let (_, f) = all.iter().find(|a| a.0.eq_ignore_ascii_case(name)).ok_or(format!("There is no app called {name:?}."))?;
    run(&["dpkg", "-S", f], 10).ok().and_then(|o| o.split(':').next().map(String::from)).ok_or("This app was not installed from the system's software.".into())
}
/// What the system bar shows. Fast, local and read-only.
pub fn desk(full: bool) -> Value {
    let windows: Vec<Value> = run(&["wlrctl", "toplevel", "list"], 3).unwrap_or_default().lines().filter_map(|l| l.split_once(": "))
        .filter(|(a, _)| !a.contains("optimus")).map(|(a, t)| json!({"app": a.trim(), "title": clip(t.trim(), 40)})).collect();
    let away = run(&["wlrctl", "toplevel", "list", "state:minimized"], 3).unwrap_or_default().lines().filter(|l| l.contains(": ") && !l.contains("optimus")).count();
    let covered = windows.len() > away;
    if !full {
        return json!({"event": "desk", "windows": windows, "covered": covered});
    }
    let snd = |t: &str| level(t).map(|(v, m)| json!({"percent": v, "muted": m})).unwrap_or(Value::Null);
    json!({"event": "desk", "full": true, "windows": windows, "covered": covered, "speaker": snd("speaker"), "mic": snd("mic"), "wifi": wifi_active(), "display": crate::system::display_status(),
        "status": system_status().map(|o| o.text).unwrap_or_default()})
}
/// Programs built with these toolkits use the new kind of screen. Anything else may be Qt 5, also through a script or an add-on.
fn needs_old_screen(program: &str) -> bool {
    let f = if program.contains('/') { Some(PathBuf::from(program)) } else { std::env::var("PATH").unwrap_or_default().split(':').chain(["/usr/games"]).map(|d| Path::new(d).join(program)).find(|f| f.exists()) };
    let b = f.and_then(|f| std::fs::read(f).ok()).unwrap_or_default();
    let has = |w: &[u8]| b.windows(w.len()).any(|x| x == w);
    !(b.starts_with(b"\x7fELF") && [&b"libgtk-3.so"[..], b"libgtk-4.so", b"libQt6Gui.so", b"libQt6Widgets.so"].iter().any(|w| has(w)))
}
fn app_open(name: &str) -> Res<Out> {
    let all = apps();
    let low = name.to_lowercase();
    let hit = all.iter().find(|a| a.0.to_lowercase() == low).or_else(|| {
        let mut m = all.iter().filter(|a| a.0.to_lowercase().contains(&low));
        m.next().filter(|_| m.next().is_none())
    });
    let (n, file) = hit.ok_or(format!("There is no single app called {name:?}. Use apps_list, or install it."))?;
    let t = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let exec = t.lines().find_map(|l| l.strip_prefix("Exec=")).ok_or("This app cannot be started.")?;
    let term = t.split("\n[").next().unwrap_or("").lines().any(|l| l.trim() == "Terminal=true");
    let mut argv: Vec<String> = exec.split_whitespace().filter(|w| !w.starts_with('%')).map(|w| w.trim_matches('"').to_string()).collect();
    if term {
        argv.insert(0, "foot".into());
    }
    if argv.len() == 1 && argv[0].rsplit('/').next() == Some("arduino") {
        // Without a sketch, Debian's version stays at its opening picture for ever.
        let f = home().join("Arduino/sketch/sketch.ino");
        if !f.exists() {
            std::fs::create_dir_all(f.parent().unwrap()).and_then(|_| std::fs::write(&f, "void setup() {\n}\n\nvoid loop() {\n}\n")).map_err(|e| e.to_string())?;
        }
        argv.push(f.to_string_lossy().into());
    }
    crate::ax::switch_on();
    let _x = needs_old_screen(argv.first().map_or("", |s| s)).then(crate::ax::tell_old_screen).flatten();
    let before = run(&["wlrctl", "toplevel", "list"], 5).unwrap_or_default();
    let mut c = std::process::Command::new(argv.first().ok_or("This app cannot be started.")?);
    use std::os::unix::process::CommandExt;
    // Asks each kind of app to describe its buttons, so Optimus can work it by name.
    // Games live in a folder of their own.
    c.env("PATH", format!("{}:/usr/local/games:/usr/games", std::env::var("PATH").unwrap_or("/usr/local/bin:/usr/bin:/bin".into())));
    c.envs([("GTK_A11Y", "atspi"), ("GTK_MODULES", "gail:atk-bridge"), ("QT_ACCESSIBILITY", "1"), ("ACCESSIBILITY_ENABLED", "1"), ("GNOME_ACCESSIBILITY", "1"), ("SAL_USE_VCLPLUGIN", "gtk3"),
        // Without this, windows of Java apps stay empty here.
        ("_JAVA_AWT_WM_NONREPARENTING", "1")]);
    // Java stops if it is asked for a reader that is not installed.
    if Path::new("/usr/share/java/java-atk-wrapper.jar").exists() {
        c.env("JAVA_TOOL_OPTIONS", "-Djavax.accessibility.assistive_technologies=org.GNOME.Accessibility.AtkWrapper -Xbootclasspath/a:/usr/share/java/java-atk-wrapper.jar");
    }
    let mut child = c.args(&argv[1..]).process_group(0).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("{n} did not start: {e}"))?;
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if run(&["wlrctl", "toplevel", "list"], 5).unwrap_or_default() != before {
            std::thread::spawn(move || child.wait());
            return say(format!("{n} is open."));
        }
        if let Ok(Some(st)) = child.try_wait() {
            if !st.success() {
                return Err(format!("{n} closed right after starting."));
            }
        }
    }
    std::thread::spawn(move || child.wait());
    say(format!("{n} was started, but no window has appeared yet."))
}

/// Keys would land in the password field. Asked again right before each press, because an approval can take a while.
fn unlocked() -> Res<()> {
    if crate::system::locked() { Err("The screen is locked. Only the owner can open it.".into()) } else { Ok(()) }
}
/// Screen control must not become a way around the browser rules, the sandbox or the approvals.
/// A click lands on whatever is under it, so what matters is which windows are showing, not which has focus.
fn screen_check(_: &Env, a: &Value) -> Res<Check> {
    unlocked()?;
    let list = run(&["wlrctl", "toplevel", "list"], 5).map_err(|_| "There is no screen to control.".to_string())?;
    let is = |app: &str, state: &str| run(&["wlrctl", "toplevel", "find", &format!("app_id:{app}"), &format!("state:{state}")], 5).is_ok();
    let ids: Vec<&str> = list.lines().filter_map(|l| l.split(':').next()).map(str::trim).filter(|i| !i.is_empty()).collect();
    if ids.iter().any(|i| i.to_lowercase().contains("chromium") && !is(i, "minimized")) {
        return Err("The browser is showing. Use the browser tools for it, or minimize it first with the window tool.".into());
    }
    let (_, h) = crate::system::bounds();
    if a["x"].as_u64().is_some_and(|x| x < PANEL) || a["y"].as_u64().is_some_and(|y| y + DOCK > h) {
        return Err("The left side and the dock belong to the owner. They cannot be clicked.".into());
    }
    if !ids.iter().any(|i| !i.contains("optimus") && is(i, "focused")) {
        return Err("No app is in front. Open one, or bring one forward with the window tool.".into());
    }
    let terminal = ids.iter().any(|i| ["foot", "term", "konsole", "kitty", "alacritty"].iter().any(|t| i.to_lowercase().contains(t)));
    Ok(Check { why: terminal.then(|| "A terminal is open, so this input could run any command.".into()), ..Check::default() })
}
/// The owner says once per conversation that an app may be worked. Text inside it could otherwise steer the AI.
fn app_ok(e: &Env, seen: &Value) -> Option<String> {
    let app = seen["site"].as_str().unwrap_or("");
    (!e.scope.granted(app)).then(|| format!("Optimus wants to work in {app}. Your OK covers ordinary buttons and typing there until this conversation ends."))
}
/// Space kept free for the control panel and the dock. Matches system/labwc/rc.xml and shell/ui/shell.slint.
const PANEL: u64 = 400;
const DOCK: u64 = 80;
fn screen_view() -> Res<Out> {
    let f = crate::util::runtime_dir().join("optimus-screen.png");
    std::thread::sleep(std::time::Duration::from_millis(250));
    run(&["grim", "-s", "1", "-t", "png", "-l", "3", f.to_str().unwrap()], 10).map_err(|e| format!("The screen could not be captured: {e}"))?;
    let b = std::fs::read(&f).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&f);
    let w = run(&["wlrctl", "toplevel", "list"], 5).unwrap_or_default();
    Ok(Out { text: format!("The screen now. Open windows:\n{w}"), image: Some(("image/png", base64::engine::general_purpose::STANDARD.encode(b))), undo: None, taint: Taint::default() })
}
/// What the app in front says now. A picture is only taken of apps that cannot describe themselves.
fn after_keys(e: &Env) -> Res<Out> {
    std::thread::sleep(std::time::Duration::from_millis(350));
    e.hub.apps.front(e.scope.chat).map_or_else(screen_view, say)
}
fn screen_click(e: &Env, a: &Value) -> Res<Out> {
    unlocked()?;
    e.hub.ctl.mark_ai_input();
    // The pointer tool moves by distance, so start from the corner.
    run(&["wlrctl", "pointer", "move", "-20000", "-20000"], 5)?;
    run(&["wlrctl", "pointer", "move", &a["x"].to_string(), &a["y"].to_string()], 5)?;
    for _ in 0..if a["double"] == true { 2 } else { 1 } {
        run(&["wlrctl", "pointer", "click", "left"], 5)?;
    }
    e.hub.ctl.mark_ai_input();
    screen_view()
}
/// Types into a field that only listens to the keyboard. The same rules hold as for typing on the screen.
fn by_keys(e: &Env, n: u64, text: &str) -> Res<String> {
    e.hub.apps.enter(e.scope.chat, n, text)?;
    if let Some(w) = screen_check(e, &Value::Null)?.why {
        return Err(w);
    }
    e.hub.ctl.mark_ai_input();
    let r = run(&["wtype", "-s", "120", "-M", "ctrl", "-k", "a", "-m", "ctrl", "-s", "60", "--", text], 30);
    e.hub.ctl.mark_ai_input();
    r?;
    std::thread::sleep(std::time::Duration::from_millis(200));
    Ok(e.hub.apps.holds(e.scope.chat, n, text).unwrap_or("Typed with the keyboard. Use app_read to see the result.".into()))
}
fn screen_key(e: &Env, k: &str) -> Res<Out> {
    let mut parts: Vec<&str> = k.split('+').collect();
    let key = parts.pop().filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).ok_or("Unknown key.")?;
    let mut c = vec!["wtype", "-s", "120"];
    for m in &parts {
        if !["ctrl", "alt", "shift", "logo"].contains(m) {
            return Err(format!("{m} is not a modifier key."));
        }
        c.extend(["-M", m]);
    }
    c.extend(["-k", key]);
    for m in &parts {
        c.extend(["-m", m]);
    }
    unlocked()?;
    e.hub.ctl.mark_ai_input();
    run(&c, 5)?;
    e.hub.ctl.mark_ai_input();
    after_keys(e)
}

/// Keeps file tools inside the home folder and away from hidden files, where keys, settings,
/// the action log and login data live. Links that lead outside are refused.
fn safe_path(p: &str) -> Res<PathBuf> {
    let h = home().canonicalize().map_err(|e| e.to_string())?;
    let rel = p.strip_prefix("~/").unwrap_or(p);
    let full = h.join(if rel == "~" { "." } else { rel });
    let mut clean = PathBuf::new();
    for c in full.components() {
        match c {
            std::path::Component::ParentDir => return Err("Paths cannot contain '..'.".into()),
            std::path::Component::CurDir => {}
            o => clean.push(o),
        }
    }
    let mut real = clean.clone();
    let mut tail = vec![];
    while !real.exists() {
        if real.symlink_metadata().is_ok() {
            return Err("That is a broken link.".into());
        }
        tail.push(real.file_name().ok_or("Bad path.")?.to_owned());
        real.pop();
    }
    let mut real = real.canonicalize().map_err(|e| e.to_string())?;
    real.extend(tail.into_iter().rev());
    let inner = real.strip_prefix(&h).map_err(|_| "Only files in the home folder can be used.")?;
    if inner.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("Hidden files are off limits.".into());
    }
    Ok(real)
}
fn move_new(from: &Path, to: &Path) -> Res<()> {
    if from == home().canonicalize().unwrap_or_default() {
        return Err("The home folder cannot be moved.".into());
    }
    if from.symlink_metadata().is_err() {
        return Err("That file does not exist.".into());
    }
    if to.symlink_metadata().is_ok() {
        return Err("Something with that name is already there.".into());
    }
    std::fs::create_dir_all(to.parent().ok_or("Bad path.")?).map_err(|e| e.to_string())?;
    std::fs::rename(from, to).map_err(|e| e.to_string())
}
fn files_list(p: &str) -> Res<Out> {
    let d = safe_path(p)?;
    let mut v: Vec<String> = std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten().filter(|f| !f.file_name().to_string_lossy().starts_with('.')).map(|f| {
        let m = f.metadata().ok();
        let dir = m.as_ref().is_some_and(|m| m.is_dir());
        format!("{}{}", f.file_name().to_string_lossy(), if dir { "/".into() } else { format!(" ({} bytes)", m.map_or(0, |m| m.len())) })
    }).collect();
    v.sort();
    let n = v.len();
    v.truncate(400);
    say(if n == 0 { "The folder is empty.".into() } else { format!("{}{}", v.join("\n"), if n > 400 { format!("\n({} more)", n - 400) } else { String::new() }) })
}
fn file_write(a: &Value) -> Res<Out> {
    let p = safe_path(s(a, "path"))?;
    if p.is_dir() {
        return Err("That is a folder.".into());
    }
    let undo = if p.exists() {
        let id = format!("{}-{}", now(), std::process::id() as u64 ^ crate::util::now().rotate_left(7) ^ s(a, "path").len() as u64);
        let mut keep = data_dir().join("versions").join(&id);
        let mut n = 0;
        while keep.exists() {
            n += 1;
            keep = data_dir().join("versions").join(format!("{id}-{n}"));
        }
        std::fs::create_dir_all(keep.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::copy(&p, &keep).map_err(|e| format!("The old version could not be saved, so nothing was changed: {e}"))?;
        ("restore", json!({"from": keep.file_name().unwrap().to_string_lossy(), "kind": "versions", "path": s(a, "path")}))
    } else {
        ("file_trash", json!({"path": s(a, "path")}))
    };
    crate::util::write_atomic(&p, s(a, "content").as_bytes(), 0o644)?;
    undoable(format!("Saved {} ({} bytes).", s(a, "path"), s(a, "content").len()), undo.0, undo.1)
}
fn restore(a: &Value) -> Res<Out> {
    let id = s(a, "from");
    if id.contains('/') || id.starts_with('.') {
        return Err("Bad saved item.".into());
    }
    let (from, to) = (data_dir().join(s(a, "kind")).join(id), safe_path(s(a, "path"))?);
    if s(a, "kind") == "versions" {
        crate::util::write_atomic(&to, &std::fs::read(&from).map_err(|e| e.to_string())?, 0o644)?;
    } else {
        move_new(&from, &to)?;
    }
    say(format!("Restored {}.", s(a, "path")))
}
fn shell_run(cmd: &str) -> Res<Out> {
    let work = home().join("Optimus");
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let w = work.to_str().ok_or("Bad home path.")?;
    let r = run(&[
        // The helper's own environment is visible inside, so it starts with an empty one.
        "env", "-i", "PATH=/usr/bin:/bin", "bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--setenv", "PATH", "/usr/bin:/bin", "--setenv", "HOME", "/work",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib", "--symlink", "usr/sbin", "/sbin",
        "--ro-bind-try", "/etc/alternatives", "/etc/alternatives", "--ro-bind-try", "/etc/localtime", "/etc/localtime",
        "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--bind", w, "/work", "--chdir", "/work", "bash", "-c", &format!("ulimit -v 1000000 || exit 1; {cmd}"),
    ], 60);
    r.and_then(|o| say(if o.is_empty() { "The command finished with no output.".into() } else { clip(&o, 20000) }))
}

pub fn span(sec: u64) -> String {
    let p = |n: u64, w: &str| if n == 1 { format!("1 {w}") } else { format!("{n} {w}s") };
    let v: Vec<String> = [(sec / 86400, "day"), (sec / 3600 % 24, "hour"), (sec / 60 % 60, "minute"), (sec % 60, "second")].iter().filter(|x| x.0 > 0).take(2).map(|x| p(x.0, x.1)).collect();
    if v.is_empty() { "0 seconds".into() } else { v.join(" ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_app_is_found_whatever_surrounds_its_entry() {
        for t in ["[Desktop Entry]\nName=A\n[Desktop Action x]\nName=B", "# A licence\n#\n[Desktop Entry]\nName=A\n", "\n[Desktop Entry]\nName=A"] {
            assert_eq!(entry(t).trim(), "Name=A", "{t}");
        }
        assert_eq!(entry("Name=A"), "");
    }
    #[test]
    fn every_tool_has_a_valid_schema_and_unique_name() {
        let mut names = std::collections::HashSet::new();
        for t in TOOLS {
            assert!(names.insert(t.name), "{}", t.name);
            assert!(t.hidden || !t.desc.is_empty());
            let _ = params(t.params).count();
        }
        assert!(schemas().iter().all(|s| s["name"] != "restore"));
    }
    #[test]
    fn bad_arguments_are_refused() {
        let t = find("audio_set").unwrap();
        assert!(validate(t, &json!({"target": "mic", "percent": 30})).is_ok());
        for bad in [json!({"target": "tv"}), json!({}), json!({"target": "mic", "percent": -3}), json!({"target": "mic", "x": 1}), json!("mic"), json!({"target": "mic", "muted": "yes"})] {
            assert!(validate(t, &bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn file_paths_stay_in_home_and_out_of_hidden_files() {
        let d = std::env::temp_dir().join(format!("opt-{}", std::process::id()));
        std::fs::create_dir_all(d.join("notes")).unwrap();
        std::os::unix::fs::symlink("/etc", d.join("escape")).unwrap();
        std::env::set_var("HOME", &d);
        assert!(safe_path("notes/a.txt").is_ok() && safe_path("~/notes").is_ok() && safe_path(".").is_ok());
        for bad in ["../x", "/etc/passwd", "escape/passwd", ".ssh/id", "notes/.env", "notes/../../x", ".config/optimus/config.toml"] {
            assert!(safe_path(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn passwords_never_reach_the_approval_card() {
        let d = describe(find("wifi_connect").unwrap(), &json!({"ssid": "Home", "password": "hunter22"}), &Value::Null);
        assert!(d.contains("Home") && !d.contains("hunter22"));
    }
}
