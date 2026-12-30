//! The Optimus screen. It only shows what the service reports and passes on what the owner decides.
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

/// Older lines are dropped so memory stays flat however long the screen is up.
const KEEP: usize = 60;
const MAIN: i64 = 1;
type Out = Arc<Mutex<Option<UnixStream>>>;

fn send(o: &Out, v: Value) {
    if let Some(s) = o.lock().unwrap().as_mut() {
        let _ = s.write_all(format!("{v}\n").as_bytes());
    }
}
fn text(v: &Value) -> SharedString {
    v.as_str().unwrap_or("").into()
}
fn num(v: &Value) -> i32 {
    v.as_i64().unwrap_or(0) as i32
}
fn list<T: Clone + 'static>(v: &Value, f: impl Fn(&Value) -> T) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v.as_array().into_iter().flatten().map(f).collect::<Vec<_>>())))
}
fn entry(kind: &str, t: &str) -> Entry {
    Entry { kind: kind.into(), text: plain(t).into(), steps: Default::default() }
}
/// Takes out marks that some models write although nobody can see them as formatting here.
fn plain(t: &str) -> String {
    let t = t.replace("**", "");
    let l: Vec<String> = t.lines().map(|l| {
        let s = l.trim_start();
        match s.strip_prefix("- ").or(s.strip_prefix("* ")) {
            Some(r) => format!("\u{2022} {r}"),
            None if s.starts_with('#') => s.trim_start_matches('#').trim_start().into(),
            None => l.into(),
        }
    }).collect();
    l.join("\n") + if t.ends_with('\n') { "\n" } else { "" }
}
fn add(m: ModelRc<Entry>, kind: &str, t: &str) {
    let m = m.as_any().downcast_ref::<VecModel<Entry>>().unwrap();
    // Everything done in a row is shown as one group.
    let state = match kind { "step" => "ok", "failed" => "failed", "denied" => "denied", _ => "" };
    let n = m.row_count();
    let last = if n > 0 { m.row_data(n - 1) } else { None };
    if !state.is_empty() {
        let step = Step { text: capital(t), state: state.into() };
        match last {
            Some(e) if e.kind == "steps" => {
                let mut s: Vec<Step> = e.steps.iter().collect();
                // The line that announced this step now says what went wrong with it.
                if state == "failed" && s.last().is_some_and(|l| l.state == "ok") {
                    s.pop();
                }
                s.push(step);
                m.set_row_data(n - 1, Entry { steps: ModelRc::from(Rc::new(VecModel::from(s))), ..e });
            }
            _ => m.push(Entry { kind: "steps".into(), text: "".into(), steps: ModelRc::from(Rc::new(VecModel::from(vec![step]))) }),
        }
        return;
    }
    if n >= KEEP {
        m.remove(0);
    }
    if kind == "break" {
        if last.is_some_and(|e| e.kind != "break") {
            m.push(entry(kind, ""));
        }
        return;
    }
    m.push(entry(kind, t));
}
/// Shows a saved conversation.
fn fill(v: &Value) -> ModelRc<Entry> {
    let m = ModelRc::from(Rc::new(VecModel::<Entry>::default()));
    for e in v.as_array().into_iter().flatten() {
        let (k, t) = (e["kind"].as_str().unwrap_or(""), e["text"].as_str().unwrap_or(""));
        let k = if k == "step" && t.starts_with("Not allowed") { "denied" } else if k == "bad" && t == "Stopped." { "note" } else { k };
        add(m.clone(), k, t);
    }
    m
}
/// Removes the words still being written, before their final version is added.
fn settle(m: &ModelRc<Entry>) {
    let m = m.as_any().downcast_ref::<VecModel<Entry>>().unwrap();
    if let Some(i) = m.iter().position(|e| e.kind == "live") {
        m.remove(i);
    }
}
fn stream(m: &ModelRc<Entry>, t: &str) {
    let m = m.as_any().downcast_ref::<VecModel<Entry>>().unwrap();
    match m.iter().position(|e| e.kind == "live") {
        Some(i) => {
            let e = m.row_data(i).unwrap();
            m.set_row_data(i, Entry { text: plain(&format!("{}{t}", e.text)).into(), ..e });
        }
        None => m.push(Entry { kind: "live".into(), text: t.trim_start().into(), steps: Default::default() }),
    }
}
/// Pictures are read once and kept, because the list is drawn again whenever something changes.
fn picture(path: &str) -> Option<slint::Image> {
    thread_local!(static SEEN: std::cell::RefCell<std::collections::HashMap<String, Option<slint::Image>>> = Default::default());
    SEEN.with(|s| s.borrow_mut().entry(path.into()).or_insert_with(|| slint::Image::load_from_path(path.as_ref()).ok()).clone())
}
/// A cover, made small at once: some songs carry pictures that would fill the memory.
fn cover(path: &str) -> slint::Image {
    thread_local!(static LAST: std::cell::RefCell<(String, slint::Image)> = Default::default());
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        if l.0 != path {
            let read = || -> Option<slint::Image> {
                let mut r = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
                let mut limit = image::Limits::default();
                (limit.max_image_width, limit.max_image_height, limit.max_alloc) = (Some(4000), Some(4000), Some(64 << 20));
                r.limits(limit);
                let p = r.decode().ok()?.thumbnail(160, 160).into_rgba8();
                Some(slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(p.as_raw(), p.width(), p.height())))
            };
            *l = (path.into(), read().unwrap_or_default());
        }
        l.1.clone()
    })
}
/// Plain names and pictures for the apps that come with the system.
fn app(name: &str, icon: Option<&str>) -> App {
    let (label, own) = match name {
        "Browser" => ("Browser", "browser"),
        "Music" => ("Music", "music"),
        "Calendar" => ("Calendar", "calendar"),
        "Foot" => ("Terminal", "terminal"),
        "Mousepad" => ("Text editor", "text"),
        n if n.starts_with("PCMan") => ("Files", "files"),
        n if n.starts_with("Zathura") => ("PDF viewer", "window"),
        n if n.starts_with("mpv") => ("Media player", "window"),
        "Xarchiver" => ("Archives", "window"),
        "Galculator" => ("Calculator", "calculator"),
        n => (n, "window"),
    };
    // Apps that come with the system wear its own pictures; others bring theirs.
    let picture = if own != "window" { None } else { icon.and_then(picture) }.unwrap_or_default();
    App { name: name.into(), label: label.into(), icon: own.into(), picture }
}
/// Adds the newest value on the right and drops the oldest.
fn slide(m: ModelRc<f32>, v: f32) -> ModelRc<f32> {
    let mut h: Vec<f32> = m.iter().collect();
    h.resize(60, 0.0);
    h.remove(0);
    h.push(v);
    ModelRc::from(Rc::new(VecModel::from(h)))
}
fn size(mb: f64) -> String {
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}
fn sort(ui: &Shell) {
    let mut v: Vec<Task> = ui.get_tasks().iter().collect();
    let n = |s: &SharedString| -> f64 {
        let x: f64 = s.split([' ', '%']).next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
        if s.ends_with("GB") { x * 1024.0 } else { x }
    };
    let cpu = ui.get_by_cpu();
    v.sort_by(|a, b| if cpu { n(&b.cpu).total_cmp(&n(&a.cpu)).then(n(&b.mem).total_cmp(&n(&a.mem))) } else { n(&b.mem).total_cmp(&n(&a.mem)) });
    ui.set_tasks(ModelRc::from(Rc::new(VecModel::from(v))));
}
fn effort_name(i: i32) -> &'static str {
    match i { 2 => "high", 1 => "medium", _ => "low" }
}
fn capital(s: &str) -> SharedString {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default().into()
}
fn queue(ui: &Shell, v: &Value) {
    let a = ui.get_approvals();
    let a = a.as_any().downcast_ref::<VecModel<Approval>>().unwrap();
    let id = num(&v["id"]);
    if a.iter().any(|x| x.id == id) {
        return;
    }
    let what = v["what"].as_str().unwrap_or("");
    let (head, rest) = what.split_once('\n').unwrap_or((what, ""));
    let detail = rest.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    let who = ui.get_chats().iter().find(|c| c.id == num(&v["chat"])).map(|c| c.title).unwrap_or_default();
    a.push(Approval { id, who, what: capital(head), detail: detail.into(), why: text(&v["why"]), offer: v["offer"] == true });
}
/// Spotify is only asked while its list is showing.
fn music(ui: &Shell) -> Value {
    json!({"op": "music", "look": ui.get_page() == "Music" && ui.get_spotify()})
}
fn songs(ui: &Shell) -> Value {
    json!({"op": "songs", "text": ui.get_music_query().as_str(), "from": if ui.get_spotify() { "spotify" } else { "mine" }})
}
/// Asks for the month the chosen day is in, or for this one.
fn month(ui: &Shell) -> Value {
    json!({"op": "calendar", "text": ui.get_cal_picked().get(..7).unwrap_or("")})
}
/// The choices on the calendar's form, in the order they are shown.
const REPEATS: [&str; 5] = ["never", "daily", "weekly", "monthly", "yearly"];
const REMINDS: [&str; 5] = ["none", "0", "10", "60", "1440"];
fn happening(v: &Value) -> Happening {
    let place = |l: &[&str], k: &str| l.iter().position(|x| v[k] == *x).map_or(-1, |i| i as i32);
    Happening { id: num(&v["id"]), title: text(&v["title"]), place: text(&v["place"]), notes: text(&v["notes"]), time: text(&v["time"]), span: text(&v["span"]), all_day: v["all_day"] == true, date: text(&v["date"]), first: text(&v["first"]), from: text(&v["from"]), last: text(&v["last"]), to: text(&v["to"]), repeat: place(&REPEATS, "repeat"), remind: place(&REMINDS, "remind") }
}
/// What to ask of the calendar for a filled-in form.
fn event_args(h: &Happening) -> Value {
    let s = |t: &str| t.trim().to_string();
    let (first, last) = (s(&h.first), s(&h.last));
    let mut a = json!({"title": s(&h.title), "place": s(&h.place), "start": if h.all_day { first.clone() } else { format!("{first} {}", s(&h.from)) }});
    a["end"] = json!(if h.all_day { if last.is_empty() { first } else { last } } else { format!("{last} {}", s(&h.to)).trim().to_string() });
    // A value the form cannot show, such as every weekday, stays as it is.
    for (k, l, i) in [("repeat", &REPEATS, h.repeat), ("remind", &REMINDS, h.remind)] {
        if let Some(v) = l.get(i as usize) {
            a[k] = json!(v);
        }
    }
    if h.id > 0 {
        a["id"] = json!(h.id);
    }
    a
}
fn level(v: &Value) -> Level {
    Level { known: v.is_object(), percent: num(&v["percent"]), muted: v["muted"] == true }
}

/// Updates the screen for one message. Returns what to ask the service for next.
fn show(ui: &Shell, v: &Value) -> Vec<Value> {
    let t = text(&v["text"]);
    let chat = v["chat"].as_i64().unwrap_or(0);
    let log = match chat {
        MAIN => Some(ui.get_log()),
        c if c > 0 && c == ui.get_open_chat() as i64 => Some(ui.get_side_log()),
        _ => None,
    };
    let say = |kind: &str, t: &str| {
        if let Some(l) = &log {
            add(l.clone(), kind, t);
        }
    };
    let state = json!({"op": "state"});
    match v["event"].as_str().unwrap_or("") {
        "state" => {
            ui.set_mode(text(&v["mode"]));
            ui.set_mode_ends(text(&v["ends"]));
            let chats = v["chats"].as_array().cloned().unwrap_or_default();
            ui.set_main_busy(chats.iter().any(|c| c["id"] == MAIN && c["busy"] == true));
            ui.set_working(chats.iter().filter(|c| c["busy"] == true).count() as i32);
            ui.set_active(list(&json!(chats.iter().filter(|c| c["busy"] == true).collect::<Vec<_>>()), |c| Chat { id: num(&c["id"]), title: if c["id"] == MAIN { "Main chat".into() } else { text(&c["title"]) }, ..Default::default() }));
            ui.set_ready(v["ready"] == true);
            let l = &v["lock"];
            ui.set_secured(l["secured"] == true);
            ui.set_lock_start(l["start"] == true);
            ui.set_lock_after(num(&l["after"]));
            ui.global::<C>().set_dark(v["theme"] == "dark");
            let open = ui.get_open_chat();
            ui.set_side_busy(chats.iter().any(|c| num(&c["id"]) == open && c["busy"] == true));
            let side: Vec<Value> = chats.into_iter().filter(|c| c["id"] != MAIN).collect();
            ui.set_chats(list(&json!(side), |c| Chat { id: num(&c["id"]), kind: text(&c["kind"]), title: text(&c["title"]), last: text(&c["last"]), busy: c["busy"] == true }));
            ui.set_feed(list(&v["feed"], |c| Card { id: num(&c["id"]), kind: if c["kind"] == "result" { "agent".into() } else { text(&c["kind"]) }, title: text(&c["title"]), text: text(&c["text"]), when: c["when"].as_str().unwrap_or("").trim_start_matches(&format!("{}, ", ui.get_today())).into(), chat: num(&c["chat"]) }));
            ui.set_jobs(list(&v["schedules"], |c| Job { id: num(&c["id"]), title: text(&c["title"]), task: text(&c["task"]), cron: text(&c["cron"]), next: text(&c["next"]), on: c["on"] == true }));
            ui.set_services(list(&v["connectors"], |c| Service { name: text(&c["name"]), url: text(&c["url"]), state: text(&c["state"]), ok: c["ok"] == true }));
            v["waiting"].as_array().into_iter().flatten().for_each(|p| queue(ui, p));
        }
        "desk" => {
            let apps: Vec<App> = ui.get_apps().iter().collect();
            ui.set_windows(list(&v["windows"], |w| {
                let (id, t) = (w["app"].as_str().unwrap_or(""), w["title"].as_str().unwrap_or(""));
                let own = match id { i if i.contains("hromium") => "browser", "foot" => "terminal", "pcmanfm" => "files", i if i.contains("mousepad") => "text", _ => "window" };
                let t = [("foot", "Terminal"), ("mousepad", "Text editor"), ("pcmanfm", "Files")].iter().find(|(n, _)| t == *n).map_or(t, |(_, l)| *l);
                let low = id.to_lowercase();
                let picture = apps.iter().find(|a| own == "window" && low.contains(&a.name.to_lowercase())).map(|a| a.picture.clone()).unwrap_or_default();
                Win { app: id.into(), title: t.trim_end_matches(" - Chromium").into(), icon: own.into(), picture }
            }));
            ui.set_covered(v["covered"] == true);
            if v["full"] == true {
                ui.set_speaker(level(&v["speaker"]));
                ui.set_mic(level(&v["mic"]));
                ui.set_wifi(text(&v["wifi"]));
                ui.set_status(text(&v["status"]));
                let d = &v["display"];
                ui.set_scale(num(&d["scale"]));
                ui.set_off_after(num(&d["off_after"]));
                ui.set_quiet(d["quiet"] == true);
            }
        }
        "apps" => {
            let mut a = vec![app("Browser", None), app("Calendar", None), app("Music", None)];
            a.extend(v["items"].as_array().into_iter().flatten().map(|a| app(a["name"].as_str().unwrap_or(""), a["icon"].as_str())));
            // The ones used most come first.
            a.sort_by_key(|a| match a.icon.as_str() { "browser" => 0, "files" => 1, "calendar" => 2, "music" => 3, "text" => 4, "terminal" => 5, _ => 6 });
            ui.set_apps(ModelRc::from(Rc::new(VecModel::from(a))));
        }
        "tasks" => {
            let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
            ui.set_cpu(format!("{:.0}%", f("cpu")).into());
            ui.set_cpu_note(v["temp"].as_f64().map(|t| format!("{t:.0} \u{b0}C")).unwrap_or_default().into());
            ui.set_mem(size(f("mem_used")).into());
            ui.set_mem_note(format!("of {}", size(f("mem_total"))).into());
            ui.set_facts(format!("Storage {} of {}     Network {:.0} KB/s down, {:.0} KB/s up     On for {} h {} min", size(f("disk_used")), size(f("disk_total")), f("down"), f("up"), f("uptime") as u64 / 3600, f("uptime") as u64 / 60 % 60).into());
            ui.set_cpu_history(slide(ui.get_cpu_history(), f("cpu") as f32 / 100.0));
            ui.set_mem_history(slide(ui.get_mem_history(), (f("mem_used") / f("mem_total").max(1.0)) as f32));
            ui.set_tasks(list(&v["rows"], |t| Task { name: text(&t["name"]), cpu: format!("{:.1}%", t["cpu"].as_f64().unwrap_or(0.0)).into(), mem: size(t["mem"].as_f64().unwrap_or(0.0)).into(), count: num(&t["count"]), can_end: t["can_end"] == true }));
            sort(ui);
        }
        "models" => {
            let row = |m: &Value| Provider { id: text(&m["id"]), name: text(&m["name"]), base_url: text(&m["base_url"]), model: text(&m["model"]), key: m["key"] == true, active: m["active"] == true, anthropic: m["anthropic"] == true,
                effort: match m["effort"].as_str() { Some("high") => 2, Some("medium") => 1, _ => 0 } };
            ui.set_providers(list(&v["items"], row));
            // Keeps the form on the service being edited, or opens the one in use.
            let id = ui.get_edit().id;
            let all: Vec<Provider> = ui.get_providers().iter().collect();
            if let Some(p) = all.iter().find(|p| p.id == id).or(all.iter().find(|p| p.active)).or(all.first()) {
                if p.id != id || p.model != ui.get_edit().model {
                    ui.set_form_model(p.model.clone());
                    ui.set_form_url(p.base_url.clone());
                }
                ui.set_edit(p.clone());
            }
        }
        "offers" => {
            ui.set_form_wait(false);
            ui.set_form_note("Choose a model from the list.".into());
            ui.set_offers(list(&v["items"], text));
        }
        "ok" | "error" if v["op"] == "model_set" || v["op"] == "model_offers" => {
            ui.set_form_wait(false);
            ui.set_form_bad(v["event"] == "error");
            if v["event"] == "ok" {
                ui.set_form_key("".into());
            }
            ui.set_form_note(t);
            return vec![json!({"op": "models"}), state];
        }
        "error" if t.starts_with("Optimus is using the screen") => {
            ui.set_pw_wait(false);
            ui.set_form_wait(false);
            add(ui.get_log(), "alert", &t);
        }
        "ok" | "error" if v["op"] == "password" => {
            ui.set_pw_wait(false);
            ui.set_pw_bad(v["event"] == "error");
            // Kept only while it can still be corrected.
            ui.set_pw_old("".into());
            if v["event"] == "ok" {
                ui.set_pw_new("".into());
                ui.set_pw_again("".into());
            }
            ui.set_pw_note(t);
            return vec![state];
        }
        "delta" => {
            if let Some(l) = &log {
                stream(l, &t);
            }
        }
        "chat" if chat == ui.get_open_chat() as i64 => {
            ui.set_side_log(fill(&v["log"]));
        }
        "chat" if chat == MAIN => ui.set_log(fill(&v["log"])),
        "break" => add(ui.get_log(), "break", ""),
        "memory" => {
            ui.set_remembers(v["on"] == true);
            ui.set_talks(num(&v["talks"]));
            ui.set_memories(list(&v["items"], |m| Memory { id: num(&m["id"]), text: text(&m["text"]), when: text(&m["when"]), private: m["private"] == true }));
        }
        "calendar" => {
            ui.set_cal_title(text(&v["title"]));
            ui.set_cal_prev(text(&v["prev"]));
            ui.set_cal_next(text(&v["next"]));
            ui.set_cal_today(text(&v["today"]));
            ui.set_soon(list(&v["soon"], |s| Soon { title: text(&s["title"]), when: text(&s["when"]), place: text(&s["place"]), date: text(&s["date"]) }));
            let days = v["days"].as_array().cloned().unwrap_or_default();
            let has = |d: &str| days.iter().any(|x| x["date"] == d && x["inside"] == true);
            if !has(ui.get_cal_picked().as_str()) {
                let t = v["today"].as_str().unwrap_or("");
                ui.set_cal_picked(if has(t) { t.into() } else { format!("{}-01", v["month"].as_str().unwrap_or("")).into() });
            }
            ui.set_cal_days(list(&v["days"], |d| Day { date: text(&d["date"]), n: num(&d["n"]), name: text(&d["name"]), inside: d["inside"] == true, today: d["today"] == true, items: list(&d["items"], happening) }));
        }
        "ok" | "error" if v["tool"].as_str().is_some_and(|t| t.starts_with("calendar_")) => {
            ui.set_cal_wait(false);
            if v["event"] == "ok" {
                ui.set_cal_writing(false);
                ui.set_cal_note(t.lines().find(|l| l.starts_with("At the same time")).unwrap_or("").into());
            } else {
                ui.set_cal_note(t);
            }
        }
        "store" => {
            let mut group = String::new();
            ui.set_products(ModelRc::from(Rc::new(VecModel::from(v["items"].as_array().into_iter().flatten().map(|p| {
                let g = p["group"].as_str().unwrap_or("");
                let head = g != group;
                group = g.into();
                Product { package: text(&p["package"]), name: text(&p["name"]), group: g.into(), about: text(&p["about"]), installed: p["installed"] == true, head }
            }).collect::<Vec<_>>()))));
        }
        "music" => {
            let (n, s) = (|k: &str| num(&v[k]), &v["spotify"]);
            ui.set_playing(Playing { source: text(&v["source"]), id: text(&v["id"]), title: text(&v["title"]), artist: text(&v["artist"]), device: text(&v["device"]), cover: cover(v["cover"].as_str().unwrap_or("")), at: n("at"), secs: n("secs"), on: v["playing"] == true });
            let was = ui.get_spotify_on();
            ui.set_spotify_on(s["connected"] == true);
            ui.set_spotify_wait(s["waiting"] == true);
            if ui.get_spotify_id().is_empty() {
                ui.set_spotify_id(text(&s["client"]));
            }
            if was != ui.get_spotify_on() && ui.get_spotify() {
                return vec![songs(ui)];
            }
        }
        // An answer for the other list may arrive late.
        "songs" if (v["from"] == "spotify") == ui.get_spotify() => {
            ui.set_songs(list(&v["items"], |s| {
                let t = num(&s["secs"]);
                Song { id: text(&s["id"]), title: text(&s["title"]), artist: text(&s["artist"]), album: text(&s["album"]), length: if t > 0 { format!("{}:{:02}", t / 60, t % 60).into() } else { "".into() } }
            }));
            ui.set_speakers(list(&v["devices"], |d| Speaker { id: text(&d["id"]), name: text(&d["name"]), active: d["active"] == true }));
            if v["note"].is_string() {
                ui.set_music_note(text(&v["note"]));
            }
        }
        "ok" | "error" if v["op"] == "spotify" || v["tool"].as_str().is_some_and(|t| t.starts_with("music_") || t == "media") => {
            ui.set_music_note(if v["event"] == "error" || v["op"] == "spotify" && t != "Cancelled." { t } else { "".into() });
            return vec![music(ui)];
        }
        "networks" => {
            ui.set_scanning(false);
            ui.set_wifi_on(v["wifi_on"] == true);
            ui.set_blue(v["bluetooth"] == true);
            ui.set_blue_on(v["bluetooth_on"] == true);
            ui.set_networks(list(&v["wifi"], |n| Network { name: text(&n["ssid"]), signal: num(&n["signal"]), secure: n["secure"] == true, active: n["active"] == true, known: n["known"] == true }));
            ui.set_devices(list(&v["devices"], |d| Device { address: text(&d["address"]), name: text(&d["name"]), paired: d["paired"] == true, connected: d["connected"] == true }));
        }
        "voice" => {
            ui.set_speech(list(&v["services"], |s| Speech { id: text(&s["id"]), name: text(&s["name"]), ready: s["ready"] == true, hear: text(&s["hear"]), say: text(&s["say"]), voice: text(&s["voice"]) }));
            ui.set_aloud(text(&v["aloud"]));
            ui.set_wake(v["wake"] == true);
            let all: Vec<Speech> = ui.get_speech().iter().collect();
            let find = |p: &str| all.iter().find(|s| s.id == v[p]["service"].as_str().unwrap_or("device")).or(all.first()).cloned().unwrap_or_default();
            let or = |a: &Value, b: &SharedString| if a.as_str().unwrap_or("").is_empty() { b.clone() } else { text(a) };
            let (h, s) = (find("hear"), find("say"));
            ui.set_hear_model(or(&v["hear"]["model"], &h.hear));
            ui.set_speak_model(or(&v["say"]["model"], &s.say));
            ui.set_speak_voice(or(&v["say"]["voice"], &s.voice));
            ui.set_hear(h);
            ui.set_speak(s);
        }
        "voice_state" => {
            let s = text(&v["state"]);
            if s == "listening" {
                ui.set_levels(ModelRc::from(Rc::new(VecModel::from(vec![0f32; 32]))));
                ui.set_hint_note("".into());
            }
            ui.set_voice(s);
        }
        "level" => {
            let mut l: Vec<f32> = ui.get_levels().iter().collect();
            l.remove(0);
            l.push(v["value"].as_f64().unwrap_or(0.0) as f32);
            ui.set_levels(ModelRc::from(Rc::new(VecModel::from(l))));
        }
        // Heard on the device, where mistakes are common. The owner reads it over before it is sent.
        "heard" => ui.set_draft(t),
        "ok" | "error" if v["op"] == "listen" => {
            // Answers already arrived in the chat; only a missing request needs a word.
            let quiet = v["event"] == "ok" && !matches!(t.as_str(), "Nothing was heard." | "Check the text and send it.");
            ui.set_hint_note(if quiet { "".into() } else { t });
        }
        "ok" | "error" if v["op"] == "voice_set" => {
            ui.set_speech_bad(v["event"] == "error");
            ui.set_speech_note(t);
            if v["event"] == "ok" {
                ui.set_speech_key("".into());
                return vec![json!({"op": "voice"})];
            }
        }
        "ok" | "error" if matches!(v["tool"].as_str(), Some("package_install" | "package_remove")) => {
            ui.set_changing("".into());
            ui.set_store_note(t);
            return vec![json!({"op": "store", "text": ui.get_store_query().as_str()}), json!({"op": "apps"})];
        }
        "ok" | "error" if matches!(v["tool"].as_str(), Some("wifi_connect" | "wifi_power" | "bluetooth")) => {
            ui.set_net_note(t);
            if v["event"] == "ok" {
                ui.set_joining("".into());
                ui.set_form_key("".into());
            }
            return vec![json!({"op": "networks"}), json!({"op": "desk", "full": true})];
        }
        "opened" => {
            ui.set_open_chat(chat as i32);
            return vec![json!({"op": "chat", "id": chat}), state];
        }
        "changed" if v["what"] == "model" => return vec![state, json!({"op": "models"})],
        "changed" if v["what"] == "music" => return vec![music(ui)],
        "changed" if v["what"] == "calendar" => return vec![month(ui)],
        "changed" if v["what"] == "memory" => return vec![json!({"op": "memory"})],
        "changed" if v["what"] == "voice" => return vec![json!({"op": "voice"})],
        "changed" if v["what"] == "display" => return vec![json!({"op": "desk", "full": true})],
        "changed" => return vec![state],
        "mode" => {
            ui.set_mode(text(&v["mode"]));
            ui.set_mode_ends(text(&v["ends"]));
        }
        "start" => {
            if chat == MAIN {
                ui.set_hint_note("".into());
            }
            say("you", &t);
            return vec![state];
        }
        "step" | "note" | "done" | "failed" if log.as_ref().is_some_and(|l| { settle(l); false }) => {}
        "step" => match v["state"].as_str().unwrap_or("") {
            "running" => say("step", &capital(&t)),
            "refused" => say("denied", &format!("Not allowed: {}", v["what"].as_str().unwrap_or("").lines().next().unwrap_or(""))),
            "failed" => say("failed", &t),
            // A finished step may have opened or closed a window.
            _ => return vec![json!({"op": "desk"})],
        },
        "note" => say("note", &t),
        "done" => {
            say("answer", &t);
            return vec![state, json!({"op": "desk", "full": true})];
        }
        "failed" => {
            // Stopping is the owner's choice, not a fault.
            say(if t == "Stopped." { "note" } else { "bad" }, &t);
            return vec![state];
        }
        // A chat's own result already arrived as an event, so only other refusals are shown here.
        "error" if v["op"] != "ask" && v["op"] != "side" || t.contains("is busy") => add(ui.get_log(), "bad", &t),
        "ok" if v["op"] == "do" => return vec![json!({"op": "desk", "full": true})],
        "alert" | "warning" => add(ui.get_log(), "alert", &t),
        "approval" => queue(ui, v),
        "answered" => {
            let a = ui.get_approvals();
            let a = a.as_any().downcast_ref::<VecModel<Approval>>().unwrap();
            let i = a.iter().position(|x| x.id == num(&v["id"]));
            if let Some(i) = i {
                a.remove(i);
            }
        }
        _ => {}
    }
    vec![]
}

fn listen(ui: Weak<Shell>, out: Out) {
    let path = std::env::var("XDG_RUNTIME_DIR").unwrap_or("/run/user/1000".into()) + "/optimus.sock";
    loop {
        if let Ok(s) = UnixStream::connect(&path) {
            *out.lock().unwrap() = s.try_clone().ok();
            let _ = ui.upgrade_in_event_loop(|ui| {
                ui.set_online(true);
                ui.set_approvals(ModelRc::from(Rc::new(VecModel::<Approval>::default())));
            });
            for m in [json!({"op": "watch"}), json!({"op": "state"}), json!({"op": "apps"}), json!({"op": "chat", "id": MAIN}), json!({"op": "desk", "full": true}), json!({"op": "music"}), json!({"op": "calendar"})] {
                send(&out, m);
            }
            for l in BufReader::new(s).lines() {
                let Ok(l) = l else { break };
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                let o = out.clone();
                let _ = ui.upgrade_in_event_loop(move |ui| show(&ui, &v).into_iter().for_each(|m| send(&o, m)));
            }
            *out.lock().unwrap() = None;
        }
        let _ = ui.upgrade_in_event_loop(|ui| {
            ui.set_online(false);
            ui.set_working(0);
        });
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn tick(ui: &Shell) {
    let o = std::process::Command::new("date").arg("+%H:%M|%A, %-e %B|%a %-e %b").output();
    let s = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    if let [c, d, t] = s.split('|').collect::<Vec<_>>()[..] {
        ui.set_clock(c.into());
        ui.set_date(d.into());
        ui.set_today(t.into());
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = Shell::new()?;
    let _ = slint::set_xdg_app_id("optimus-shell");
    ui.set_log(ModelRc::from(Rc::new(VecModel::<Entry>::default())));
    ui.set_side_log(ModelRc::from(Rc::new(VecModel::<Entry>::default())));
    ui.set_approvals(ModelRc::from(Rc::new(VecModel::<Approval>::default())));
    let out: Out = Arc::default();
    macro_rules! on {
        ($set:ident, |$($a:ident),*| $msg:expr) => {{
            let o = out.clone();
            ui.$set(move |$($a),*| send(&o, $msg));
        }};
    }
    on!(on_ask, |t| json!({"op": "ask", "text": t.as_str()}));
    on!(on_answer, |id, yes, chat| json!({"op": "answer", "id": id, "yes": yes, "chat": chat}));
    on!(on_set_mode, |m| json!({"op": "mode", "text": m.as_str()}));
    on!(on_dismiss, |id| json!({"op": "dismiss", "id": id}));
    on!(on_run_job, |id| json!({"op": "run", "id": id}));
    on!(on_stop, |id| if id == 0 { json!({"op": "stop"}) } else { json!({"op": "stop", "chat": id}) });
    on!(on_focus_window, |app| json!({"op": "do", "tool": "window", "args": {"action": "focus", "app": app.as_str()}}));
    on!(on_home, | | json!({"op": "do", "tool": "show_home", "args": {}}));
    on!(on_end_task, |name| json!({"op": "do", "tool": "task_end", "args": {"name": name.as_str()}}));
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_find_songs(move || {
        let ui = w.unwrap();
        if ui.get_spotify() && !ui.get_spotify_on() {
            ui.set_songs(Default::default());
        } else {
            send(&o, songs(&ui));
        }
        send(&o, music(&ui));
    });
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_pick_song(move |id| send(&o, json!({"op": "do", "tool": "music_pick", "args": {"id": id.as_str(), "query": w.unwrap().get_music_query().as_str()}})));
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_spotify_do(move |id| {
        w.unwrap().set_music_note(if id.len() < 10 { "" } else { "Sign in on the page that opens. Come back here when it says connected." }.into());
        send(&o, json!({"op": "spotify", "text": id.as_str()}));
    });
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_open_app(move |name| if name == "Music" || name == "Calendar" { w.unwrap().invoke_go(name) } else { send(&o, if name == "Browser" { json!({"op": "do", "tool": "browser_open", "args": {"url": "https://duckduckgo.com"}}) } else { json!({"op": "do", "tool": "app_open", "args": {"name": name.as_str()}}) }) });
    on!(on_save_model, |id, url, model, effort, key| json!({"op": "model_set", "service": id.as_str(), "base_url": url.as_str(), "model": model.as_str(), "effort": effort_name(effort), "key": key.as_str()}));
    on!(on_find_models, |id, url, key| json!({"op": "model_offers", "service": id.as_str(), "base_url": url.as_str(), "key": key.as_str()}));
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_load(move |page| {
        if page == "Music" {
            w.unwrap().invoke_find_songs();
        }
        if page == "Calendar" {
            send(&o, month(&w.unwrap()));
        }
        let ops: &[&str] = match page.as_str() { "Apps" => &["apps"], "Store" => &["store"], "Activity" => &["tasks"], "Settings" => &["models", "voice", "memory", "networks"], "Quick" => &["networks"], _ => &[] };
        ops.iter().for_each(|op| send(&o, json!({"op": op})));
    });
    on!(on_listen, |chat| json!({"op": "listen", "chat": chat}));
    on!(on_turn_month, |m| json!({"op": "calendar", "text": m.as_str()}));
    on!(on_save_event, |h| json!({"op": "do", "tool": if h.id > 0 { "calendar_change" } else { "calendar_add" }, "args": event_args(&h)}));
    on!(on_remove_event, |id, day| json!({"op": "do", "tool": "calendar_remove", "args": if day.is_empty() { json!({"id": id}) } else { json!({"id": id, "day": day.as_str()}) }}));
    on!(on_hush, | | json!({"op": "hush"}));
    on!(on_copy, |t| json!({"op": "do", "tool": "clipboard_write", "args": {"text": t.as_str()}}));
    on!(on_say, |t| json!({"op": "do", "tool": "say", "args": {"text": t.as_str()}}));
    on!(on_set_password, |old, new| json!({"op": "password", "old": old.as_str(), "new": new.as_str()}));
    on!(on_set_lock, |start, after| json!({"op": "lock_set", "start": start, "after": after}));
    on!(on_set_wake, |on| json!({"op": "wake", "on": on}));
    on!(on_save_speech, |part, id, model, voice, key| json!({"op": "voice_set", "part": part.as_str(), "service": id.as_str(), "model": model.as_str(), "voice": voice.as_str(), "key": key.as_str()}));
    on!(on_search_store, |t| json!({"op": "store", "text": t.as_str()}));
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_change_app(move |p, get| {
        w.unwrap().set_changing(p.clone());
        w.unwrap().set_store_note(if get { "Installing. This can take a few minutes." } else { "Removing. Optimus asks you to confirm." }.into());
        send(&o, json!({"op": "do", "tool": if get { "package_install" } else { "package_remove" }, "args": {"name": p.as_str()}}));
    });
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_scan(move || {
        w.unwrap().set_scanning(true);
        send(&o, json!({"op": "networks", "scan": true}));
    });
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_join(move |ssid, password| {
        w.unwrap().set_net_note(format!("Connecting to {ssid}").into());
        let args = if password.is_empty() { json!({"ssid": ssid.as_str()}) } else { json!({"ssid": ssid.as_str(), "password": password.as_str()}) };
        send(&o, json!({"op": "do", "tool": "wifi_connect", "args": args}));
    });
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_start_over(move || {
        w.unwrap().set_log(ModelRc::from(Rc::new(VecModel::<Entry>::default())));
        send(&o, json!({"op": "close", "id": MAIN}));
    });
    let w = ui.as_weak();
    ui.on_sort_tasks(move || sort(&w.unwrap()));
    on!(on_do, |tool, args| {
        // JSON written in the interface file, never by a page or a program.
        let args: Value = serde_json::from_str(&args).unwrap_or_default();
        json!({"op": "do", "tool": tool.as_str(), "args": args})
    });
    let (o, w) = (out.clone(), ui.as_weak());
    ui.on_side(move |t| {
        let id = w.unwrap().get_open_chat();
        send(&o, if id == 0 { json!({"op": "side", "text": t.as_str()}) } else { json!({"op": "ask", "chat": id, "text": t.as_str()}) });
    });
    let (o, w) = (out.clone(), ui.as_weak());
    let select = move |id: i32| {
        let ui = w.unwrap();
        ui.set_open_chat(id);
        ui.set_side_log(ModelRc::from(Rc::new(VecModel::<Entry>::default())));
        if id > 0 {
            send(&o, json!({"op": "chat", "id": id}));
        }
        send(&o, json!({"op": "state"}));
    };
    ui.on_select_chat(select.clone());
    let o = out.clone();
    ui.on_close_chat(move |id| {
        send(&o, json!({"op": "close", "id": id}));
        select(0);
    });
    tick(&ui);
    let wait = || {
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        Duration::from_secs(60 - s % 60) + Duration::from_millis(20)
    };
    let timer = Rc::new(slint::Timer::default());
    let (w, t, o) = (ui.as_weak(), timer.clone(), out.clone());
    timer.start(slint::TimerMode::Repeated, wait(), move || {
        if let Some(ui) = w.upgrade() {
            tick(&ui);
        }
        send(&o, json!({"op": "desk", "full": true}));
        t.set_interval(wait());
    });
    // Open windows change without telling us, so look now and then. The task list is read only while it is showing.
    let look = slint::Timer::default();
    let (o, w) = (out.clone(), ui.as_weak());
    look.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
        send(&o, json!({"op": "desk"}));
        // The position moves on its own, so it is asked for while something plays.
        if let Some(ui) = w.upgrade().filter(|ui| !ui.get_covered() && (ui.get_page() == "Music" || !ui.get_playing().source.is_empty())) {
            send(&o, music(&ui));
        }
        if w.upgrade().is_some_and(|ui| ui.get_page() == "Activity" && !ui.get_covered()) {
            send(&o, json!({"op": "tasks"}));
        }
    });
    // "Now" and "Today" on Home move on by themselves.
    let turn = slint::Timer::default();
    let (o, w) = (out.clone(), ui.as_weak());
    turn.start(slint::TimerMode::Repeated, Duration::from_secs(60), move || {
        if let Some(ui) = w.upgrade() {
            send(&o, month(&ui));
        }
    });
    let w = ui.as_weak();
    std::thread::spawn(move || listen(w, out));
    ui.window().set_fullscreen(true);
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marks_nobody_can_see_are_taken_out() {
        assert_eq!(plain("## Plan\n**Bold** move\n- one\n  * two"), "Plan\nBold move\n\u{2022} one\n\u{2022} two");
        assert_eq!(plain("2 * 3 = 6"), "2 * 3 = 6");
        // A piece of a streamed answer keeps its line end, or words would run together.
        assert_eq!(plain("one\n"), "one\n");
    }
    #[test]
    fn the_calendar_form_becomes_a_request() {
        let mut h = happening(&json!({"id": 3, "title": "Lunch", "first": "2026-12-30", "from": "13:00", "to": "14:00", "last": "", "repeat": "weekdays", "remind": "10"}));
        assert_eq!(event_args(&h), json!({"id": 3, "title": "Lunch", "place": "", "start": "2026-12-30 13:00", "end": "14:00", "remind": "10"}));
        (h.id, h.all_day, h.repeat) = (0, true, 4);
        assert_eq!(event_args(&h), json!({"title": "Lunch", "place": "", "start": "2026-12-30", "end": "2026-12-30", "repeat": "yearly", "remind": "10"}));
        (h.all_day, h.last) = (false, "2026-12-31".into());
        assert_eq!(event_args(&h)["end"], "2026-12-31 14:00");
    }
    fn log() -> ModelRc<Entry> {
        list(&json!([]), |_| Entry::default())
    }
    #[test]
    fn steps_in_a_row_are_one_group_and_the_list_stays_short() {
        let m = log();
        add(m.clone(), "step", "read the page");
        add(m.clone(), "step", "click next");
        assert_eq!(m.row_count(), 1);
        assert_eq!(m.row_data(0).unwrap().steps.row_data(0).unwrap().text, "Read the page");
        add(m.clone(), "failed", "Click next did not work");
        let s = m.row_data(0).unwrap().steps;
        assert_eq!((s.row_count(), s.row_data(1).unwrap().state.as_str()), (2, "failed"));
        for i in 0..200 {
            add(m.clone(), "you", &i.to_string());
        }
        assert!(m.row_count() <= KEEP);
        assert_eq!(m.row_data(m.row_count() - 1).unwrap().text, "199");
    }
    #[test]
    fn sizes_and_history_are_shown_plainly() {
        assert_eq!((size(312.4).as_str(), size(1536.0).as_str()), ("312 MB", "1.5 GB"));
        let h = slide(slide(log_f(), 3.0), 7.0);
        assert_eq!((h.row_count(), h.row_data(59), h.row_data(58)), (60, Some(7.0), Some(3.0)));
    }
    fn log_f() -> ModelRc<f32> {
        list(&json!([]), |_| 0.0)
    }
    #[test]
    fn strange_answers_do_not_stop_the_screen() {
        assert_eq!(num(&json!("x")), 0);
        assert_eq!(text(&json!(5)), "");
        assert!(!level(&Value::Null).known);
        assert_eq!(capital("\u{e9}t\u{e9}"), "\u{c9}t\u{e9}");
        assert_eq!(capital(""), "");
        assert_eq!(cover("/no/such/picture.png").size().width, 0);
    }
}
