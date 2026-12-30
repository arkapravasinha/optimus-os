//! Command line for Optimus: ask, approve, stop, lock, review.
use optimus::util;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::os::unix::net::UnixStream;

const HELP: &str = "optimus <what you want>       ask for anything, for example: optimus mute the mic
optimus                       talk back and forth
optimus approvals             actions waiting for you
optimus approve|deny <id>     answer one
optimus approve <id> chat     also allow ordinary actions for the rest of that chat
optimus side <what>           ask in a separate chat
optimus chats                 chats and agents
optimus feed                  recent results
optimus schedules             tasks that run by themselves
optimus tasks                 running programs
optimus connect <name> <url>  connect a service, then: optimus key connector-<name>
optimus stop                  stop everything
optimus mode auto|ask|locked  act alone, ask before every change, or change nothing
optimus mode everything       ask nothing for an hour, not even before spending, sending or deleting
optimus lock                  lock the screen
optimus password              choose or change the password that opens it
optimus history               what was done, and who approved it
optimus key <name>            save an API key
optimus version               which version this is";

fn connect() -> Result<UnixStream, String> {
    UnixStream::connect(util::socket_path()).map_err(|_| "Optimus is not running. Start it with: systemctl --user start optimusd".into())
}
fn send(s: &mut UnixStream, v: Value) -> Result<(), String> {
    s.write_all(format!("{v}\n").as_bytes()).map_err(|e| e.to_string())
}
/// Outside text could carry terminal codes that fake an approval prompt, so they are stripped.
fn plain(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control() || *c == '\n').collect()
}
fn one(v: Value) -> Result<Value, String> {
    let mut s = connect()?;
    send(&mut s, v)?;
    let mut l = String::new();
    BufReader::new(s).read_line(&mut l).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&l).map_err(|_| "Optimus closed the connection.".to_string())?;
    if v["event"] == "error" { Err(plain(&v["text"])) } else { Ok(v) }
}

fn ask(text: &str, side: bool) -> Result<(), String> {
    let mut s = connect()?;
    let tty = std::io::stdin().is_terminal();
    send(&mut s, json!({"op": "watch"}))?;
    let mut r = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
    let mut l = String::new();
    r.read_line(&mut l).map_err(|e| e.to_string())?;
    send(&mut s, json!({"op": if side { "side" } else { "ask" }, "text": text}))?;
    let mut mine = if side { 0 } else { 1 };
    // At a terminal, words are shown as they arrive.
    let live = std::io::stdout().is_terminal();
    let mut shown = String::new();
    loop {
        l.clear();
        if r.read_line(&mut l).map_err(|e| e.to_string())? == 0 {
            return Err("Optimus closed the connection.".into());
        }
        let v: Value = serde_json::from_str(&l).unwrap_or_default();
        // Other chats and agents are working too; only this one is shown, plus every approval.
        let here = v["chat"].is_null() || v["chat"] == mine;
        match v["event"].as_str().unwrap_or("") {
            "opened" => mine = v["chat"].as_u64().unwrap_or(0),
            "delta" if here && live => {
                print!("{}", plain(&v["text"]));
                let _ = std::io::stdout().flush();
                shown += &plain(&v["text"]);
            }
            "step" | "note" if !here => {}
            "note" if !shown.is_empty() => {
                println!();
                shown.clear();
            }
            "step" if v["state"] == "running" => {}
            "step" => eprintln!("  {:8} {}", plain(&v["state"]), plain(&v["what"]).replace('\n', " ")),
            "note" => eprintln!("  {}", plain(&v["text"])),
            "alert" | "warning" => eprintln!("! {}", plain(&v["text"])),
            "approval" => {
                eprintln!("\nApproval needed: {}\nWhy: {}", plain(&v["what"]), plain(&v["why"]));
                if tty {
                    let chat = v["offer"] == true;
                    eprint!("Allow this? {} ", if chat { "[y = once, c = for this chat, N]" } else { "[y/N]" });
                    let mut a = String::new();
                    std::io::stdin().read_line(&mut a).map_err(|e| e.to_string())?;
                    send(&mut s, json!({"op": "answer", "id": v["id"], "yes": matches!(a.trim(), "y" | "Y" | "yes") || chat && matches!(a.trim(), "c" | "C"), "chat": chat && matches!(a.trim(), "c" | "C")}))?;
                } else {
                    eprintln!("Answer with: optimus approve {0}   or: optimus deny {0}", v["id"]);
                }
            }
            "ok" if v["op"].is_string() => {
                // The last words may still have been on their way, so the end is always printed in full.
                let all = plain(&v["text"]);
                println!("{}", all.strip_prefix(shown.as_str()).unwrap_or(&all));
                return Ok(());
            }
            "error" if v["op"].is_string() => return Err(plain(&v["text"])),
            _ => {}
        }
    }
}

/// The owner typed the address here, so this answers the approval it triggers.
fn connect_service(name: &str, url: &str) -> Result<String, String> {
    let mut s = connect()?;
    send(&mut s, json!({"op": "watch"}))?;
    send(&mut s, json!({"op": "do", "tool": "connector_add", "args": {"name": name, "url": url}}))?;
    for l in BufReader::new(s.try_clone().map_err(|e| e.to_string())?).lines() {
        let v: Value = serde_json::from_str(&l.map_err(|e| e.to_string())?).unwrap_or_default();
        match v["event"].as_str() {
            Some("approval") if v["tool"] == "connector_add" && v["chat"] == 0 && plain(&v["what"]).contains(url) => send(&mut s, json!({"op": "answer", "id": v["id"], "yes": true}))?,
            Some("ok") if v["op"] == "do" => return Ok(plain(&v["text"])),
            Some("error") if v["op"] == "do" => return Err(plain(&v["text"])),
            _ => {}
        }
    }
    Err("Optimus closed the connection.".into())
}

/// Reads one line without showing it.
fn hidden(ask: &str) -> Result<String, String> {
    let tty = std::io::stdin().is_terminal();
    let stty = |a: &str| { let _ = std::process::Command::new("stty").arg(a).status(); };
    if tty {
        eprint!("{ask}");
        stty("-echo");
    }
    let mut k = String::new();
    let r = std::io::stdin().read_line(&mut k);
    if tty {
        stty("echo");
        eprintln!();
    }
    r.map_err(|e| e.to_string())?;
    Ok(k.trim_end_matches(['\r', '\n']).to_string())
}
fn password() -> Result<String, String> {
    let old = if one(json!({"op": "state"}))?["lock"]["secured"] == true { hidden("Current password (it will not be shown): ")? } else { String::new() };
    let new = hidden("New password (it will not be shown): ")?;
    if hidden("The same again (it will not be shown): ")? != new {
        return Err("The two do not match. Nothing was changed.".into());
    }
    Ok(plain(&one(json!({"op": "password", "old": old, "new": new}))?["text"]))
}

fn save_key(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Give a simple name, for example: optimus key anthropic".into());
    }
    let k = hidden("Paste the API key (it will not be shown): ")?;
    if k.trim().is_empty() {
        return Err("No key was entered.".into());
    }
    util::write_atomic(&util::config_dir().join("keys").join(name), k.trim().as_bytes(), 0o600)?;
    println!("Key saved.");
    Ok(())
}

fn go() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let w: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
    match w.as_slice() {
        ["help" | "--help" | "-h"] => println!("{HELP}"),
        ["version" | "--version" | "-V"] => println!("Optimus OS {}", env!("CARGO_PKG_VERSION")),
        ["stop"] => println!("{}", plain(&one(json!({"op": "stop"}))?["text"])),
        ["screen-relay", listen, inner, file] => optimus::screen::relay(listen, inner, file)?,
        ["lock"] => println!("{}", plain(&one(json!({"op": "lock"}))?["text"])),
        ["password"] => println!("{}", password()?),
        ["mode", m] => println!("{}", plain(&one(json!({"op": "mode", "text": m}))?["text"])),
        ["mode"] => println!("{}", plain(&one(json!({"op": "state"}))?["mode"])),
        ["approvals"] => {
            let v = one(json!({"op": "state"}))?;
            let q = v["waiting"].as_array().cloned().unwrap_or_default();
            if q.is_empty() {
                println!("Nothing is waiting for you.");
            }
            for p in q {
                println!("{}  {}\n  Why: {}", p["id"], plain(&p["what"]), plain(&p["why"]));
            }
        }
        [d @ ("approve" | "deny"), id] => {
            let id: u64 = id.parse().map_err(|_| "Give the number shown by: optimus approvals")?;
            println!("{}", plain(&one(json!({"op": "answer", "id": id, "yes": *d == "approve"}))?["text"]));
        }
        ["approve", id, "chat"] => {
            let id: u64 = id.parse().map_err(|_| "Give the number shown by: optimus approvals")?;
            println!("{}", plain(&one(json!({"op": "answer", "id": id, "yes": true, "chat": true}))?["text"]));
        }
        ["history"] => {
            for e in one(json!({"op": "history", "count": 30}))?["items"].as_array().into_iter().flatten() {
                println!("{:7} by {:10} {:16} {}", if e["ok"] == true { "done" } else { "failed" }, plain(&e["approved_by"]), plain(&e["tool"]), util::clip(&plain(&e["result"]).replace('\n', " "), 100));
            }
        }
        ["tasks"] => {
            one(json!({"op": "tasks"}))?;
            std::thread::sleep(std::time::Duration::from_millis(500));
            let v = one(json!({"op": "tasks"}))?;
            println!("Processor {}%   memory {} of {} MB", v["cpu"], v["mem_used"], v["mem_total"]);
            for r in v["rows"].as_array().into_iter().flatten() {
                println!("{:26} {:>6}% {:>8} MB", plain(&r["name"]), r["cpu"].to_string(), r["mem"].to_string());
            }
        }
        ["chats" | "feed" | "schedules"] => {
            let v = one(json!({"op": "state"}))?;
            for c in v[w[0]].as_array().into_iter().flatten() {
                match w[0] {
                    "chats" => println!("{:4} {:9} {}{}", c["id"], plain(&c["kind"]), plain(&c["title"]), if c["busy"] == true { "  (working)" } else { "" }),
                    "feed" => println!("{}  {}\n  {}", plain(&c["when"]), plain(&c["title"]), plain(&c["text"]).replace('\n', "\n  ")),
                    _ => println!("{:3} {:24} {:16} {}", c["id"], plain(&c["title"]), plain(&c["cron"]), plain(&c["next"])),
                }
            }
        }
        ["connect", n, u] => println!("{}", connect_service(n, u)?),
        ["side", rest @ ..] if !rest.is_empty() => ask(&rest.join(" "), true)?,
        ["key", n] => save_key(n)?,
        [] => {
            for l in std::io::stdin().lock().lines() {
                let l = l.map_err(|e| e.to_string())?;
                if matches!(l.trim(), "exit" | "quit") {
                    break;
                }
                if !l.trim().is_empty() {
                    if let Err(e) = ask(&l, false) {
                        eprintln!("{e}");
                    }
                }
            }
        }
        w => ask(&w.join(" "), false)?,
    }
    Ok(())
}
fn main() {
    if let Err(e) = go() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
