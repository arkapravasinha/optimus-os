//! Common commands understood on the device: no model, no network, no waiting.
//! Anything that is not a complete, certain match goes to the model instead.
use serde_json::{json, Value};

fn num(w: &str) -> Option<u64> {
    const W: &[(&str, u64)] = &[("zero", 0), ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8), ("nine", 9),
        ("ten", 10), ("fifteen", 15), ("twenty", 20), ("thirty", 30), ("forty", 40), ("fifty", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90), ("hundred", 100)];
    w.trim_end_matches('%').parse().ok().or_else(|| W.iter().find(|x| x.0 == w).map(|x| x.1))
}

pub fn parse(text: &str) -> Option<(&'static str, Value)> {
    let low = text.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
    let mut w: Vec<&str> = low.split_whitespace().filter(|w| !matches!(*w, "please" | "the" | "my" | "a" | "to" | "percent")).collect();
    for lead in ["hey", "optimus", "set", "turn", "put", "can", "you"] {
        if w.first() == Some(&lead) && w.len() > 1 {
            w.remove(0);
        }
    }
    let au = |t: &str, k: &str, v: Value| Some(("audio_set", json!({"target": t, k: v})));
    match w.as_slice() {
        ["lock"] | ["lock", "screen" | "up"] => Some(("lock_screen", json!({}))),
        ["undo"] | ["undo", "that" | "it"] => Some(("undo", json!({}))),
        ["volume" | "sound", n] if num(n).is_some_and(|n| n <= 100) => au("speaker", "percent", json!(num(n))),
        ["mic" | "microphone", "volume" | "level", n] if num(n).is_some_and(|n| n <= 100) => au("mic", "percent", json!(num(n))),
        ["mute"] | ["mute", "sound" | "speaker"] | ["sound", "off"] => au("speaker", "muted", json!(true)),
        ["unmute"] | ["unmute", "sound" | "speaker"] | ["sound", "on"] => au("speaker", "muted", json!(false)),
        ["mute", "mic" | "microphone"] | ["mic" | "microphone", "off"] | ["off", "mic" | "microphone"] => au("mic", "muted", json!(true)),
        ["unmute", "mic" | "microphone"] | ["mic" | "microphone", "on"] | ["on", "mic" | "microphone"] => au("mic", "muted", json!(false)),
        ["wifi" | "wi-fi", s @ ("on" | "off")] | [s @ ("on" | "off"), "wifi" | "wi-fi"] => Some(("wifi_power", json!({"on": *s == "on"}))),
        ["bluetooth", s @ ("on" | "off")] | [s @ ("on" | "off"), "bluetooth"] => Some(("bluetooth", json!({"action": s}))),
        [a @ ("play" | "pause" | "next" | "previous")] | [a @ ("play" | "pause" | "next" | "previous"), "music" | "song" | "track" | "spotify"] => Some(("media", json!({"action": a}))),
        ["skip"] | ["skip", "song" | "this" | "track"] => Some(("media", json!({"action": "next"}))),
        ["resume"] | ["resume", "music"] => Some(("media", json!({"action": "play"}))),
        ["stop", "music" | "song"] => Some(("media", json!({"action": "stop"}))),
        ["timer", n, u] | ["timer", "for", n, u] | ["start" | "set", "timer", "for", n, u] | [n, u, "timer"] => {
            let k = match u.trim_end_matches('s') { "second" | "sec" => 1, "minute" | "min" => 60, "hour" => 3600, _ => return None };
            num(n).filter(|n| *n > 0).map(|n| ("timer_set", json!({"seconds": n * k})))
        }
        ["timers"] | ["show", "timers"] => Some(("timers_list", json!({}))),
        ["time"] | ["what", "time", "is", "it"] | ["what", "is", "time"] | ["what's", "time"] | ["date"] | ["what", "is", "date"] => Some(("clock", json!({}))),
        ["status"] | ["system", "status"] | ["how", "are", "doing"] => Some(("system_status", json!({}))),
        ["open" | "go", site] if site.contains('.') && !site.contains("..") && url::Url::parse(&format!("https://{site}")).is_ok() => Some(("browser_open", json!({"url": site}))),
        ["close", "browser"] => Some(("browser_close", json!({}))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everyday_commands_match() {
        for (t, tool) in [("Volume 40", "audio_set"), ("set the volume to forty percent", "audio_set"), ("Turn off my mic.", "audio_set"), ("mute the microphone", "audio_set"),
            ("wifi off", "wifi_power"), ("set a timer for ten minutes", "timer_set"), ("open wikipedia.org", "browser_open"), ("undo that", "undo"), ("What time is it?", "clock"), ("hey optimus next song", "media")] {
            assert_eq!(parse(t).map(|x| x.0), Some(tool), "{t}");
        }
        assert_eq!(parse("timer 5 minutes").unwrap().1["seconds"], 300);
        assert_eq!(parse("set a timer for 2 hours").unwrap().1["seconds"], 7200);
        assert_eq!(parse("30 seconds timer").unwrap().1["seconds"], 30);
        for (t, tool, args) in [
            ("mute", "audio_set", json!({"target": "speaker", "muted": true})), ("sound on", "audio_set", json!({"target": "speaker", "muted": false})),
            ("unmute my mic", "audio_set", json!({"target": "mic", "muted": false})), ("mic level 70", "audio_set", json!({"target": "mic", "percent": 70})),
            ("turn bluetooth off", "bluetooth", json!({"action": "off"})), ("wifi on", "wifi_power", json!({"on": true})),
            ("skip this", "media", json!({"action": "next"})), ("resume music", "media", json!({"action": "play"})), ("stop the music", "media", json!({"action": "stop"})),
            ("lock the screen", "lock_screen", json!({})), ("show timers", "timers_list", json!({})), ("system status", "system_status", json!({})), ("close the browser", "browser_close", json!({})),
        ] {
            assert_eq!(parse(t), Some((tool, args)), "{t}");
        }
        assert_eq!(parse("mute mic").unwrap().1, json!({"target": "mic", "muted": true}));
    }
    #[test]
    fn anything_uncertain_goes_to_the_model() {
        for t in ["volume 400", "turn off wifi when I leave", "do not mute the mic", "open my notes and read them", "timer", "", "undo the last three things", "play some jazz", "stop"] {
            assert!(parse(t).is_none(), "{t}");
        }
    }
}
