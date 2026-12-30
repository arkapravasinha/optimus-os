//! The parts of an operating system people expect to find: networks, screen, lock, clipboard and software.
use crate::util::{clip, data_dir, home, run, write_atomic, Res};
use serde_json::{json, Value};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::Duration;

/// Splits one line of nmcli's terse output, where a colon inside a value is written "\:".
fn fields(l: &str) -> Vec<String> {
    let (mut v, mut cur, mut esc) = (vec![], String::new(), false);
    for c in l.chars() {
        match c {
            _ if esc => {
                cur.push(c);
                esc = false;
            }
            '\\' => esc = true,
            ':' => v.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    v.push(cur);
    v
}
/// Networks and Bluetooth devices nearby, for the owner's settings page.
pub fn networks(scan: bool) -> Value {
    let radio = run(&["nmcli", "radio", "wifi"], 5).unwrap_or_default();
    let known: Vec<String> = run(&["nmcli", "-t", "-f", "TYPE,NAME", "con", "show"], 5).unwrap_or_default().lines().map(fields).filter(|f| f[0].contains("wireless")).filter_map(|f| f.get(1).cloned()).collect();
    let mut wifi: Vec<Value> = vec![];
    for f in run(&["nmcli", "-t", "-f", "IN-USE,SIGNAL,SECURITY,SSID", "dev", "wifi", "list", "--rescan", if scan { "yes" } else { "no" }], 25).unwrap_or_default().lines().map(fields) {
        // The same network often answers from several places; the strongest comes first.
        if f.len() == 4 && !f[3].is_empty() && !wifi.iter().any(|w| w["ssid"] == f[3].as_str()) && wifi.len() < 30 {
            wifi.push(json!({"ssid": f[3], "signal": f[1].parse::<u64>().unwrap_or(0), "secure": !f[2].is_empty(), "active": f[0] == "*", "known": known.contains(&f[3])}));
        }
    }
    wifi.sort_by_key(|w| w["active"] != true);
    let show = run(&["bluetoothctl", "show"], 5).unwrap_or_default();
    if scan && show.contains("Powered: yes") {
        let _ = run(&["bluetoothctl", "--timeout", "6", "scan", "on"], 12);
    }
    let ids = |what: &[&str]| run(&[&["bluetoothctl", "devices"], what].concat(), 5).unwrap_or_default().lines().filter_map(|l| l.split_whitespace().nth(1).map(String::from)).collect::<Vec<_>>();
    let (paired, on) = (ids(&["Paired"]), ids(&["Connected"]));
    let blue: Vec<Value> = run(&["bluetoothctl", "devices"], 5).unwrap_or_default().lines().filter_map(|l| {
        let mut p = l.splitn(3, ' ').skip(1);
        let (a, n) = (p.next()?.to_string(), p.next()?.to_string());
        // Devices without a name show their address again, which helps nobody.
        (n.replace('-', ":") != a).then(|| json!({"paired": paired.contains(&a), "connected": on.contains(&a), "address": a, "name": clip(&n, 40)}))
    }).take(30).collect();
    json!({"event": "networks", "wifi_on": radio.trim() == "enabled", "wifi": wifi, "bluetooth": !show.is_empty(), "bluetooth_on": show.contains("Powered: yes"), "devices": blue})
}

// Screen

static SLEEPER: Mutex<Option<Child>> = Mutex::new(None);
fn screen() -> Res<(String, u64, u64, f64)> {
    let t = run(&["wlr-randr"], 5).map_err(|_| "There is no screen.")?;
    let name = t.lines().next().and_then(|l| l.split_whitespace().next()).ok_or("There is no screen.")?.to_string();
    let size = t.lines().find(|l| l.contains("current")).and_then(|l| l.split_whitespace().next()).unwrap_or("1280x720");
    let (w, h) = size.split_once('x').unwrap_or(("1280", "720"));
    let scale = t.lines().find_map(|l| l.trim().strip_prefix("Scale: ")).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    Ok((name, w.parse().unwrap_or(1280), h.parse().unwrap_or(720), scale))
}
/// The size apps and the pointer see, after scaling.
pub fn bounds() -> (u64, u64) {
    screen().map(|(_, w, h, s)| ((w as f64 / s) as u64, (h as f64 / s) as u64)).unwrap_or((1280, 720))
}
fn display() -> Value {
    std::fs::read(data_dir().join("display.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}))
}
pub fn display_status() -> Value {
    let d = display();
    let (w, h, s) = screen().map(|x| (x.1, x.2, x.3)).unwrap_or((0, 0, 1.0));
    json!({"width": w, "height": h, "scale": (s * 100.0).round() as u64, "off_after": d["off_after"].as_u64().unwrap_or(0), "quiet": d["quiet"] == true})
}
/// Applies the owner's screen settings. Large screens are enlarged unless they chose otherwise.
pub fn display_apply() {
    let d = display();
    let Ok((name, _, h, now)) = screen() else { return };
    let want = d["scale"].as_u64().map(|s| s as f64 / 100.0).unwrap_or(match h { 0..=899 => 1.0, 900..=1199 => 1.5, 1200..=1599 => 2.0, _ => 3.0 });
    if (want - now).abs() > 0.01 {
        let _ = run(&["wlr-randr", "--output", &name, "--scale", &want.to_string()], 5);
    }
    if let Some(mut c) = SLEEPER.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let off = d["off_after"].as_u64().unwrap_or(0);
    let mut a: Vec<String> = vec![];
    // A screen that only exists for remote viewing must stay on.
    if off > 0 && !name.starts_with("HEADLESS") {
        a.extend(["timeout", &(off * 60).to_string(), "wlopm --off '*'", "resume", "wlopm --on '*'"].map(String::from));
    }
    if lock_after(&d) > 0 && has_password() {
        // The command line sits beside this program.
        let me = std::env::current_exe().map(|p| p.with_file_name("optimus")).unwrap_or("optimus".into());
        a.extend(["timeout".into(), (lock_after(&d) * 60).to_string(), format!("'{}' lock", me.display())]);
    }
    if !a.is_empty() {
        *SLEEPER.lock().unwrap() = Command::new("swayidle").arg("-w").args(a).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
    }
    let _ = run(&["makoctl", "mode", if d["quiet"] == true { "-a" } else { "-r" }, "do-not-disturb"], 3);
}
pub fn display_set(scale: Option<u64>, off: Option<u64>, quiet: Option<bool>) -> Res<(String, Value)> {
    let mut d = display();
    let old = display_status();
    if let Some(s) = scale {
        d["scale"] = json!(s);
    }
    if let Some(m) = off {
        if m > 240 {
            return Err("The screen can turn off after 1 to 240 minutes, or 0 for never.".into());
        }
        d["off_after"] = json!(m);
    }
    if let Some(q) = quiet {
        d["quiet"] = json!(q);
    }
    write_atomic(&data_dir().join("display.json"), d.to_string().as_bytes(), 0o600)?;
    display_apply();
    let s = display_status();
    if scale.is_some_and(|x| s["scale"] != x) {
        return Err("The screen did not accept that size.".into());
    }
    Ok((format!("Size {}%, turns off after {}, notifications {}.", s["scale"], match s["off_after"].as_u64() { Some(0) | None => "never".into(), Some(m) => format!("{m} minutes") }, if s["quiet"] == true { "quiet" } else { "on" }), old))
}

// Password and lock

static LOCKED: AtomicBool = AtomicBool::new(false);
/// Present while the screen is locked, and from the moment the desktop starts until it was decided whether to lock.
/// The desktop writes "start" into it (system/labwc/autostart).
fn mark() -> std::path::PathBuf {
    crate::util::runtime_dir().join("optimus-locked")
}
pub fn locked() -> bool {
    LOCKED.load(SeqCst)
}
pub fn has_password() -> bool {
    // A password never goes away again here, so only "not yet" is worth asking twice.
    static SEEN: AtomicBool = AtomicBool::new(false);
    if !SEEN.load(SeqCst) && run(&["passwd", "-S"], 5).is_ok_and(|t| t.split_whitespace().nth(1) == Some("P")) {
        SEEN.store(true, SeqCst);
    }
    SEEN.load(SeqCst)
}
/// Sets the first password, or changes it for someone who knows the current one.
pub fn set_password(old: &str, new: &str) -> Res<()> {
    if new.chars().count() < 8 {
        return Err("Use at least 8 characters.".into());
    }
    if new.len() > 200 || new.chars().chain(old.chars()).any(char::is_control) {
        return Err("This password cannot be used. Leave out special keys such as Tab.".into());
    }
    crate::util::run_with(&["sudo", "-n", "/usr/local/libexec/optimus-priv", "password"], Some(&format!("{old}\n{new}\n")), 20)?;
    // The idle lock could not run before there was a password.
    display_apply();
    Ok(())
}
fn lock_after(d: &Value) -> u64 {
    d["lock_after"].as_u64().unwrap_or(15)
}
pub fn lock_status() -> Value {
    let d = display();
    json!({"secured": has_password(), "start": d["lock_start"] != false, "after": lock_after(&d)})
}
pub fn lock_set(start: Option<bool>, after: Option<u64>) -> Res<()> {
    let mut d = display();
    if let Some(s) = start {
        d["lock_start"] = json!(s);
    }
    if let Some(m) = after {
        if m > 240 {
            return Err("The screen can lock after 1 to 240 minutes, or 0 for never.".into());
        }
        d["lock_after"] = json!(m);
    }
    write_atomic(&data_dir().join("display.json"), d.to_string().as_bytes(), 0o600)?;
    display_apply();
    Ok(())
}
/// Starts the lock screen and returns once it covers everything.
fn cover() -> Res<Child> {
    let mut c = Command::new("swaylock");
    c.args(["--ready-fd", "1", "--ignore-empty-password", "--show-failed-attempts", "--indicator-idle-visible", "--color", "0f2438", "--font", "Manrope", "--indicator-radius", "70", "--ring-color", "ffffff40", "--key-hl-color", "ffffff",
        "--inside-color", "0f243880", "--line-color", "00000000", "--separator-color", "00000000", "--text-color", "ffffff",
        "--bs-hl-color", "8fa9b3", "--ring-ver-color", "ffffff", "--inside-ver-color", "0f243880", "--line-ver-color", "00000000", "--text-ver-color", "ffffff", "--ring-clear-color", "ffffff40", "--inside-clear-color", "0f243880", "--line-clear-color", "00000000",
        "--text-clear-color", "ffffff", "--ring-wrong-color", "f0988b", "--inside-wrong-color", "5c1f1fcc", "--line-wrong-color", "00000000", "--text-wrong-color", "ffffff"]);
    let picture = "/usr/local/share/optimus/lock.jpg";
    if std::path::Path::new(picture).exists() {
        c.args(["--image", picture, "--scaling", "fill"]);
    }
    let mut c = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("The screen could not be locked: {e}"))?;
    let mut out = c.stdout.take().unwrap();
    let mut p = libc::pollfd { fd: out.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    if unsafe { libc::poll(&mut p, 1, 5000) } == 1 && out.read(&mut [0]).is_ok_and(|n| n == 1) {
        return Ok(c);
    }
    let _ = c.kill();
    let _ = c.wait();
    Err("The screen could not be locked.".into())
}
pub fn lock() -> Res<()> {
    // Without a password nobody could get back in.
    if !has_password() {
        return Err("This account has no password yet, so a locked screen could not be opened again. Choose one first in Settings, Security.".into());
    }
    if LOCKED.swap(true, SeqCst) {
        return Ok(());
    }
    let open = || {
        let _ = std::fs::remove_file(mark());
        LOCKED.store(false, SeqCst);
    };
    let mut c = write_atomic(&mark(), b"locked", 0o600).and_then(|_| cover()).inspect_err(|_| open())?;
    std::thread::spawn(move || {
        // It ends well only after the right password. Otherwise the screen stays closed and needs a new one.
        while !c.wait().is_ok_and(|s| s.success()) {
            c = loop {
                std::thread::sleep(Duration::from_millis(500));
                if let Ok(n) = cover() {
                    break n;
                }
            };
        }
        open();
    });
    Ok(())
}
/// Runs before anybody can connect, so nothing private shows before the lock does.
pub fn lock_at_start() {
    let Ok(m) = std::fs::read_to_string(mark()) else { return };
    // "locked" means this service ended while the screen was locked. That is no reason to open it.
    if has_password() && (m.trim() == "locked" || display()["lock_start"] != false) {
        for _ in 0..10 {
            match lock() {
                Ok(()) => return,
                Err(e) => eprintln!("optimusd: {e}"),
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    let _ = std::fs::remove_file(mark());
}
pub fn screenshot() -> Res<String> {
    let name = format!("Pictures/Screenshot {}.png", run(&["date", "+%Y-%m-%d %H.%M.%S"], 5)?);
    let p = home().join(&name);
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    run(&["grim", p.to_str().unwrap()], 10)?;
    Ok(name)
}
pub fn clipboard_write(t: &str) -> Res<()> {
    use std::io::Write;
    // The program stays behind to hand the text over, so only its start is waited for.
    let mut c = Command::new("wl-copy").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_| "The clipboard is not available.")?;
    c.stdin.take().unwrap().write_all(t.as_bytes()).map_err(|e| e.to_string())?;
    c.wait().ok().filter(|s| s.success()).map(|_| ()).ok_or("The clipboard is not available.".into())
}

// Software

/// (package, name, group, what it is)
const STORE: &[(&str, &str, &str, &str)] = &[
    ("libreoffice-writer", "LibreOffice Writer", "Work", "Letters and documents"),
    ("libreoffice-calc", "LibreOffice Calc", "Work", "Spreadsheets"),
    ("libreoffice-impress", "LibreOffice Impress", "Work", "Presentations"),
    ("thunderbird", "Thunderbird", "Work", "Mail and calendar"),
    ("gnome-calendar", "Calendar", "Work", "Appointments"),
    ("xournalpp", "Xournal++", "Work", "Handwritten notes and PDF markup"),
    ("simple-scan", "Document Scanner", "Work", "Scan paper"),
    ("keepassxc", "KeePassXC", "Work", "Password safe"),
    ("gimp", "GIMP", "Create", "Photo editing"),
    ("inkscape", "Inkscape", "Create", "Vector drawing"),
    ("krita", "Krita", "Create", "Digital painting"),
    ("drawing", "Drawing", "Create", "Simple sketches"),
    ("audacity", "Audacity", "Create", "Record and edit sound"),
    ("kdenlive", "Kdenlive", "Create", "Video editing"),
    ("musescore3", "MuseScore", "Create", "Sheet music"),
    ("vlc", "VLC", "Listen and watch", "Plays nearly any video"),
    ("rhythmbox", "Rhythmbox", "Listen and watch", "Music library"),
    ("strawberry", "Strawberry", "Listen and watch", "Music player for collectors"),
    ("shotwell", "Shotwell", "Listen and watch", "Photo library"),
    ("foliate", "Foliate", "Listen and watch", "E-book reader"),
    ("kodi", "Kodi", "Listen and watch", "Media centre for the TV"),
    ("thonny", "Thonny", "Learn and build", "Learn Python"),
    ("geany", "Geany", "Learn and build", "Light code editor"),
    ("arduino", "Arduino", "Learn and build", "Program small boards"),
    ("openscad", "OpenSCAD", "Learn and build", "3D models from code"),
    ("sqlitebrowser", "DB Browser", "Learn and build", "Look inside databases"),
    ("kstars", "KStars", "Learn and build", "The night sky"),
    ("marble-qt", "Marble", "Learn and build", "Globe and maps"),
    ("kgeography", "KGeography", "Learn and build", "Learn countries and capitals"),
    ("stellarium", "Stellarium", "Learn and build", "The night sky as a picture"),
    ("gcompris-qt", "GCompris", "Learn and build", "Learning games for children"),
    ("supertuxkart", "SuperTuxKart", "Play", "Kart racing"),
    ("supertux", "SuperTux", "Play", "Jump and run"),
    ("luanti", "Luanti", "Play", "Build worlds from blocks"),
    ("gnome-chess", "Chess", "Play", "Play against the computer"),
    ("gnome-sudoku", "Sudoku", "Play", "Number puzzles"),
    ("aisleriot", "Solitaire", "Play", "Card games"),
    ("remmina", "Remmina", "Tools", "Reach other computers"),
    ("filezilla", "FileZilla", "Tools", "Move files to servers"),
    ("transmission-gtk", "Transmission", "Tools", "Torrents"),
    ("gnome-disk-utility", "Disks", "Tools", "Check and format drives"),
    ("htop", "htop", "Tools", "Processes in the terminal"),
    ("hexchat", "HexChat", "Tools", "Chat on IRC"),
];
/// These draw everything themselves and offer no names, so Optimus can only work them by looking.
const PAINTED: &[&str] = &["kodi", "thonny", "stellarium", "gcompris-qt", "supertuxkart", "supertux", "luanti"];
fn about(s: &(&str, &str, &str, &str)) -> String {
    if PAINTED.contains(&s.0) { format!("{}. Works by picture", s.3) } else { s.3.into() }
}
fn installed(names: &[&str]) -> Vec<String> {
    let mut c = vec!["dpkg-query", "-W", "-f=${Package} ${db:Status-Status}\n"];
    c.extend(names);
    // It reports failure when any name is unknown, but still lists the others.
    let o = Command::new(c[0]).args(&c[1..]).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    o.lines().filter_map(|l| l.strip_suffix(" installed")).map(String::from).collect()
}
pub fn store(query: &str) -> Value {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let have = installed(&STORE.iter().map(|s| s.0).collect::<Vec<_>>());
        return json!({"event": "store", "query": "", "items": STORE.iter().map(|s| json!({"package": s.0, "name": s.1, "group": s.2, "about": about(s), "installed": have.iter().any(|h| h == s.0)})).collect::<Vec<_>>()});
    }
    let mut hit: Vec<(u8, String, String)> = run(&["apt-cache", "search", "--", &q], 20).unwrap_or_default().lines().filter_map(|l| l.split_once(" - ")).filter(|(p, _)| {
        // Building blocks of other software are not something to open.
        !(p.starts_with("lib") && !p.starts_with("libre")) && !["-dev", "-doc", "-dbg", "-data", "-common", "-l10n"].iter().any(|e| p.ends_with(e)) && !["python3-", "golang-", "node-", "ruby-", "fonts-", "r-cran", "haskell", "php-", "gir1.2"].iter().any(|b| p.starts_with(b))
    }).map(|(p, d)| (if p == q { 0 } else if p.starts_with(&q) { 1 } else if p.contains(&q) { 2 } else { 3 }, p.to_string(), d.to_string())).collect();
    // Picks from the list above lead, also when they only match by what they are for.
    hit.retain(|h| !STORE.iter().any(|s| s.0 == h.1));
    hit.extend(STORE.iter().filter(|s| s.0.contains(&q) || [s.1, s.2, s.3].iter().any(|t| t.to_lowercase().contains(&q))).map(|s| (0, s.0.to_string(), String::new())));
    hit.sort();
    hit.truncate(40);
    let have = installed(&hit.iter().map(|h| h.1.as_str()).collect::<Vec<_>>());
    json!({"event": "store", "query": q, "items": hit.iter().map(|(_, p, d)| {
        let known = STORE.iter().find(|s| s.0 == p);
        json!({"package": p, "name": known.map_or(p.as_str(), |s| s.1), "group": "", "about": known.map_or(clip(d, 90), about), "installed": have.contains(p)})
    }).collect::<Vec<_>>()})
}
/// A picture file for an app, from the places apps put them.
pub fn icon(name: &str) -> Option<String> {
    if name.starts_with('/') {
        return std::path::Path::new(name).is_file().then(|| name.into());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let dirs = [home().join(".local/share/icons"), "/usr/share/icons".into()];
    for d in &dirs {
        for size in ["scalable", "128x128", "96x96", "64x64", "256x256", "48x48", "32x32"] {
            for ext in ["svg", "png"] {
                let p = d.join("hicolor").join(size).join("apps").join(format!("{name}.{ext}"));
                if p.is_file() {
                    return p.to_str().map(String::from);
                }
            }
        }
    }
    ["png", "svg"].iter().map(|e| format!("/usr/share/pixmaps/{name}.{e}")).find(|p| std::path::Path::new(p).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn network_names_may_contain_colons() {
        assert_eq!(fields(r"*:80:WPA2:Caf\: 5\\1"), ["*", "80", "WPA2", r"Caf: 5\1"]);
        assert_eq!(fields(":40::Open"), ["", "40", "", "Open"]);
    }
    #[test]
    fn the_store_lists_each_app_once() {
        let mut s: Vec<_> = STORE.iter().map(|s| s.0).collect();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), STORE.len());
        assert!(PAINTED.iter().all(|p| s.contains(p)));
        assert!(icon("../../etc/passwd").is_none() && icon("").is_none());
    }
}
