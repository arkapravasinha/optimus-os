//! Tasks that run by themselves at set times, written as standard five-field cron lines in local time.
use crate::control::Taint;
use crate::util::{data_dir, now, Res};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone)]
pub struct Schedule {
    pub id: u64,
    pub title: String,
    pub task: String,
    pub cron: String,
    pub once: bool,
    pub on: bool,
    pub next: u64,
    pub last: u64,
    /// Exposure of the chat that wrote the task, carried into every run.
    pub untrusted: bool,
    pub private: bool,
}

pub struct Schedules(Mutex<Vec<Schedule>>);

struct Cron {
    min: u64,
    hour: u64,
    day: u64,
    month: u64,
    week: u64,
    any_day: bool,
    any_week: bool,
}

fn field(f: &str, lo: u64, hi: u64, names: &[&str]) -> Res<u64> {
    let bad = || format!("{f:?} is not a valid schedule field.");
    let num = |s: &str| -> Res<u64> {
        let v = names.iter().position(|n| *n == s.to_lowercase()).map(|i| i as u64 + lo).or(s.parse().ok()).ok_or_else(bad)?;
        if (lo..=hi).contains(&v) { Ok(v) } else { Err(bad()) }
    };
    let mut bits = 0;
    for part in f.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u64>().ok().filter(|s| *s > 0).ok_or_else(bad)?),
            None => (part, 1),
        };
        let (a, b) = match range.split_once('-') {
            _ if range == "*" => (lo, hi),
            Some((a, b)) => (num(a)?, num(b)?),
            None if step > 1 => (num(range)?, hi),
            None => (num(range)?, num(range)?),
        };
        if a > b {
            return Err(bad());
        }
        (a..=b).step_by(step as usize).for_each(|i| bits |= 1 << i);
    }
    Ok(bits)
}
fn parse(c: &str) -> Res<Cron> {
    let f: Vec<&str> = c.split_whitespace().collect();
    if f.len() != 5 {
        return Err("A schedule needs five fields: minute, hour, day, month, weekday.".into());
    }
    let week = field(f[4], 0, 7, &["sun", "mon", "tue", "wed", "thu", "fri", "sat"])?;
    let c = Cron {
        min: field(f[0], 0, 59, &[])?,
        hour: field(f[1], 0, 23, &[])?,
        day: field(f[2], 1, 31, &[])?,
        month: field(f[3], 1, 12, &["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"])?,
        week: week | (week >> 7 & 1),
        any_day: f[2] == "*",
        any_week: f[4] == "*",
    };
    // Every run can cost money, so a slip such as "* * * * *" is refused.
    let m: Vec<u32> = (0..60).filter(|i| c.min >> i & 1 == 1).collect();
    if m.windows(2).any(|w| w[1] - w[0] < 5) || (m.len() > 1 && c.hour.count_ones() > 1 && m[0] + 60 - m[m.len() - 1] < 5) {
        return Err("A schedule can run every 5 minutes at most.".into());
    }
    Ok(c)
}
pub fn local(t: u64) -> libc::tm {
    let t = t as libc::time_t;
    // SAFETY: tm is plain data, and localtime_r only writes to it.
    unsafe {
        let mut tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    }
}
/// First matching minute after `after`.
fn next(c: &Cron, after: u64) -> Res<u64> {
    let mut t = (after / 60 + 1) * 60;
    let end = after + 5 * 366 * 86400;
    while t < end {
        let l = local(t);
        let has = |set: u64, v: i32| set >> v & 1 == 1;
        // Standard rule: when both day fields are limited, either one is enough.
        let (d, w) = (has(c.day, l.tm_mday), has(c.week, l.tm_wday));
        let day = if c.any_day || c.any_week { d && w } else { d || w };
        if !has(c.month, l.tm_mon + 1) || !day {
            t += ((23 - l.tm_hour) * 3600 + (60 - l.tm_min) * 60) as u64;
        } else if !has(c.hour, l.tm_hour) {
            t += (60 - l.tm_min) as u64 * 60;
        } else if !has(c.min, l.tm_min) {
            t += 60;
        } else {
            return Ok(t);
        }
    }
    Err("That date never comes.".into())
}
/// Time of day, such as 14:05.
pub fn clock(t: u64) -> String {
    let l = local(t);
    format!("{:02}:{:02}", l.tm_hour, l.tm_min)
}
pub fn when(t: u64) -> String {
    let l = local(t);
    let (d, m) = (["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"], ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]);
    format!("{} {} {}, {:02}:{:02}", d[l.tm_wday as usize], l.tm_mday, m[l.tm_mon as usize], l.tm_hour, l.tm_min)
}

impl Schedules {
    pub fn load() -> Schedules {
        let mut v: Vec<Schedule> = std::fs::read(data_dir().join("schedules.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Runs missed while the device was off are skipped, not fired all at once.
        for s in v.iter_mut().filter(|s| s.next <= now()) {
            match parse(&s.cron).and_then(|c| next(&c, now())) {
                Ok(n) if !s.once => s.next = n,
                _ => s.on = false,
            }
        }
        Schedules(Mutex::new(v))
    }
    fn save(v: &[Schedule]) -> Res<()> {
        crate::util::write_atomic(&data_dir().join("schedules.json"), &serde_json::to_vec(v).map_err(|e| e.to_string())?, 0o600)
    }
    pub fn add(&self, title: &str, task: &str, cron: &str, once: bool, t: Taint) -> Res<(u64, String)> {
        if title.trim().is_empty() || task.trim().is_empty() {
            return Err("A schedule needs a title and a task.".into());
        }
        let n = next(&parse(cron)?, now())?;
        let mut v = self.0.lock().unwrap();
        if v.len() >= 50 {
            return Err("There are already 50 schedules. Remove some first.".into());
        }
        let id = v.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        v.push(Schedule { id, title: title.trim().into(), task: task.trim().into(), cron: cron.trim().into(), once, on: true, next: n, last: 0, untrusted: t.untrusted, private: t.private });
        Self::save(&v)?;
        Ok((id, when(n)))
    }
    pub fn remove(&self, id: u64) -> Res<Schedule> {
        let mut v = self.0.lock().unwrap();
        let i = v.iter().position(|s| s.id == id).ok_or("There is no such schedule.")?;
        let s = v.remove(i);
        Self::save(&v)?;
        Ok(s)
    }
    pub fn set(&self, id: u64, on: bool) -> Res<()> {
        let mut v = self.0.lock().unwrap();
        let s = v.iter_mut().find(|s| s.id == id).ok_or("There is no such schedule.")?;
        s.next = next(&parse(&s.cron)?, now())?;
        s.on = on;
        Self::save(&v)
    }
    pub fn get(&self, id: u64) -> Option<Schedule> {
        self.0.lock().unwrap().iter().find(|s| s.id == id).cloned()
    }
    pub fn all(&self) -> Vec<Schedule> {
        self.0.lock().unwrap().clone()
    }
    /// Schedules whose time has come. Each is moved on first, so a crash cannot make one repeat.
    pub fn due(&self) -> Vec<Schedule> {
        let mut v = self.0.lock().unwrap();
        let t = now();
        let mut out = vec![];
        for s in v.iter_mut().filter(|s| s.on && s.next <= t) {
            s.last = t;
            match parse(&s.cron).and_then(|c| next(&c, t)) {
                Ok(n) if !s.once => s.next = n,
                _ => s.on = false,
            }
            out.push(s.clone());
        }
        if !out.is_empty() && Self::save(&v).is_err() {
            return vec![];
        }
        out
    }
    pub fn text(&self) -> String {
        let v = self.0.lock().unwrap();
        if v.is_empty() {
            return "There are no schedules.".into();
        }
        v.iter().map(|s| format!("{}: {} ({}) {}", s.id, s.title, s.cron, if s.on { format!("next {}", when(s.next)) } else { "paused".into() })).collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(c: &str, after: u64) -> String {
        when(next(&parse(c).unwrap(), after).unwrap())
    }
    #[test]
    fn next_run_is_right() {
        std::env::set_var("TZ", "UTC");
        let t = 1798588800; // Wed 30 Dec 2026, 00:00 UTC
        assert_eq!(when(t), "Wed 30 Dec, 00:00");
        assert_eq!(at("0 8 * * *", t), "Wed 30 Dec, 08:00");
        assert_eq!(at("30 7 * * mon-fri", t + 8 * 3600), "Thu 31 Dec, 07:30");
        assert_eq!(at("0 9 1 * *", t), "Fri 1 Jan, 09:00");
        assert_eq!(at("*/15 * * * *", t + 60), "Wed 30 Dec, 00:15");
        assert_eq!(at("0 0 * * 7", t), "Sun 3 Jan, 00:00");
        assert_eq!(at("0 6 13 * fri", t), "Fri 1 Jan, 06:00");
        assert_eq!(at("0 0 29 2 *", t), "Tue 29 Feb, 00:00");
    }
    #[test]
    fn bad_or_too_frequent_lines_are_refused() {
        for c in ["", "* * * * *", "*/2 * * * *", "0,1 * * * *", "0,59 * * * *", "60 * * * *", "0 24 * * *", "0 0 0 * *", "a b c d e", "0 5-2 * * *", "*/0 * * * *", "0 0 * *"] {
            assert!(parse(c).is_err(), "{c}");
        }
        assert!(next(&parse("0 0 31 2 *").unwrap(), 1798588800).is_err());
    }
}
