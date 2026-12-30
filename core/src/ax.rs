//! Works ordinary apps by the names of their buttons and fields, the way a screen reader does.
//! The Optimus screen, the browser and terminals are left out: they have their own rules.
use crate::dbus::{Arg, Bus, Call};
use crate::util::{clip, Res};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACC: &str = "org.a11y.atspi.Accessible";
const MOST: usize = 2500;

#[derive(Clone, Debug)]
pub struct Item {
    bus: String,
    path: String,
    pub role: String,
    pub name: String,
    parent: usize,
    states: u64,
    /// The name came from a label inside.
    lent: bool,
}
impl Item {
    fn is(&self, bit: u32) -> bool {
        self.states >> bit & 1 == 1
    }
    fn acts(&self) -> bool {
        let r = self.role.as_str();
        r.contains("button") || r.contains("menu item") || r.starts_with("page tab") && r != "page tab list" || self.writes()
            || matches!(r, "check box" | "link" | "list item" | "table cell" | "tree item" | "combo box" | "icon" | "slider" | "dial" | "switch" | "toggle")
    }
    fn scale(&self) -> bool {
        matches!(self.role.as_str(), "slider" | "dial")
    }
    fn writes(&self) -> bool {
        matches!(self.role.as_str(), "text" | "entry" | "text box" | "password text" | "spin button" | "document text" | "search box" | "editbar") && self.is(7)
    }
}
/// The last list shown to each chat. Numbers are only valid inside it.
#[derive(Default)]
pub struct Apps(Mutex<HashMap<u64, (String, Vec<Item>)>>);

/// Some app toolkits only describe themselves when this is on before they start.
pub fn switch_on() {
    let _ = Bus::session().map(|mut b| turn_on(&mut b));
}
/// Qt 5 looks for the way to its readers on the old kind of screen and gives up if it is not there yet, so it is written there first.
/// The connection must stay open until the app has started: the old screen closes when nobody uses it.
pub fn tell_old_screen() -> Option<std::os::unix::net::UnixStream> {
    let mut b = Bus::session().ok()?;
    let v = b.call(&Call { to: "org.a11y.Bus", path: "/org/a11y/bus", iface: "org.a11y.Bus", member: "GetAddress", args: vec![] }).ok()?;
    let (display, address) = (std::env::var("DISPLAY").ok()?, v[0].as_str()?);
    // That screen may be closing at this very moment. The next try starts a new one.
    (0..4).find_map(|n| {
        std::thread::sleep(std::time::Duration::from_millis(250 * n));
        write_property(&display, "AT_SPI_BUS", address).ok()
    })
}
/// Sets a text on the root window, in the X11 protocol: say hello, ask for the number of the name, set the text, then ask again to know it arrived.
fn write_property(display: &str, name: &str, text: &str) -> std::io::Result<std::os::unix::net::UnixStream> {
    use std::io::{Error, ErrorKind, Read, Write};
    let bad = || Error::from(ErrorKind::InvalidData);
    let n: u32 = display.strip_prefix(':').and_then(|d| d.split('.').next()).and_then(|d| d.parse().ok()).ok_or_else(bad)?;
    let mut s = std::os::unix::net::UnixStream::connect(format!("/tmp/.X11-unix/X{n}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
    s.write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
    let mut head = [0u8; 8];
    s.read_exact(&mut head)?;
    let mut setup = vec![0u8; u16::from_le_bytes([head[6], head[7]]) as usize * 4];
    s.read_exact(&mut setup)?;
    let at = |i: usize| setup.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(bad);
    // The first screen follows the maker's name and the list of picture formats.
    let screen = 32 + at(16)?.div_ceil(4) * 4 + *setup.get(21).ok_or_else(bad)? as usize * 8;
    let root: [u8; 4] = setup.get(screen..screen + 4).filter(|_| head[0] == 1).and_then(|r| r.try_into().ok()).ok_or_else(bad)?;
    let intern = |s: &mut std::os::unix::net::UnixStream| -> std::io::Result<[u8; 4]> {
        let mut m = vec![16, 0];
        m.extend((2 + name.len().div_ceil(4) as u16).to_le_bytes());
        m.extend((name.len() as u16).to_le_bytes());
        m.extend([0, 0]);
        m.extend(name.bytes());
        m.resize(8 + name.len().div_ceil(4) * 4, 0);
        s.write_all(&m)?;
        let mut r = [0u8; 32];
        s.read_exact(&mut r)?;
        r[8..12].try_into().ok().filter(|_| r[0] == 1).ok_or_else(bad)
    };
    let atom = intern(&mut s)?;
    let mut m = vec![18, 0];
    m.extend((6 + text.len().div_ceil(4) as u16).to_le_bytes());
    m.extend(root);
    m.extend(atom);
    m.extend(31u32.to_le_bytes());
    m.extend([8, 0, 0, 0]);
    m.extend((text.len() as u32).to_le_bytes());
    m.extend(text.bytes());
    m.resize(24 + text.len().div_ceil(4) * 4, 0);
    s.write_all(&m)?;
    intern(&mut s)?;
    Ok(s)
}
fn turn_on(b: &mut Bus) {
    let _ = b.call(&Call { to: "org.a11y.Bus", path: "/org/a11y/bus", iface: "org.freedesktop.DBus.Properties", member: "Set", args: vec![Arg::S("org.a11y.Status"), Arg::S("IsEnabled"), Arg::Flag(true)] });
}
fn bus() -> Res<Bus> {
    let none = |_| "Apps cannot be read right now.".to_string();
    let mut b = Bus::session().map_err(none)?;
    turn_on(&mut b);
    let v = b.call(&Call { to: "org.a11y.Bus", path: "/org/a11y/bus", iface: "org.a11y.Bus", member: "GetAddress", args: vec![] }).map_err(none)?;
    Bus::open(v[0].as_str().unwrap_or("")).map_err(none)
}
type Ref = (String, String);
fn call<'a>(to: &'a str, path: &'a str, iface: &'a str, member: &'a str, args: Vec<Arg<'a>>) -> Call<'a> {
    Call { to, path, iface, member, args }
}
fn refs(v: &Value) -> Vec<Ref> {
    v[0].as_array().into_iter().flatten().filter_map(|r| Some((r[0].as_str()?.into(), r[1].as_str()?.into()))).collect()
}
fn kids(b: &mut Bus, of: &[(&str, &str)]) -> Vec<Vec<Ref>> {
    let q: Vec<Call> = of.iter().map(|(x, p)| call(x, p, ACC, "GetChildren", vec![])).collect();
    b.ask(&q).into_iter().map(|r| r.map(|v| refs(&v)).unwrap_or_default()).collect()
}
fn words(b: &mut Bus, of: &[(&str, &str)], what: &str) -> Vec<String> {
    let q: Vec<Call> = of.iter().map(|(x, p)| Call::get(x, p, ACC, what)).collect();
    b.ask(&q).into_iter().map(|r| r.ok().and_then(|v| v[0].as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))).unwrap_or_default()).collect()
}
/// Looks at many things at once, because each question is a round trip.
fn look(b: &mut Bus, of: &[(usize, Ref)]) -> Vec<Option<Item>> {
    let at: Vec<(&str, &str)> = of.iter().map(|(_, (x, p))| (x.as_str(), p.as_str())).collect();
    let q: Vec<Call> = at.iter().flat_map(|(x, p)| [call(x, p, ACC, "GetRoleName", vec![]), call(x, p, ACC, "GetState", vec![])]).collect();
    let got = b.ask(&q);
    let names = words(b, &at, "Name");
    let mut l: Vec<Option<Item>> = of.iter().zip(got.chunks(2)).zip(names).map(|(((parent, (bus, path)), g), name)| {
        let role = g[0].as_ref().ok()?[0].as_str()?.to_string();
        let st = &g[1].as_ref().ok()?[0];
        Some(Item { bus: bus.clone(), path: path.clone(), role, name, parent: *parent, states: st[0].as_u64()? | st[1].as_u64().unwrap_or(0) << 32, lent: false })
    }).collect();
    // A button with only a picture often still says what it does when pointed at.
    let bare: Vec<usize> = (0..l.len()).filter(|n| l[*n].as_ref().is_some_and(|x| x.name.is_empty() && (x.role.contains("button") || x.role.contains("tab") || x.role == "entry"))).collect();
    let more = words(b, &bare.iter().map(|n| at[*n]).collect::<Vec<_>>(), "Description");
    for (n, w) in bare.into_iter().zip(more) {
        if let Some(x) = &mut l[n] {
            x.name = w;
        }
    }
    l
}
fn off_limits(name: &str) -> bool {
    let n = name.to_lowercase();
    ["optimus", "chrom", "firefox", "epiphany", "falkon", "foot", "term", "konsole", "kitty", "console", "kgx", "tilix", "ptyxis", "guake", "labwc", "swaylock", "keepass", "seahorse", "bitwarden", "1password"].iter().any(|w| n.contains(w))
}
/// Finds the app that is meant: by name, or the one in front.
fn pick(b: &mut Bus, want: &str) -> Res<(String, Item)> {
    let apps = kids(b, &[("org.a11y.atspi.Registry", ROOT)]).pop().unwrap_or_default();
    let at: Vec<(&str, &str)> = apps.iter().map(|(x, p)| (x.as_str(), p.as_str())).collect();
    let names = words(b, &at, "Name");
    let (names, at): (Vec<String>, Vec<_>) = names.into_iter().zip(at).filter(|(n, _)| !n.is_empty() && !off_limits(n)).unzip();
    let windows: Vec<(usize, Ref)> = kids(b, &at).into_iter().enumerate().flat_map(|(n, l)| l.into_iter().map(move |r| (n, r))).collect();
    let mut all: Vec<(String, Item)> = look(b, &windows).into_iter().zip(&windows).filter_map(|(w, (n, _))| Some((names[*n].clone(), Item { parent: 0, ..w? }))).collect();
    let low = want.to_lowercase();
    all.retain(|(n, w)| low.is_empty() || n.to_lowercase().contains(&low) || w.name.to_lowercase().contains(&low));
    // A dialog in front comes before the window behind it.
    all.sort_by_key(|(_, w)| (!w.is(1), !w.is(16), !w.is(25), w.name.is_empty()));
    if all.is_empty() {
        return Err(if want.is_empty() { "No open app can be read by name. Some apps only show a picture of themselves: use screen_view, screen_click, screen_type and screen_key.".into() } else { format!("No open app called {want:?} can be read. Some apps only show a picture of themselves: use window to bring it to the front, then screen_view, screen_click, screen_type and screen_key.") });
    }
    let mut names: Vec<&str> = all.iter().map(|x| x.0.as_str()).collect();
    names.dedup();
    if low.is_empty() && names.len() > 1 && !all[0].1.is(1) {
        return Err(format!("Several apps are open. Name one: {}.", names.join(", ")));
    }
    Ok(all.swap_remove(0))
}
fn values(b: &mut Bus, of: &[&Item]) -> Vec<String> {
    let q: Vec<Call> = of.iter().map(|i| call(&i.bus, &i.path, "org.a11y.atspi.Text", "GetText", vec![Arg::I(0), Arg::I(-1)])).collect();
    b.ask(&q).into_iter().map(|r| r.ok().and_then(|v| v[0].as_str().map(String::from)).unwrap_or_default()).collect()
}

impl Apps {
    /// The app in front, if it can be read. Used after keys and typing, so no picture is needed.
    pub fn front(&self, chat: u64) -> Option<String> {
        let (_, top) = pick(&mut bus().ok()?, "").ok()?;
        if top.is(1) { self.read(chat, "", "").ok() } else { None }
    }
    /// `find` keeps only the lines with that word, for apps with hundreds of menu items.
    pub fn read(&self, chat: u64, want: &str, find: &str) -> Res<String> {
        let mut b = bus()?;
        // An app that has just opened may need a moment to describe itself.
        let (app, top) = pick(&mut b, want).or_else(|_| {
            std::thread::sleep(std::time::Duration::from_millis(900));
            pick(&mut b, want)
        })?;
        let mut all = vec![top];
        let mut from = 0;
        while from < all.len() && all.len() < MOST {
            let level: Vec<(&str, &str)> = all[from..].iter().map(|x| (x.bus.as_str(), x.path.as_str())).collect();
            let next: Vec<(usize, Ref)> = kids(&mut b, &level).into_iter().enumerate().flat_map(|(n, l)| l.into_iter().take(120).map(move |r| (from + n, r))).take(MOST - all.len()).collect();
            from = all.len();
            all.extend(look(&mut b, &next).into_iter().flatten().filter(|x| x.is(25) || x.role.contains("menu")));
        }
        // Newer apps put a button's words in a label inside it. The button takes them over.
        let mut taken = vec![false; all.len()];
        for n in 1..all.len() {
            let mut p = all[n].parent;
            for _ in 0..4 {
                if p == 0 || all[p].acts() {
                    break;
                }
                p = all[p].parent;
            }
            if p > 0 && !all[n].acts() && !all[n].name.is_empty() && all[p].acts() && !all[p].writes() && (all[p].name.is_empty() || all[p].lent) && all[p].name.len() < 100 {
                let more = all[n].name.trim_start_matches('_').to_string();
                let to = &mut all[p];
                (to.name, to.lent) = (if to.name.is_empty() { more } else { format!("{} {more}", to.name) }, true);
                taken[n] = true;
            }
        }
        let mut texts = vec![String::new(); all.len()];
        let ask: Vec<usize> = (0..all.len()).filter(|n| (all[*n].writes() || all[*n].role == "text") && all[*n].role != "password text").collect();
        for (n, v) in ask.iter().zip(values(&mut b, &ask.iter().map(|n| &all[*n]).collect::<Vec<_>>())) {
            texts[*n] = clip(&v, 3000);
        }
        let ask: Vec<usize> = (0..all.len()).filter(|n| all[*n].scale()).collect();
        let at = scales(&mut b, &ask.iter().map(|n| &all[*n]).collect::<Vec<_>>());
        for (n, v) in ask.into_iter().zip(at) {
            texts[n] = v.unwrap_or_default();
        }
        for n in (0..all.len()).filter(|n| all[*n].role == "password text") {
            texts[n] = "(hidden)".into();
        }
        let (mut o, mut menus, mut off) = (String::new(), String::new(), 0);
        let wanted = |l: &str| find.is_empty() || l.to_lowercase().contains(&find.to_lowercase());
        for (n, x) in all.iter().enumerate().skip(1).filter(|(n, _)| !taken[*n]) {
            let mut path = vec![];
            let mut p = x.parent;
            while x.role.contains("menu item") && p > 0 {
                if all[p].role.contains("menu") && !all[p].name.is_empty() {
                    path.insert(0, all[p].name.clone());
                }
                p = all[p].parent;
            }
            path.push(x.name.clone());
            let (name, t) = (path.join(" > "), &texts[n]);
            let bare = name.is_empty() && t.is_empty() && !x.writes();
            let mut l = String::new();
            if x.acts() && name.is_empty() && !x.writes() && (x.role.contains("button") || x.scale()) && x.is(24) {
                l = format!("[{n}] {} without a name{}\n", x.role, if t.is_empty() { String::new() } else { format!(" at {t}") });
            } else if x.acts() && !bare {
                let mark = [(4, "on"), (23, "selected"), (12, "focused")].iter().filter(|m| x.is(m.0)).map(|m| format!(", {}", m.1)).collect::<String>() + if x.is(24) { "" } else { ", unavailable" };
                l = format!("[{n}] {} {:?}{mark}{}\n", x.role, clip(&name, 120), if x.writes() { format!(" contains {:?}", t) } else if x.scale() { format!(" at {t}") } else { String::new() });
            } else if !t.trim().is_empty() {
                // Words that can only be read, such as the result in a calculator.
                l = format!("shows {:?}\n", t.trim());
            } else if !name.is_empty() && !x.role.contains("menu") && !["filler", "panel", "scroll pane", "tool bar"].contains(&x.role.as_str()) {
                l = format!("{}\n", clip(&name, 300));
            }
            if !wanted(&l) {
                continue;
            }
            // What the window shows comes first. Menus follow, without the items that cannot be used now.
            if !x.role.contains("menu item") {
                o += &l;
            } else if x.is(24) || !find.is_empty() {
                menus += &l;
            } else {
                off += 1;
            }
        }
        let title = format!("{app}: {}\n", all[0].name);
        self.0.lock().unwrap().insert(chat, (app, all));
        if o.is_empty() && menus.is_empty() && !find.is_empty() {
            return Ok(format!("{title}Nothing here contains {find:?}."));
        }
        let long = o.len() > 9000 || menus.len() > 5000;
        let more = if long { "This app has more than fits here. Use app_read with find to look for a word.\n" } else { "" };
        let hidden = if off > 0 { format!("{off} menu items cannot be used right now.\n") } else { String::new() };
        Ok(title + &clip(&o, 9000) + "\n" + &clip(&menus, 5000) + "\n" + &hidden + more)
    }
    /// The control behind a number, looked at again so an old number cannot press something new.
    fn get(&self, chat: u64, n: u64) -> Res<(Bus, String, Item)> {
        let (app, old) = {
            let m = self.0.lock().unwrap();
            let (app, l) = m.get(&chat).ok_or("Use app_read first.")?;
            (app.clone(), l.get(n as usize).filter(|i| i.acts()).cloned().ok_or("There is no such number. Use app_read again.")?)
        };
        let mut b = bus()?;
        let now = look(&mut b, &[(old.parent, (old.bus.clone(), old.path.clone()))]).pop().flatten().filter(|x| x.role == old.role && (x.name == old.name || old.lent && x.name.is_empty())).map(|x| Item { name: old.name.clone(), ..x }).ok_or("The app changed. Use app_read again.")?;
        Ok((b, app, now))
    }
    pub fn check(&self, chat: u64, n: u64, types: bool) -> Res<(Value, Option<String>)> {
        let (_, app, i) = self.get(chat, n)?;
        if !i.is(24) {
            return Err("This control is unavailable right now.".into());
        }
        if types && !i.writes() && !i.scale() {
            return Err("Text cannot be typed there.".into());
        }
        if i.role == "password text" {
            return Err("Passwords are typed by the owner.".into());
        }
        let why = (!types).then(|| guard(&i.name)).flatten();
        Ok((json!({"label": if i.name.is_empty() { i.role.clone() } else { i.name.clone() }, "site": app}), why))
    }
    /// Tries what the app offers for this control, then choosing it in its list, then at least the focus for a key.
    pub fn press(&self, chat: u64, n: u64) -> Res<String> {
        let (mut b, app, i) = self.get(chat, n)?;
        let offers = b.call(&call(&i.bus, &i.path, "org.a11y.atspi.Action", "GetActions", vec![])).map(|v| v[0].as_array().into_iter().flatten().map(|a| a[0].as_str().unwrap_or("").to_string()).collect::<Vec<_>>()).unwrap_or_default();
        b.patience(1500);
        let done = best(&offers).is_some_and(|a| match b.call(&call(&i.bus, &i.path, "org.a11y.atspi.Action", "DoAction", vec![Arg::I(a)])) {
            Ok(v) => v[0] == true,
            // It opened a question and answers once that is closed.
            Err(e) => e == crate::dbus::LATE,
        });
        if !done && !choose(&mut b, &i) {
            return Err(if focus(&mut b, &i) { "It cannot be pressed directly, but it has the focus now. Use screen_key with space or Return." } else { "This control cannot be pressed by name. The last way is screen_view and screen_click." }.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
        // Pressing may have closed the window, which is a result and not a failure.
        self.read(chat, &app, "").or_else(|_| self.read(chat, "", "")).or(Ok("Pressed. The window has closed.".into()))
    }
    pub fn write(&self, chat: u64, n: u64, text: &str) -> Res<String> {
        let (mut b, _, i) = self.get(chat, n)?;
        if i.scale() {
            let to: f64 = text.trim().parse().map_err(|_| "This control takes a number.")?;
            b.call(&call(&i.bus, &i.path, "org.freedesktop.DBus.Properties", "Set", vec![Arg::S(VALUE), Arg::S("CurrentValue"), Arg::Num(to)]))?;
            std::thread::sleep(std::time::Duration::from_millis(120));
            let is = scales(&mut b, &[&i]).pop().flatten().ok_or("The app did not take the number.")?;
            return Ok(format!("It is at {is} now."));
        }
        let ok = b.call(&call(&i.bus, &i.path, "org.a11y.atspi.EditableText", "SetTextContents", vec![Arg::S(text)])).is_ok_and(|v| v[0] == true);
        std::thread::sleep(std::time::Duration::from_millis(120));
        self.holds(chat, n, text).filter(|_| ok).ok_or("The app did not take the text.".into())
    }
    /// Says so if a field contains this text.
    pub fn holds(&self, chat: u64, n: u64, text: &str) -> Option<String> {
        let (mut b, _, i) = self.get(chat, n).ok()?;
        let is = values(&mut b, &[&i]).pop().unwrap_or_default();
        (is.trim_end() == text.trim_end()).then(|| format!("The field now contains {} characters.", is.chars().count()))
    }
    /// Puts the cursor into a field, for apps that only take text from the keyboard. Fails unless the keys would really arrive there.
    pub fn enter(&self, chat: u64, n: u64, text: &str) -> Res<()> {
        let (mut b, app, i) = self.get(chat, n)?;
        if text.contains(['\n', '\t']) && !i.is(17) {
            return Err("This field takes one line only.".into());
        }
        focus(&mut b, &i);
        std::thread::sleep(std::time::Duration::from_millis(150));
        let (_, _, i) = self.get(chat, n)?;
        let (_, top) = pick(&mut b, &app)?;
        if i.is(12) && top.is(1) && top.bus == i.bus { Ok(()) } else { Err("The app did not take the text, and its field could not be reached with the keyboard.".into()) }
    }
}
const VALUE: &str = "org.a11y.atspi.Value";
/// Which of the offered actions is the one a click would do.
fn best(offers: &[String]) -> Option<i32> {
    let name = |s: &String| s.to_lowercase().replace([' ', '_', '-'], "");
    let find = |w: &str| offers.iter().position(|o| name(o) == w);
    ["press", "click", "activate", "toggle", "check", "select", "open", "showmenu", "jump"].into_iter().find_map(find)
        .or_else(|| offers.iter().position(|o| !["setfocus", "grabfocus", "focus", "increase", "decrease", "scrollup", "scrolldown", "scrollleft", "scrollright", "menu"].contains(&name(o).as_str())))
        .map(|n| n as i32)
}
fn choose(b: &mut Bus, i: &Item) -> bool {
    let Ok(up) = b.call(&Call::get(&i.bus, &i.path, ACC, "Parent")) else { return false };
    let (Some(bus), Some(path)) = (up[0][0].as_str(), up[0][1].as_str()) else { return false };
    let Some(at) = b.call(&call(&i.bus, &i.path, ACC, "GetIndexInParent", vec![])).ok().and_then(|v| v[0].as_i64()).filter(|n| *n >= 0) else { return false };
    b.call(&call(bus, path, "org.a11y.atspi.Selection", "SelectChild", vec![Arg::I(at as i32)])).is_ok_and(|v| v[0] == true)
}
fn focus(b: &mut Bus, i: &Item) -> bool {
    b.call(&call(&i.bus, &i.path, "org.a11y.atspi.Component", "GrabFocus", vec![])).is_ok_and(|v| v[0] == true)
}
/// Where sliders stand and how far they go.
fn scales(b: &mut Bus, of: &[&Item]) -> Vec<Option<String>> {
    let q: Vec<Call> = of.iter().flat_map(|i| ["CurrentValue", "MinimumValue", "MaximumValue"].map(|w| Call::get(&i.bus, &i.path, VALUE, w))).collect();
    b.ask(&q).chunks(3).map(|c| {
        let n = |k: usize| c[k].as_ref().ok()?[0].as_f64().map(|x| (x * 100.0).round() / 100.0);
        Some(format!("{} between {} and {}", n(0)?, n(1)?, n(2)?))
    }).collect()
}
/// Words on an app's button that can lose work, run programs or reach other people.
pub fn guard(label: &str) -> Option<String> {
    let low = format!(" {} ", label.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " "));
    let more = ["save", "export", "replace", "overwrite", "discard", "without saving", "don t save", "run", "execute", "install", "uninstall", "empty", "format", "terminal", "trash", "print", "upload", "sign in", "log in", "clear", "reset", "revert", "quit"];
    crate::browser::risky(label).or(more.into_iter().find(|w| low.contains(&format!(" {w} "))))
        .map(|w| format!("The word \"{w}\" suggests this may delete, send, run or overwrite something."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_press_does_what_a_click_would() {
        let l = |s: &[&str]| best(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(l(&["SetFocus", "Press"]), Some(1));
        assert_eq!(l(&["expand or contract", "edit", "activate"]), Some(2));
        assert_eq!(l(&["Increase", "Decrease"]), None);
        assert_eq!(l(&["SetFocus", "Expand"]), Some(1));
        assert_eq!(l(&[""]), Some(0));
        assert_eq!(l(&[]), None);
    }
    #[test]
    fn risky_buttons_ask_and_plain_ones_do_not() {
        for l in ["Delete", "Don't Save", "Open in Terminal", "Send", "Empty Trash", "_Replace", "Save As..."] {
            assert!(guard(l).is_some(), "{l}");
        }
        for l in ["7", "Bold", "New Window", "Open", "Find next"] {
            assert!(guard(l).is_none(), "{l}");
        }
        assert!(off_limits("optimus-shell") && off_limits("Chromium") && off_limits("foot") && !off_limits("galculator"));
    }
}
