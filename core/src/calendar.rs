//! The owner's calendar. Times are kept as they read on the wall, in minutes since 1970, so an event at 9 stays at 9.
use crate::control::Taint;
use crate::util::{data_dir, now, Res};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;

const DAY: i64 = 1440;
const REPEATS: &[&str] = &["never", "daily", "weekdays", "weekly", "monthly", "yearly"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEK: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Event {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub notes: String,
    pub start: i64,
    /// Minutes. Whole days for an all-day event.
    pub len: i64,
    pub all_day: bool,
    pub repeat: String,
    /// Last day it can repeat on.
    pub until: Option<i64>,
    /// Days taken out of a repeating event.
    #[serde(default)]
    pub skip: Vec<i64>,
    /// Minutes before the start.
    pub remind: Option<i64>,
    /// Start of the last occurrence the owner was reminded of.
    #[serde(default)]
    pub told: i64,
    /// Written after reading outside content, so its words are treated the same way later.
    #[serde(default)]
    pub untrusted: bool,
}

pub struct Calendar(Mutex<Vec<Event>>);

/// Days since 1970 for a date, and back. Works for every year the calendar accepts.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
fn civil(n: i64) -> (i64, i64, i64) {
    let z = n + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}
fn month_len(y: i64, m: i64) -> i64 {
    if m == 12 { 31 } else { days(y, m + 1, 1) - days(y, m, 1) }
}
/// Monday is 0.
fn weekday(n: i64) -> i64 {
    (n + 3).rem_euclid(7)
}
fn iso(n: i64) -> String {
    let (y, m, d) = civil(n);
    format!("{y:04}-{m:02}-{d:02}")
}
fn hm(t: i64) -> String {
    let t = t.rem_euclid(DAY);
    format!("{:02}:{:02}", t / 60, t % 60)
}
fn long(n: i64) -> String {
    let (y, m, d) = civil(n);
    format!("{} {d} {} {y}", WEEK[weekday(n) as usize], MONTHS[m as usize - 1])
}
fn wall_now() -> i64 {
    let l = crate::schedule::local(now());
    days(l.tm_year as i64 + 1900, l.tm_mon as i64 + 1, l.tm_mday as i64) * DAY + l.tm_hour as i64 * 60 + l.tm_min as i64
}
fn near(day: i64, today: i64) -> String {
    match day - today {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        _ => {
            let (_, m, d) = civil(day);
            format!("{} {d} {}", &WEEK[weekday(day) as usize][..3], &MONTHS[m as usize - 1][..3])
        }
    }
}

fn day_of(s: &str) -> Res<i64> {
    let today = wall_now().div_euclid(DAY);
    match s.trim().to_lowercase().as_str() {
        "today" => return Ok(today),
        "tomorrow" => return Ok(today + 1),
        _ => {}
    }
    let p: Vec<i64> = s.trim().split('-').filter_map(|x| x.parse().ok()).collect();
    match p[..] {
        [y, m, d] if (1970..=2200).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= month_len(y, m) => Ok(days(y, m, d)),
        _ => Err(format!("{s:?} is not a date. Write it like 2026-12-30.")),
    }
}
/// Reads 9, 9:30, 14.30, 2pm and 2:30 pm.
fn time_of(s: &str) -> Res<i64> {
    let bad = || format!("{s:?} is not a time. Write it like 14:30.");
    let t = s.trim().to_lowercase().replace('.', ":");
    let (t, half) = match (t.strip_suffix("am"), t.strip_suffix("pm")) {
        (Some(t), _) => (t.trim().to_string(), Some(0)),
        (_, Some(t)) => (t.trim().to_string(), Some(12)),
        _ => (t, None),
    };
    let mut p = t.split(':');
    let mut num = |need: bool| p.next().map_or(if need { Err(bad()) } else { Ok(0) }, |x| if x.is_empty() || x.len() > 2 { Err(bad()) } else { x.parse::<i64>().map_err(|_| bad()) });
    // Seconds are accepted and dropped, since models like to write them.
    let (h, m, _) = (num(true)?, num(false)?, num(false)?);
    let h = match half {
        Some(add) if (1..=12).contains(&h) => h % 12 + add,
        Some(_) => return Err(bad()),
        None => h,
    };
    if (0..24).contains(&h) && (0..60).contains(&m) { Ok(h * 60 + m) } else { Err(bad()) }
}
/// A date with or without a time.
fn moment(s: &str) -> Res<(i64, Option<i64>)> {
    let s = s.trim();
    match s.split_once([' ', 'T']) {
        Some((d, t)) if !t.trim().is_empty() => Ok((day_of(d)?, Some(time_of(t)?))),
        _ => Ok((day_of(s)?, None)),
    }
}

impl Event {
    fn on(&self, day: i64) -> bool {
        let first = self.start.div_euclid(DAY);
        if day < first || self.until.is_some_and(|u| day > u) || self.skip.contains(&day) {
            return false;
        }
        let ((_, fm, fd), (y, m, d)) = (civil(first), civil(day));
        // The 31st becomes the last day of a shorter month.
        let same = d == fd.min(month_len(y, m));
        match self.repeat.as_str() {
            "daily" => true,
            "weekdays" => day == first || weekday(day) < 5,
            "weekly" => (day - first) % 7 == 0,
            "monthly" => same,
            "yearly" => m == fm && same,
            _ => day == first,
        }
    }
    /// Starts of every occurrence that touches the days from `a` to `b`.
    fn starts(&self, a: i64, b: i64) -> Vec<i64> {
        let (first, at) = (self.start.div_euclid(DAY), self.start.rem_euclid(DAY));
        let reach = (at + self.len.max(1) - 1).div_euclid(DAY);
        if self.repeat == "never" {
            return if first <= b && first + reach >= a { vec![self.start] } else { vec![] };
        }
        (first.max(a - reach)..=b).filter(|d| self.on(*d)).map(|d| d * DAY + at).collect()
    }
    fn span(&self, start: i64) -> String {
        let last = (start + self.len.max(1) - 1).div_euclid(DAY);
        let same = last == start.div_euclid(DAY);
        match (self.all_day, same) {
            (true, true) => "All day".into(),
            (true, false) => format!("All day until {}", near(last, i64::MIN / 2)),
            (false, _) if self.len == 0 => hm(start),
            (false, true) => format!("{} to {}", hm(start), hm(start + self.len)),
            (false, false) => format!("{} to {} {}", hm(start), near((start + self.len).div_euclid(DAY), i64::MIN / 2), hm(start + self.len)),
        }
    }
    fn line(&self, start: i64) -> String {
        let extra = |k: &str, v: &str| if v.is_empty() { String::new() } else { format!("{k}{v}") };
        format!("{}: {}, {} - {}{}{}{}", self.id, long(start.div_euclid(DAY)), self.span(start), self.title, extra(" at ", &self.place),
            if self.repeat == "never" { String::new() } else { format!(" (repeats {})", self.repeat) }, extra("\n    ", &self.notes))
    }
    fn item(&self, start: i64) -> Value {
        // The last minute counts, so an all-day event ends on its last day and not on the next.
        let end = self.start + self.len;
        let last = if self.all_day { (end - 1).div_euclid(DAY) } else { end.div_euclid(DAY) };
        let first = self.start.div_euclid(DAY);
        json!({"id": self.id, "title": self.title, "place": self.place, "notes": self.notes, "all_day": self.all_day,
            "time": if self.all_day { String::new() } else { hm(start) }, "span": self.span(start), "date": iso(start.div_euclid(DAY)),
            "first": iso(first), "from": if self.all_day { String::new() } else { hm(self.start) }, "to": if self.all_day { String::new() } else { hm(end) },
            "last": if last == first { String::new() } else { iso(last) }, "repeat": self.repeat, "remind": self.remind.map_or("none".into(), |r| r.to_string())})
    }
    /// Takes over whatever the request names. Used for new events and for changes.
    fn fill(&mut self, a: &Value) -> Res<()> {
        let g = |k: &str| a[k].as_str().map(str::trim);
        for (k, to) in [("title", &mut self.title), ("place", &mut self.place), ("notes", &mut self.notes)] {
            if let Some(v) = g(k) {
                *to = crate::util::clip(v, if k == "notes" { 2000 } else { 200 });
            }
        }
        if self.title.is_empty() {
            return Err("Give the event a name.".into());
        }
        let kept = self.len;
        if let Some(v) = g("start") {
            let (d, t) = moment(v)?;
            if t.is_none() != self.all_day {
                self.len = if t.is_none() { DAY } else { 60 };
                self.all_day = t.is_none();
            }
            self.start = d * DAY + t.unwrap_or(0);
            self.told = 0;
        }
        if let Some(v) = g("end").filter(|v| !v.is_empty()) {
            // A time alone means the same day, or the next one if that is clearly meant.
            let (day, time) = match time_of(v) {
                Ok(t) => (None, Some(t)),
                Err(_) => moment(v).map(|(d, t)| (Some(d), t))?,
            };
            let first = self.start.div_euclid(DAY);
            self.len = match (self.all_day, day, time) {
                (true, Some(d), None) => (d - first + 1) * DAY,
                (true, ..) => return Err("An all-day event ends on a date, without a time.".into()),
                (false, Some(d), t) => d * DAY + t.ok_or("Give the time it ends as well.")? - self.start,
                (false, None, t) => {
                    let l = first * DAY + t.unwrap_or(0) - self.start;
                    if l < 0 && l + DAY <= 720 { l + DAY } else { l }
                }
            };
            if self.len < 0 || self.all_day && self.len < DAY {
                self.len = kept;
                return Err("It ends before it starts.".into());
            }
        }
        if self.len > 366 * DAY {
            return Err("An event can last a year at most.".into());
        }
        if let Some(v) = g("repeat") {
            if !REPEATS.contains(&v) {
                return Err(format!("It can repeat {}.", REPEATS[1..].join(", ")));
            }
            self.repeat = v.into();
        }
        if let Some(v) = g("until") {
            self.until = if v.is_empty() || v == "none" { None } else { Some(day_of(v)?) };
        }
        if self.repeat != "never" && self.until.is_some_and(|u| u < self.start.div_euclid(DAY)) {
            return Err("It stops repeating before it starts.".into());
        }
        if let Some(v) = g("remind") {
            self.remind = match v {
                "" | "none" => None,
                v => Some(v.parse::<i64>().ok().filter(|n| (0..=40320).contains(n)).ok_or("A reminder is a number of minutes before the start, up to four weeks, or none.")?),
            };
        }
        Ok(())
    }
}

/// What to put on the owner's screen when an event comes near.
pub struct Reminder {
    pub title: String,
    pub text: String,
}

impl Calendar {
    pub fn load() -> Res<Calendar> {
        let p = data_dir().join("calendar.json");
        let v = match std::fs::read(&p) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| {
                // Never written over, so it can be looked at and repaired.
                let _ = std::fs::rename(&p, p.with_extension(format!("broken-{}", now())));
                format!("The calendar could not be read and was set aside: {e}")
            })?,
            Err(_) => vec![],
        };
        Ok(Calendar(Mutex::new(v)))
    }
    pub fn empty() -> Calendar {
        Calendar(Mutex::default())
    }
    /// Changes a copy first, so a full disk cannot leave the screen and the file telling different things.
    fn edit<T>(&self, f: impl FnOnce(&mut Vec<Event>) -> Res<T>) -> Res<T> {
        let mut g = self.0.lock().unwrap();
        let mut v = g.clone();
        let r = f(&mut v)?;
        crate::util::write_atomic(&data_dir().join("calendar.json"), &serde_json::to_vec(&v).map_err(|e| e.to_string())?, 0o600)?;
        *g = v;
        Ok(r)
    }
    /// Names of other events at the same time as the event's next occurrence.
    fn clash(v: &[Event], e: &Event) -> Vec<String> {
        if e.all_day || e.len == 0 {
            return vec![];
        }
        let (a, b) = (e.start.div_euclid(DAY), (e.start + e.len).div_euclid(DAY));
        v.iter().filter(|o| o.id != e.id && !o.all_day && o.starts(a, b).iter().any(|s| *s < e.start + e.len && e.start < s + o.len)).map(|o| o.title.clone()).take(3).collect()
    }
    /// Returns the event as text, what it clashes with, and its number.
    pub fn add(&self, a: &Value, t: Taint) -> Res<(String, Vec<String>, u64)> {
        let mut e = Event { id: 0, title: String::new(), place: String::new(), notes: String::new(), start: 0, len: 60, all_day: false, repeat: "never".into(), until: None, skip: vec![], remind: None, told: 0, untrusted: t.untrusted };
        e.fill(a)?;
        if a["remind"].is_null() && !e.all_day {
            e.remind = Some(10);
        }
        self.edit(|v| {
            if v.len() >= 5000 {
                return Err("The calendar is full. Remove some old events first.".into());
            }
            e.id = v.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            let r = (e.line(e.start), Self::clash(v, &e), e.id);
            v.push(e);
            Ok(r)
        })
    }
    pub fn change(&self, id: u64, a: &Value, t: Taint) -> Res<(String, Vec<String>, Event)> {
        self.edit(|v| {
            let i = v.iter().position(|e| e.id == id).ok_or("There is no such event.")?;
            let (old, mut e) = (v[i].clone(), v[i].clone());
            e.fill(a)?;
            e.untrusted |= t.untrusted;
            v[i] = e.clone();
            Ok((e.line(e.start), Self::clash(v, &e), old))
        })
    }
    /// Removes an event, or only one day of a repeating one.
    pub fn remove(&self, id: u64, day: &str) -> Res<(String, Event)> {
        self.edit(|v| {
            let i = v.iter().position(|e| e.id == id).ok_or("There is no such event.")?;
            let old = v[i].clone();
            if day.is_empty() || old.repeat == "never" {
                v.remove(i);
                return Ok((format!("Removed {} from the calendar.", old.title), old));
            }
            let d = day_of(day)?;
            if !old.on(d) {
                return Err(format!("{} is not on that day.", old.title));
            }
            v[i].skip.push(d);
            Ok((format!("{} is removed on {} only.", old.title, long(d)), old))
        })
    }
    /// Puts an event back exactly as it was, for undo.
    pub fn put(&self, e: &Value) -> Res<String> {
        let e: Event = serde_json::from_value(e.clone()).map_err(|_| "That event cannot be put back.")?;
        self.edit(|v| {
            v.retain(|x| x.id != e.id);
            let t = format!("{} is back as it was.", e.title);
            v.push(e);
            Ok(t)
        })
    }
    /// Events as text, and whether any was written after reading outside content.
    pub fn text(&self, from: &str, count: u64, query: &str) -> Res<(String, bool)> {
        let a = if from.is_empty() { wall_now().div_euclid(DAY) } else { day_of(from)? };
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let n = (if count > 0 { count } else if words.is_empty() { 7 } else { 366 }).min(400) as i64;
        let v = self.0.lock().unwrap();
        let mut hit: Vec<(i64, &Event)> = v.iter().filter(|e| {
            let t = format!("{} {} {}", e.title, e.place, e.notes).to_lowercase();
            words.iter().all(|w| t.contains(w))
        }).flat_map(|e| e.starts(a, a + n - 1).into_iter().map(move |s| (s, e))).collect();
        hit.sort_by_key(|(s, e)| (*s, e.id));
        if hit.is_empty() {
            return Ok((format!("Nothing is planned from {} to {}.", long(a), long(a + n - 1)), false));
        }
        let more = hit.len().saturating_sub(100);
        let mut t = hit.iter().take(100).map(|(s, e)| e.line(*s)).collect::<Vec<_>>().join("\n");
        if more > 0 {
            t += &format!("\nand {more} more. Ask for fewer days to see them.");
        }
        Ok((t, hit.iter().any(|(_, e)| e.untrusted)))
    }
    /// Six weeks around a month for the screen, and what comes next.
    pub fn view(&self, month: &str) -> Value {
        let t = wall_now();
        let today = t.div_euclid(DAY);
        let first = day_of(&format!("{month}-01")).unwrap_or(today);
        let (y, m, d) = civil(first);
        let first = first - d + 1;
        let a = first - weekday(first);
        let step = |by: i64| { let (y, m, _) = civil(if by < 0 { first - 1 } else { first + month_len(y, m) }); format!("{y:04}-{m:02}") };
        let v = self.0.lock().unwrap();
        let mut cells: Vec<Vec<(i64, &Event)>> = vec![vec![]; 42];
        for e in v.iter() {
            for s in e.starts(a, a + 41) {
                let last = (s + e.len.max(1) - 1).div_euclid(DAY);
                (s.div_euclid(DAY).max(a)..=last.min(a + 41)).for_each(|d| cells[(d - a) as usize].push((s, e)));
            }
        }
        let cells: Vec<Value> = cells.into_iter().enumerate().map(|(i, mut c)| {
            c.sort_by_key(|(s, e)| (!e.all_day, *s, e.id));
            let n = a + i as i64;
            let (_, cm, cd) = civil(n);
            json!({"date": iso(n), "n": cd, "inside": cm == m, "today": n == today, "name": format!("{} {cd} {}", WEEK[weekday(n) as usize], MONTHS[cm as usize - 1]), "items": c.iter().map(|(s, e)| e.item(*s)).collect::<Vec<_>>()})
        }).collect();
        let mut soon: Vec<(i64, &Event)> = v.iter().flat_map(|e| e.starts(today, today + 60).into_iter().filter(|s| s + e.len.max(1) > t).take(4).map(move |s| (s, e))).collect();
        soon.sort_by_key(|(s, e)| (*s, e.id));
        let soon: Vec<Value> = soon.iter().take(4).map(|(s, e)| {
            let day = near(s.div_euclid(DAY).max(today), today);
            json!({"title": e.title, "when": if e.all_day { day } else if *s <= t { format!("Now, until {}", hm(s + e.len)) } else { format!("{day}, {}", hm(*s)) }, "place": e.place, "date": iso(s.div_euclid(DAY).max(today))})
        }).collect();
        json!({"event": "calendar", "title": format!("{} {y}", MONTHS[m as usize - 1]), "month": format!("{y:04}-{m:02}"), "prev": step(-1), "next": step(1), "today": iso(today), "days": cells, "soon": soon})
    }
    /// Reminders whose time has come. Those missed while the device was off still show if the event has not started.
    pub fn due(&self) -> Vec<Reminder> {
        let t = wall_now();
        let today = t.div_euclid(DAY);
        let find = |e: &Event| {
            let r = e.remind?;
            let s = e.starts((t - 5).div_euclid(DAY), (t + r).div_euclid(DAY)).into_iter().find(|s| *s > e.told && s - r <= t && t <= s + 5)?;
            Some((s, r))
        };
        if !self.0.lock().unwrap().iter().any(|e| find(e).is_some()) {
            return vec![];
        }
        // Noted before it is shown, so a crash cannot make one repeat.
        self.edit(|v| {
            Ok(v.iter_mut().filter_map(|e| {
                let (s, _) = find(e)?;
                e.told = s;
                let day = near(s.div_euclid(DAY), today);
                let at = if e.place.is_empty() { String::new() } else { format!(" at {}", e.place) };
                let text = if e.all_day { format!("{day}, all day{at}.") } else if s <= t { format!("Starts now{at}.") } else if day == "Today" { format!("Starts at {}{at}.", hm(s)) } else { format!("{day} at {}{at}.", hm(s)) };
                Some(Reminder { title: e.title.clone(), text })
            }).collect())
        }).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ev(a: Value) -> Event {
        let mut e = Event { id: 1, title: String::new(), place: String::new(), notes: String::new(), start: 0, len: 60, all_day: false, repeat: "never".into(), until: None, skip: vec![], remind: None, told: 0, untrusted: false };
        e.fill(&a).unwrap();
        e
    }
    fn on(e: &Event, a: &str, b: &str) -> Vec<String> {
        e.starts(day_of(a).unwrap(), day_of(b).unwrap()).iter().map(|s| iso(s.div_euclid(DAY))).collect()
    }
    #[test]
    fn dates_convert_both_ways() {
        assert_eq!((days(1970, 1, 1), days(2026, 12, 30), civil(20817)), (0, 20817, (2026, 12, 30)));
        for n in (0..84000).step_by(13) {
            let (y, m, d) = civil(n);
            assert_eq!(days(y, m, d), n);
        }
        assert_eq!(long(days(2026, 12, 30)), "Wednesday 30 December 2026");
        for bad in ["2026-02-29", "2026-13-01", "2026-1", "30 December", "1950-01-01", ""] {
            assert!(day_of(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn times_are_read_the_way_people_write_them() {
        for (s, m) in [("9", 540), ("9:30", 570), ("14.30", 870), ("2pm", 840), ("2:30 pm", 870), ("12am", 0), ("12 PM", 720), ("00:00", 0), ("14:30:00", 870)] {
            assert_eq!(time_of(s), Ok(m), "{s}");
        }
        for bad in ["", "25", "9:75", "13pm", "0am", "noon", "9:", "-1"] {
            assert!(time_of(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn repeating_events_land_on_the_right_days() {
        let m = ev(json!({"title": "Rent", "start": "2026-01-31", "repeat": "monthly"}));
        assert_eq!(on(&m, "2026-02-01", "2026-05-01"), ["2026-02-28", "2026-03-31", "2026-04-30"]);
        let y = ev(json!({"title": "Leap", "start": "2024-02-29", "repeat": "yearly"}));
        assert_eq!(on(&y, "2026-01-01", "2028-12-31"), ["2026-02-28", "2027-02-28", "2028-02-29"]);
        let w = ev(json!({"title": "Class", "start": "2026-12-28 09:00", "repeat": "weekdays", "until": "2027-01-04"}));
        assert_eq!(on(&w, "2026-12-31", "2027-01-31"), ["2026-12-31", "2027-01-01", "2027-01-04"]);
        let mut d = ev(json!({"title": "Pill", "start": "2026-12-28 08:00", "repeat": "daily"}));
        d.skip.push(day_of("2026-12-29").unwrap());
        assert_eq!(on(&d, "2026-12-01", "2026-12-30"), ["2026-12-28", "2026-12-30"]);
    }
    #[test]
    fn ends_are_worked_out() {
        assert_eq!(ev(json!({"title": "a", "start": "2026-12-30 14:00"})).len, 60);
        assert_eq!(ev(json!({"title": "a", "start": "2026-12-30T14:00", "end": "15:30"})).len, 90);
        assert_eq!(ev(json!({"title": "a", "start": "2026-12-30 22:00", "end": "2:00"})).len, 240);
        let trip = ev(json!({"title": "a", "start": "2026-12-30", "end": "2027-01-02"}));
        assert_eq!((trip.all_day, trip.len, on(&trip, "2027-01-02", "2027-01-05").len(), on(&trip, "2027-01-03", "2027-01-05").len()), (true, 4 * DAY, 1, 0));
        // Moving an event keeps its length.
        let mut e = ev(json!({"title": "a", "start": "2026-12-30 14:00", "end": "14:20"}));
        e.fill(&json!({"start": "2026-12-31 09:00"})).unwrap();
        assert_eq!((e.len, e.span(e.start)), (20, "09:00 to 09:20".into()));
        for bad in [json!({"end": "2026-12-01 10:00"}), json!({"end": "08:59", "start": "2026-12-31 09:00"}), json!({"title": " "}), json!({"repeat": "hourly"}), json!({"remind": "soon"}), json!({"repeat": "daily", "until": "2020-01-01"})] {
            assert!(e.clone().fill(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn overlapping_events_are_named() {
        let mut a = ev(json!({"title": "Standup", "start": "2026-12-01 09:00", "end": "09:30", "repeat": "daily"}));
        a.id = 2;
        let v = [a];
        assert_eq!(Calendar::clash(&v, &ev(json!({"title": "b", "start": "2026-12-30 09:15"}))), ["Standup"]);
        assert!(Calendar::clash(&v, &ev(json!({"title": "b", "start": "2026-12-30 09:30"}))).is_empty());
    }
}
