//! What Optimus remembers between conversations: short facts about the owner, and past conversations.
//! All of it stays in private files on the device, and the owner can read and delete every line.
use crate::util::{clip, data_dir, now, write_atomic, Res};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Mutex;

const MOST: usize = 500;
const LONGEST: usize = 300;
/// How much of it goes along with a new conversation.
const ALONG: usize = 4000;
const ARCHIVE: u64 = 4 << 20;

struct State {
    on: bool,
    items: Vec<Value>,
}
pub struct Memory(Mutex<State>);

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).map(String::from).collect()
}
/// Counts how many of the asked words occur, so the best match comes first.
fn score(q: &[String], text: &str) -> usize {
    let t = words(text);
    q.iter().filter(|w| t.iter().any(|x| x.starts_with(w.as_str()) || w.len() > 4 && w.starts_with(x.as_str()) && x.len() > 3)).count()
}
/// Passwords, keys and card numbers do not belong in a list that travels with every conversation.
fn secret(s: &str) -> bool {
    let low = s.to_lowercase();
    let digits = s.split(|c: char| !(c.is_ascii_digit() || c == ' ' || c == '-')).map(|p| p.chars().filter(|c| c.is_ascii_digit()).count()).max().unwrap_or(0);
    ["password", "passcode", "passphrase", "api key", "secret key", "private key", "pin is", "pin code", "cvv"].iter().any(|w| low.contains(w))
        || digits >= 13
        || s.split_whitespace().any(|w| w.len() >= 24 && !w.contains("://") && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_alphabetic()))
}

impl Memory {
    pub fn load() -> Memory {
        let v: Value = std::fs::read(data_dir().join("memory.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Memory(Mutex::new(State { on: v["on"] != false, items: v["items"].as_array().cloned().unwrap_or_default() }))
    }
    fn store(s: &State) -> Res<()> {
        write_atomic(&data_dir().join("memory.json"), json!({"on": s.on, "items": s.items}).to_string().as_bytes(), 0o600)
    }
    /// `private` marks something learned from files or accounts. It is never sent along by itself.
    pub fn save(&self, text: &str, private: bool) -> Res<u64> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || text.chars().count() > LONGEST {
            return Err(format!("A memory is one short sentence, up to {LONGEST} characters."));
        }
        if secret(&text) {
            return Err("Passwords, keys and card numbers are never remembered.".into());
        }
        let mut s = self.0.lock().unwrap();
        if !s.on {
            return Err("The owner turned memory off.".into());
        }
        if let Some(i) = s.items.iter().find(|i| i["text"].as_str().is_some_and(|t| t.eq_ignore_ascii_case(&text))) {
            return Ok(i["id"].as_u64().unwrap_or(0));
        }
        if s.items.len() >= MOST {
            return Err("Memory is full. Forget something first.".into());
        }
        let id = s.items.iter().filter_map(|i| i["id"].as_u64()).max().unwrap_or(0) + 1;
        s.items.push(json!({"id": id, "text": text, "time": now(), "private": private}));
        Self::store(&s)?;
        Ok(id)
    }
    pub fn forget(&self, id: u64) -> Res<Value> {
        let mut s = self.0.lock().unwrap();
        let i = s.items.iter().position(|i| i["id"] == id).ok_or("There is no such memory.")?;
        let gone = s.items.remove(i);
        Self::store(&s)?;
        Ok(gone)
    }
    pub fn turn(&self, on: bool) -> Res<()> {
        let mut s = self.0.lock().unwrap();
        s.on = on;
        Self::store(&s)
    }
    pub fn list(&self) -> Value {
        let s = self.0.lock().unwrap();
        json!({"event": "memory", "on": s.on, "items": s.items.iter().rev().map(|i| json!({"id": i["id"], "text": i["text"], "private": i["private"], "when": crate::schedule::when(i["time"].as_u64().unwrap_or(0))})).collect::<Vec<_>>(), "talks": talks().lines().count()})
    }
    /// Matching facts, and whether any of them came from private data.
    pub fn search(&self, q: &str) -> (String, bool) {
        let (s, w) = (self.0.lock().unwrap(), words(q));
        let mut hit: Vec<(usize, &Value)> = s.items.iter().map(|i| (score(&w, i["text"].as_str().unwrap_or("")), i)).filter(|h| h.0 > 0 || w.is_empty()).collect();
        hit.sort_by_key(|h| std::cmp::Reverse(h.0));
        hit.truncate(30);
        (hit.iter().map(|(_, i)| format!("{}: {}", i["id"], i["text"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"), hit.iter().any(|h| h.1["private"] == true))
    }
    /// What a new conversation starts with. The newest facts win when there are too many.
    pub fn along(&self) -> String {
        let s = self.0.lock().unwrap();
        let (mut out, mut n) = (vec![], 0);
        for i in s.items.iter().rev().filter(|i| s.on && i["private"] != true) {
            let t = i["text"].as_str().unwrap_or("");
            n += t.len();
            if n > ALONG {
                break;
            }
            out.push(format!("- {t}"));
        }
        out.reverse();
        out.join("\n")
    }
    pub fn keep_talk(&self, chat: u64, title: &str, asked: &str, answer: &str) {
        if !self.0.lock().unwrap().on {
            return;
        }
        let p = data_dir().join("talks.jsonl");
        // Starts dropping the older half once the file is large, so the card never fills up.
        if p.metadata().is_ok_and(|m| m.len() > ARCHIVE) {
            let t = talks();
            let l: Vec<&str> = t.lines().collect();
            let _ = write_atomic(&p, (l[l.len() / 2..].join("\n") + "\n").as_bytes(), 0o600);
        }
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&p) {
            let _ = f.write_all(format!("{}\n", json!({"time": now(), "chat": chat, "title": title, "asked": clip(asked, 1000), "answer": clip(answer, 2000)})).as_bytes());
        }
    }
    pub fn forget_talks(&self) -> Res<()> {
        match std::fs::remove_file(data_dir().join("talks.jsonl")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}
fn talks() -> String {
    std::fs::read_to_string(data_dir().join("talks.jsonl")).unwrap_or_default()
}
pub fn search_talks(q: &str) -> String {
    let w = words(q);
    let mut hit: Vec<(usize, u64, Value)> = talks().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).map(|v| (score(&w, &format!("{} {}", v["asked"], v["answer"])), v["time"].as_u64().unwrap_or(0), v)).filter(|h| h.0 > 0).collect();
    hit.sort_by_key(|h| std::cmp::Reverse((h.0, h.1)));
    hit.truncate(8);
    hit.iter().map(|(_, t, v)| format!("{}\nOwner: {}\nOptimus: {}", crate::schedule::when(*t), v["asked"].as_str().unwrap_or(""), clip(v["answer"].as_str().unwrap_or(""), 600))).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secrets_are_recognised() {
        for t in ["my password is hunter2", "the wifi passcode is 1234", "card 4111 1111 1111 1111", "token ghp_a8d7f6a8d7f6a8d7f6a8d7f6", "my pin code is 0000"] {
            assert!(secret(t), "{t}");
        }
        for t in ["I live in Kolkata", "My flight is on 12 March 2027 at 10:45", "I prefer short answers", "Read https://example.com/a-long-address-with-1-number first"] {
            assert!(!secret(t), "{t}");
        }
    }
    #[test]
    fn the_best_match_comes_first() {
        let q = words("coffee order");
        assert!(score(&q, "My usual coffee order is a flat white") > score(&q, "I drink coffee at nine"));
        assert_eq!(score(&q, "I live in Kolkata"), 0);
    }
}
