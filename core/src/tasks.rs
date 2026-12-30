//! What is running, grouped the way a person thinks of it: one line for the browser, not nine processes.
use crate::util::{run, Res};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// Ending these would take the screen, the sound or Optimus itself away.
const KEEP: &[&str] = &["optimusd", "optimus-shell", "optimus-vnc", "labwc", "swaylock", "swayidle", "wayvnc", "systemd", "(sd-pam)", "dbus-daemon", "dbus-broker", "pipewire", "pipewire-pulse", "wireplumber", "sshd", "sshd-session", "login", "Xwayland"];

#[derive(Default)]
struct Last {
    ticks: HashMap<u32, u64>,
    total: u64,
    idle: u64,
    net: (u64, u64, f64),
}
static LAST: Mutex<Option<Last>> = Mutex::new(None);

struct Proc {
    pid: u32,
    name: String,
    ticks: u64,
    kb: u64,
    mine: bool,
}
fn text(p: impl AsRef<std::path::Path>) -> String {
    std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}
fn field(t: &str, k: &str) -> Option<u64> {
    t.lines().find_map(|l| l.strip_prefix(k)).and_then(|l| l.split_whitespace().next()?.parse().ok())
}
fn procs() -> Vec<Proc> {
    let me = unsafe { libc::getuid() } as u64;
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|d| {
        let pid: u32 = d.file_name().to_str()?.parse().ok()?;
        let st = text(d.path().join("status"));
        let rss = field(&st, "VmRSS:")?; // Kernel threads have none.
        let stat = text(d.path().join("stat"));
        let (head, rest) = stat.rsplit_once(") ")?;
        let f: Vec<&str> = rest.split(' ').collect();
        let mine = field(&st, "Uid:") == Some(me);
        // Shared memory is divided among its users, so the numbers add up.
        let kb = if mine { field(&text(d.path().join("smaps_rollup")), "Pss:") } else { None }.or(field(&st, "RssAnon:")).unwrap_or(rss);
        Some(Proc { pid, name: head.split_once('(')?.1.to_string(), ticks: f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?, kb, mine })
    }).collect()
}
fn group(name: &str) -> &str {
    match name {
        n if n.starts_with("chrom") => "Browser",
        "optimusd" => "Optimus service",
        "optimus-shell" => "Optimus screen",
        "labwc" => "Desktop",
        "wayvnc" | "optimus-vnc" => "Remote screen",
        "pipewire" | "pipewire-pulse" | "wireplumber" => "Sound",
        "foot" => "Terminal",
        "mousepad" => "Text editor",
        "pcmanfm" => "Files",
        "bwrap" => "Sandboxed command",
        "NetworkManager" | "wpa_supplicant" => "Network",
        n => n,
    }
}

pub fn snapshot() -> Value {
    let all = procs();
    let cpu: Vec<u64> = text("/proc/stat").lines().next().unwrap_or("").split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    let (total, idle) = (cpu.iter().take(8).sum::<u64>(), cpu.get(3).unwrap_or(&0) + cpu.get(4).unwrap_or(&0));
    let mem = text("/proc/meminfo");
    let (mt, ma) = (field(&mem, "MemTotal:").unwrap_or(1), field(&mem, "MemAvailable:").unwrap_or(0));
    let up: f64 = text("/proc/uptime").split(' ').next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let (mut rx, mut tx) = (0u64, 0u64);
    for l in text("/proc/net/dev").lines().skip(2) {
        if let Some((n, r)) = l.split_once(':').filter(|(n, _)| n.trim() != "lo") {
            let _ = n;
            let v: Vec<u64> = r.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            rx += v.first().unwrap_or(&0);
            tx += v.get(8).unwrap_or(&0);
        }
    }
    let mut last = LAST.lock().unwrap();
    let old = last.take().unwrap_or(Last { ticks: all.iter().map(|p| (p.pid, p.ticks)).collect(), total, idle, net: (rx, tx, up) });
    let span = total.saturating_sub(old.total).max(1) as f64;
    let secs = (up - old.net.2).max(0.1);
    let mut rows: BTreeMap<String, (f64, u64, u64, bool)> = BTreeMap::new();
    for p in &all {
        let used = p.ticks.saturating_sub(*old.ticks.get(&p.pid).unwrap_or(&0));
        let e = rows.entry(group(&p.name).to_string()).or_insert((0.0, 0, 0, false));
        *e = (e.0 + used as f64 / span * 100.0, e.1 + p.kb, e.2 + 1, e.3 || (p.mine && !KEEP.contains(&p.name.as_str())));
    }
    let busy = if total > old.total { 100.0 - idle.saturating_sub(old.idle) as f64 / span * 100.0 } else { 0.0 };
    let net = (rx.saturating_sub(old.net.0) as f64 / secs / 1024.0, tx.saturating_sub(old.net.1) as f64 / secs / 1024.0);
    *last = Some(Last { ticks: all.iter().map(|p| (p.pid, p.ticks)).collect(), total, idle, net: (rx, tx, up) });
    let one = |x: f64| (x * 10.0).round() / 10.0;
    let temp = text("/sys/class/thermal/thermal_zone0/temp").trim().parse::<f64>().ok().map(|t| (t / 1000.0).round());
    let disk = run(&["df", "-m", "--output=used,size", "/"], 5).ok().and_then(|d| Some(d.lines().last()?.split_whitespace().filter_map(|x| x.parse::<u64>().ok()).collect::<Vec<_>>())).filter(|v| v.len() == 2).unwrap_or(vec![0, 0]);
    json!({"event": "tasks", "cpu": one(busy), "mem_used": (mt - ma) / 1024, "mem_total": mt / 1024, "temp": temp, "disk_used": disk[0], "disk_total": disk[1], "down": one(net.0), "up": one(net.1), "uptime": up as u64,
        "rows": rows.into_iter().map(|(n, (c, kb, count, end))| json!({"name": n, "cpu": one(c), "mem": (kb as f64 / 1024.0 * 10.0).round() / 10.0, "count": count, "can_end": end})).collect::<Vec<_>>()})
}
pub fn list_text() -> String {
    let v = snapshot();
    let mut r = v["rows"].as_array().cloned().unwrap_or_default();
    r.sort_by(|a, b| b["mem"].as_f64().partial_cmp(&a["mem"].as_f64()).unwrap());
    let head = format!("Processor {}%, memory {} of {} MB", v["cpu"], v["mem_used"], v["mem_total"]);
    head + &r.iter().take(25).map(|x| format!("\n{}: {}% processor, {} MB{}", x["name"].as_str().unwrap_or(""), x["cpu"], x["mem"], if x["can_end"] == true { "" } else { " (part of the system)" })).collect::<String>()
}
/// Asks a program to close. Only the owner's own programs, and never the parts Optimus needs.
pub fn end(name: &str) -> Res<String> {
    let mine: Vec<Proc> = procs().into_iter().filter(|p| group(&p.name) == name).collect();
    if mine.is_empty() {
        return Err(format!("{name} is not running."));
    }
    let ok: Vec<u32> = mine.iter().filter(|p| p.mine && !KEEP.contains(&p.name.as_str())).map(|p| p.pid).collect();
    if ok.is_empty() {
        return Err(format!("{name} is part of the system and stays on."));
    }
    for p in &ok {
        unsafe { libc::kill(*p as i32, libc::SIGTERM) };
    }
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if ok.iter().all(|p| !std::path::Path::new(&format!("/proc/{p}")).exists() || text(format!("/proc/{p}/stat")).contains(") Z")) {
            return Ok(format!("{name} was closed."));
        }
    }
    Err(format!("{name} was asked to close but is still running."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_system_cannot_be_ended() {
        for n in KEEP {
            assert!(!procs().iter().any(|p| p.mine && p.name == *n) || end(group(n)).is_err(), "{n}");
        }
        assert!(end("no such program").is_err());
    }
}
