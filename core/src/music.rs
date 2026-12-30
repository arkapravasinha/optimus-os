//! The music player. The owner's own songs play through mpv, which runs only while something is playing.
//! Spotify is worked through its official service; its page in the browser makes the sound on this device.
use crate::agent::Hub;
use crate::util::{config_dir, data_dir, home, run, runtime_dir, write_atomic, Res};
use base64::Engine as _;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::Accessor;
use serde_json::{json, Value};
use sha2::Digest;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KINDS: &[&str] = &["mp3", "flac", "ogg", "opus", "oga", "m4a", "aac", "wav"];
/// Songs beyond this are left out, so a huge disk cannot fill the memory.
const MOST: usize = 10_000;
const PICTURE: usize = 4 << 20;
/// Spotify sends the owner back here after signing in. Open only while a sign-in is under way.
pub const BACK: &str = "127.0.0.1:8898";
const RIGHTS: &str = "user-read-playback-state user-modify-playback-state user-read-currently-playing playlist-read-private playlist-read-collaborative";

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Song {
    path: String,
    title: String,
    artist: String,
    album: String,
    kind: String,
    track: u32,
    secs: u64,
    changed: u64,
}
impl Song {
    fn row(&self) -> Value {
        json!({"id": self.path, "title": self.title, "artist": self.artist, "album": self.album, "secs": self.secs})
    }
}

struct Mpv {
    child: Child,
    pipe: BufReader<UnixStream>,
    n: u64,
}
impl Drop for Mpv {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Mpv {
    fn start() -> Res<Mpv> {
        let sock = runtime_dir().join("optimus-music.sock");
        let _ = std::fs::remove_file(&sock);
        let mut child = Command::new("mpv")
            .args(["--no-config", "--idle=yes", "--no-video", "--no-terminal", "--load-scripts=no", "--ytdl=no", "--access-references=no", "--audio-client-name=Optimus",
                "--gapless-audio=weak", "--demuxer-max-bytes=4MiB", "--demuxer-max-back-bytes=2MiB"])
            .arg(format!("--input-ipc-server={}", sock.display()))
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("The player did not start: {e}"))?;
        for _ in 0..150 {
            if let Ok(s) = UnixStream::connect(&sock) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(4)));
                return Ok(Mpv { child, pipe: BufReader::new(s), n: 0 });
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err("The player did not start.".into())
    }
    fn call(&mut self, cmd: Value) -> Res<Value> {
        self.n += 1;
        let gone = |_| "The player stopped.".to_string();
        self.pipe.get_mut().write_all(format!("{}\n", json!({"command": cmd, "request_id": self.n})).as_bytes()).map_err(gone)?;
        loop {
            let mut l = String::new();
            if self.pipe.read_line(&mut l).map_err(gone)? == 0 {
                return Err("The player stopped.".into());
            }
            let v: Value = serde_json::from_str(&l).unwrap_or_default();
            if v["request_id"] == self.n && v["event"].is_null() {
                return if v["error"] == "success" { Ok(v["data"].clone()) } else { Err(v["error"].as_str().unwrap_or("failed").into()) };
            }
        }
    }
    fn get(&mut self, k: &str) -> Value {
        self.call(json!(["get_property", k])).unwrap_or(Value::Null)
    }
    fn set(&mut self, k: &str, v: Value) -> Res<()> {
        self.call(json!(["set_property", k, v])).map(|_| ())
    }
}

struct Local {
    mpv: Mpv,
    queue: Vec<Song>,
}

pub struct Music {
    songs: Mutex<Vec<Song>>,
    local: Mutex<Option<Local>>,
    pub spotify: Spotify,
    /// Whether Spotify was used last, so "pause" reaches the right player.
    away: AtomicBool,
}

fn random<const N: usize>() -> Res<[u8; N]> {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
    Ok(b)
}
fn code(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}
fn folder() -> PathBuf {
    home().join("Music")
}
/// One line of plain words, however strange the song's own label is.
fn tidy(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

fn read_song(p: &Path, changed: u64) -> Song {
    let mut s = Song { path: p.display().to_string(), changed, ..Song::default() };
    if let Ok(f) = lofty::read_from_path(p) {
        s.secs = f.properties().duration().as_secs();
        if let Some(t) = f.primary_tag().or(f.first_tag()) {
            let g = |v: Option<std::borrow::Cow<str>>| tidy(&v.unwrap_or_default());
            (s.title, s.artist, s.album, s.kind, s.track) = (g(t.title()), g(t.artist()), g(t.album()), g(t.genre()), t.track().unwrap_or(0));
        }
    }
    // Without a label, the usual "Artist - Title" file name and folder say enough.
    if s.title.is_empty() {
        let name = tidy(&p.file_stem().unwrap_or_default().to_string_lossy().replace('_', " "));
        match name.split_once(" - ") {
            Some((a, t)) if s.artist.is_empty() && a.parse::<u32>().is_err() => (s.artist, s.title) = (a.into(), t.into()),
            Some((_, t)) => s.title = t.into(),
            None => s.title = name,
        }
    }
    s
}

/// Finds songs without following links, so nothing outside the Music folder is read.
fn scan(old: Vec<Song>) -> Vec<Song> {
    let mut known: std::collections::HashMap<String, Song> = old.into_iter().map(|s| (s.path.clone(), s)).collect();
    let (mut dirs, mut v) = (vec![(folder(), 0)], vec![]);
    while let Some((d, deep)) = dirs.pop() {
        for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let (Ok(t), p) = (f.file_type(), f.path()) else { continue };
            if f.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if t.is_dir() && deep < 8 {
                dirs.push((p, deep + 1));
            } else if t.is_file() && v.len() < MOST && p.extension().is_some_and(|e| KINDS.contains(&e.to_string_lossy().to_lowercase().as_str())) {
                let changed = f.metadata().ok().and_then(|m| m.modified().ok()).and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                v.push(known.remove(&p.display().to_string()).filter(|s| s.changed == changed).unwrap_or_else(|| read_song(&p, changed)));
            }
        }
    }
    v.sort_by_cached_key(|s| (s.artist.to_lowercase(), s.album.to_lowercase(), s.track, s.title.to_lowercase()));
    v
}

fn picture_kind(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xff, 0xd8, 0xff]) { Some("jpg") } else if b.starts_with(b"\x89PNG") { Some("png") } else { None }
}
/// Keeps one cover picture for the screen. The name changes with the picture.
fn keep_cover(b: &[u8]) -> Option<String> {
    let kind = picture_kind(b).filter(|_| b.len() <= PICTURE)?;
    let dir = runtime_dir().join("optimus-covers");
    let p = dir.join(format!("{}.{kind}", &code(&sha2::Sha256::digest(b))[..16]));
    if !p.exists() {
        let _ = std::fs::remove_dir_all(&dir);
        write_atomic(&p, b, 0o600).ok()?;
    }
    Some(p.display().to_string())
}
fn cover(s: &Song) -> Option<String> {
    let p = Path::new(&s.path);
    if let Some(c) = lofty::read_from_path(p).ok().and_then(|f| f.primary_tag().or(f.first_tag()).and_then(|t| t.pictures().first().and_then(|x| keep_cover(x.data())))) {
        return Some(c);
    }
    ["cover.jpg", "folder.jpg", "cover.png", "folder.png"].iter().map(|n| p.with_file_name(n))
        .find(|f| f.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= PICTURE as u64)).and_then(|f| keep_cover(&std::fs::read(f).ok()?))
}

impl Music {
    pub fn load(cfg: &crate::config::Music) -> Music {
        let songs = std::fs::read(data_dir().join("music.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Music { songs: Mutex::new(songs), local: Mutex::default(), spotify: Spotify::load(cfg), away: AtomicBool::new(false) }
    }
    /// Songs in which every word appears somewhere in the title, artist, album, kind or file name.
    pub fn find(&self, query: &str) -> Vec<Song> {
        let mut l = self.songs.lock().unwrap();
        let (n, stamp) = (l.len(), l.iter().map(|s| s.changed).fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b)));
        *l = scan(std::mem::take(&mut *l));
        if n != l.len() || stamp != l.iter().map(|s| s.changed).fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b)) {
            let _ = write_atomic(&data_dir().join("music.json"), &serde_json::to_vec(&*l).unwrap_or_default(), 0o600);
        }
        let q = query.to_lowercase();
        let words: Vec<&str> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !matches!(*w, "by" | "the" | "some" | "songs" | "song" | "music")).collect();
        l.iter().filter(|s| {
            let t = format!("{} {} {} {} {}", s.title, s.artist, s.album, s.kind, s.path.rsplit('/').next().unwrap_or("")).to_lowercase();
            words.iter().all(|w| t.contains(w))
        }).cloned().collect()
    }
    pub fn songs(&self, query: &str) -> Value {
        json!({"event": "songs", "items": self.find(query).iter().take(500).map(Song::row).collect::<Vec<_>>()})
    }
    fn play(&self, mut queue: Vec<Song>, start: usize, mix: bool) -> Res<()> {
        if mix {
            let mut r = u64::from_le_bytes(random::<8>()?);
            for i in (1..queue.len()).rev() {
                r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                queue.swap(i, (r >> 33) as usize % (i + 1));
            }
        }
        queue.truncate(500);
        let mut g = self.local.lock().unwrap();
        if g.is_none() {
            *g = Some(Local { mpv: Mpv::start()?, queue: vec![] });
        }
        let go = |l: &mut Local| -> Res<()> {
            l.mpv.call(json!(["stop"]))?;
            for s in &queue {
                l.mpv.call(json!(["loadfile", s.path, "append"]))?;
            }
            l.mpv.set("pause", json!(false))?;
            l.mpv.set("playlist-pos", json!(start))?;
            l.queue = queue;
            // "Playing" is only claimed once sound time moves.
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end {
                if l.mpv.get("time-pos").as_f64().is_some_and(|t| t > 0.0) {
                    return Ok(());
                }
                if l.mpv.get("idle-active") == true {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err("This could not be played. Check that a speaker is connected.".into())
        };
        let r = go(g.as_mut().unwrap());
        if r.is_err() {
            *g = None;
        }
        drop(g);
        r?;
        if self.away.swap(false, SeqCst) {
            let _ = self.spotify.call("PUT", "/me/player/pause", None);
        }
        Ok(())
    }
    /// Plays the owner's songs that match, or everything mixed when nothing is asked for.
    pub fn play_mine(&self, query: &str, mix: Option<bool>) -> Res<usize> {
        let v = self.find(query);
        if v.is_empty() {
            return Err(if query.is_empty() { "There are no songs in the Music folder yet.".into() } else { format!("None of the owner's songs match {query:?}.") });
        }
        let n = v.len();
        self.play(v, 0, mix.unwrap_or(query.is_empty()))?;
        Ok(n)
    }
    /// A song chosen on the screen, followed by the rest of the list it was in.
    pub fn pick(&self, id: &str, query: &str) -> Res<()> {
        let v = self.find(query);
        let i = v.iter().position(|s| s.path == id).ok_or("That song is no longer there.")?;
        let from = i.saturating_sub(100);
        self.play(v[from..].to_vec(), i - from, false)
    }
    pub fn play_spotify(&self, query: &str) -> Res<()> {
        self.spotify.play(query)?;
        self.took_over();
        Ok(())
    }
    pub fn pick_spotify(&self, uri: &str) -> Res<()> {
        self.spotify.start(uri)?;
        self.took_over();
        Ok(())
    }
    fn took_over(&self) {
        self.away.store(true, SeqCst);
        *self.local.lock().unwrap() = None;
    }
    /// Play, pause, next, previous, stop, for whichever player was used last.
    pub fn control(&self, action: &str) -> Res<String> {
        let mut g = self.local.lock().unwrap();
        if let Some(l) = g.as_mut() {
            match action {
                "stop" => {
                    *g = None;
                    return Ok("Stopped.".into());
                }
                "pause" => l.mpv.set("pause", json!(true))?,
                "play" => l.mpv.set("pause", json!(false))?,
                "next" => l.mpv.call(json!(["playlist-next", "weak"])).map(|_| ()).map_err(|_| "This is the last song.")?,
                _ if l.mpv.get("time-pos").as_f64().unwrap_or(0.0) > 4.0 || l.mpv.get("playlist-pos") == 0 => l.mpv.set("time-pos", json!(0))?,
                _ => l.mpv.call(json!(["playlist-prev", "weak"])).map(|_| ())?,
            }
            return Ok(if action == "pause" { "Paused." } else { "Playing." }.into());
        }
        drop(g);
        if self.away.load(SeqCst) {
            let (m, p) = match action { "play" => ("PUT", "/me/player/play"), "pause" | "stop" => ("PUT", "/me/player/pause"), "next" => ("POST", "/me/player/next"), _ => ("POST", "/me/player/previous") };
            self.spotify.call(m, p, None)?;
            self.spotify.stale();
            return Ok(if matches!(action, "pause" | "stop") { "Paused." } else { "Playing." }.into());
        }
        // Something else may be playing, such as a video in the browser.
        if run(&["playerctl", "status"], 5).is_ok() {
            run(&["playerctl", action], 5)?;
            std::thread::sleep(Duration::from_millis(200));
            return run(&["playerctl", "status"], 5);
        }
        match action {
            "play" => self.play_mine("", None).map(|n| format!("Playing {n} songs, mixed.")),
            _ => Err("Nothing is playing.".into()),
        }
    }
    pub fn seek(&self, to: u64) -> Res<()> {
        if let Some(l) = self.local.lock().unwrap().as_mut() {
            // Right after a change of song there is no position yet, and none for a moment while it jumps.
            let until = std::time::Instant::now() + Duration::from_secs(3);
            let mut sent = false;
            while !l.mpv.get("time-pos").as_f64().is_some_and(|t| sent && t + 1.0 >= to as f64) {
                if std::time::Instant::now() > until {
                    return Err("The player could not jump there.".into());
                }
                sent = sent || l.mpv.set("time-pos", json!(to)).is_ok();
                std::thread::sleep(Duration::from_millis(20));
            }
            return Ok(());
        }
        self.spotify.call("PUT", &format!("/me/player/seek?position_ms={}", to * 1000), None)?;
        self.spotify.stale();
        Ok(())
    }
    /// Turns the music down while Optimus listens or speaks.
    pub fn duck(&self, on: bool) {
        if let Ok(mut g) = self.local.try_lock() {
            if let Some(l) = g.as_mut() {
                let _ = l.mpv.set("volume", json!(if on { 25 } else { 100 }));
            }
        }
    }
    /// True while the browser is making the sound, so it is not closed for being idle.
    pub fn needs_browser(&self) -> bool {
        self.spotify.here.load(SeqCst) && self.spotify.now.lock().unwrap().1["playing"] == true
    }
    /// What is playing. `look` also asks Spotify, for when its page is open on the screen.
    pub fn status(&self, look: bool) -> Value {
        let mut g = self.local.lock().unwrap();
        let mut o = json!({"source": "", "playing": false});
        if let Some(l) = g.as_mut() {
            let i = l.mpv.get("playlist-pos").as_i64().unwrap_or(-1);
            match l.queue.get(i.max(0) as usize).filter(|_| i >= 0 && l.mpv.get("idle-active") != true).cloned() {
                Some(s) => {
                    let at = l.mpv.get("time-pos").as_f64().unwrap_or(0.0) as u64;
                    let secs = l.mpv.get("duration").as_f64().map_or(s.secs, |d| d as u64);
                    o = json!({"source": "mine", "playing": l.mpv.get("pause") == false, "id": s.path, "title": s.title, "artist": s.artist, "album": s.album, "at": at, "secs": secs, "number": i + 1, "of": l.queue.len(), "cover": self.cover_of(&s)});
                }
                // Finished, or the player is gone: its memory is given back.
                None => *g = None,
            }
        }
        drop(g);
        if o["source"] == "" && self.spotify.connected() && (look || self.away.load(SeqCst)) {
            let s = self.spotify.now();
            if s["title"].is_string() {
                if s["playing"] == true {
                    self.away.store(true, SeqCst);
                }
                o = s;
            }
        }
        o["event"] = json!("music");
        o["spotify"] = self.spotify.about();
        o
    }
    fn cover_of(&self, s: &Song) -> Value {
        static LAST: Mutex<(String, Value)> = Mutex::new((String::new(), Value::Null));
        let mut l = LAST.lock().unwrap();
        if l.0 != s.path {
            *l = (s.path.clone(), json!(cover(s)));
        }
        l.1.clone()
    }
}

#[derive(Default)]
struct Pass {
    client: String,
    refresh: String,
    token: String,
    until: Option<Instant>,
}
pub struct Spotify {
    api: String,
    accounts: String,
    pass: Mutex<Pass>,
    http: ureq::Agent,
    /// When it was last asked, and the answer.
    now: Mutex<(Option<Instant>, Value)>,
    note: Mutex<String>,
    turn: AtomicU64,
    waiting: AtomicBool,
    here: AtomicBool,
}
fn file() -> PathBuf {
    config_dir().join("keys/spotify")
}
fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

impl Spotify {
    fn load(cfg: &crate::config::Music) -> Spotify {
        let v: Value = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let g = |k: &str| v[k].as_str().unwrap_or("").to_string();
        // Redirects are not followed: they could carry the pass to another site.
        let http = crate::net::agent(8, 20);
        Spotify { api: cfg.spotify_api.clone(), accounts: cfg.spotify_accounts.clone(), pass: Mutex::new(Pass { client: g("client"), refresh: g("refresh"), ..Pass::default() }), http,
            now: Mutex::default(), note: Mutex::default(), turn: AtomicU64::new(0), waiting: AtomicBool::new(false), here: AtomicBool::new(false) }
    }
    pub fn connected(&self) -> bool {
        !self.pass.lock().unwrap().refresh.is_empty()
    }
    fn about(&self) -> Value {
        json!({"connected": self.connected(), "client": self.pass.lock().unwrap().client, "waiting": self.waiting.load(SeqCst), "note": *self.note.lock().unwrap()})
    }
    fn stale(&self) {
        self.now.lock().unwrap().0 = None;
    }
    pub fn forget(&self) -> Res<()> {
        self.turn.fetch_add(1, SeqCst);
        let mut p = self.pass.lock().unwrap();
        *p = Pass { client: std::mem::take(&mut p.client), ..Pass::default() };
        write_atomic(&file(), json!({"client": p.client}).to_string().as_bytes(), 0o600)?;
        *self.now.lock().unwrap() = Default::default();
        Ok(())
    }
    /// Trades a code or the lasting pass for a short one.
    fn trade(&self, p: &mut Pass, form: &[(&str, &str)]) -> Res<()> {
        let r = self.http.post(&format!("{}/api/token", self.accounts)).send_form(form);
        let v: Value = match r {
            Ok(r) => serde_json::from_reader(r.into_reader().take(1 << 16)).map_err(|_| "Spotify gave an answer that makes no sense.")?,
            Err(ureq::Error::Status(400 | 401, _)) => {
                p.refresh.clear();
                return Err("Spotify needs you to sign in again. Open Music and press Connect.".into());
            }
            Err(ureq::Error::Status(c, _)) => return Err(format!("Spotify had a problem ({c}). Try again.")),
            Err(e) => return Err(crate::net::unsafe_link(&e).unwrap_or("Spotify cannot be reached.".into())),
        };
        p.token = v["access_token"].as_str().ok_or("Spotify gave no access.")?.into();
        p.until = Some(Instant::now() + Duration::from_secs(v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60)));
        if let Some(r) = v["refresh_token"].as_str() {
            p.refresh = r.into();
            write_atomic(&file(), json!({"client": p.client, "refresh": p.refresh}).to_string().as_bytes(), 0o600)?;
        }
        Ok(())
    }
    fn token(&self) -> Res<String> {
        let mut p = self.pass.lock().unwrap();
        if p.refresh.is_empty() {
            return Err("Spotify is not connected. The owner can connect it on the Music page.".into());
        }
        if p.token.is_empty() || p.until.is_none_or(|u| Instant::now() > u) {
            let (r, c) = (p.refresh.clone(), p.client.clone());
            self.trade(&mut p, &[("grant_type", "refresh_token"), ("refresh_token", &r), ("client_id", &c)])?;
        }
        Ok(p.token.clone())
    }
    pub fn call(&self, method: &str, path: &str, body: Option<Value>) -> Res<Value> {
        for again in [true, false] {
            let q = self.http.request(method, &format!("{}{path}", self.api)).set("authorization", &format!("Bearer {}", self.token()?));
            let r = match (&body, method) {
                (Some(b), _) => q.send_json(b),
                (None, "GET") => q.call(),
                (None, _) => q.send_string(""),
            };
            return match r {
                Ok(r) => {
                    let mut b = vec![];
                    r.into_reader().take(4 << 20).read_to_end(&mut b).map_err(|_| "Spotify stopped answering.")?;
                    Ok(serde_json::from_slice(&b).unwrap_or_default())
                }
                Err(ureq::Error::Status(401, _)) if again => {
                    self.pass.lock().unwrap().token.clear();
                    continue;
                }
                Err(ureq::Error::Status(c, r)) => {
                    let t = r.into_string().unwrap_or_default();
                    Err(match c {
                        403 if t.contains("PREMIUM") => "Spotify only allows this with a Premium account.".into(),
                        403 => "Spotify did not allow this. It needs a Premium account, and yours must be the one that made the app on Spotify's site.".into(),
                        404 if t.contains("NO_ACTIVE_DEVICE") => "Spotify is not open on any speaker, phone or computer. Press \"Play on this device\" on the Music page.".into(),
                        429 => "Spotify asks to wait a moment before trying again.".into(),
                        _ => format!("Spotify had a problem ({c})."),
                    })
                }
                Err(e) => Err(crate::net::unsafe_link(&e).unwrap_or("Spotify cannot be reached.".into())),
            };
        }
        Err("Spotify needs you to sign in again.".into())
    }
    fn now(&self) -> Value {
        let mut n = self.now.lock().unwrap();
        let wait = if n.1["playing"] == true { 4 } else { 12 };
        if n.0.is_none_or(|t| t.elapsed() > Duration::from_secs(wait)) {
            let r = self.call("GET", "/me/player", None);
            *self.note.lock().unwrap() = r.as_ref().err().cloned().unwrap_or_default();
            let v = r.unwrap_or_default();
            let (i, old) = (&v["item"], n.1.clone());
            let title = i["name"].as_str().map(tidy);
            let cover = if old["id"] == i["uri"] && !old["cover"].is_null() { old["cover"].clone() } else { self.fetch_cover(&i["album"]["images"]) };
            n.1 = json!({"source": "spotify", "playing": v["is_playing"] == true, "id": i["uri"], "title": title, "artist": names(&i["artists"]), "album": tidy(i["album"]["name"].as_str().unwrap_or("")),
                "at": v["progress_ms"].as_u64().unwrap_or(0) / 1000, "secs": i["duration_ms"].as_u64().unwrap_or(0) / 1000, "device": tidy(v["device"]["name"].as_str().unwrap_or("")), "cover": cover});
            n.0 = Some(Instant::now());
        }
        let mut v = n.1.clone();
        if v["playing"] == true {
            let at = v["at"].as_u64().unwrap_or(0) + n.0.map_or(0, |t| t.elapsed().as_secs());
            v["at"] = json!(at.min(v["secs"].as_u64().unwrap_or(at)));
        }
        v
    }
    fn fetch_cover(&self, images: &Value) -> Value {
        let l: Vec<&Value> = images.as_array().into_iter().flatten().collect();
        let Some(u) = l.iter().find(|i| i["width"].as_u64().is_some_and(|w| w <= 320)).or(l.first()).and_then(|i| i["url"].as_str()) else { return Value::Null };
        // Pictures come only from Spotify's own servers, and carry no pass.
        let ok = url::Url::parse(u).is_ok_and(|p| p.scheme() == "https" && p.host_str().is_some_and(|h| h.ends_with(".scdn.co") || h.ends_with(".spotifycdn.com"))) || (u.starts_with(&self.api) && self.api.starts_with("http://127.0.0.1:"));
        let mut b = vec![];
        if !ok || self.http.get(u).call().ok().and_then(|r| r.into_reader().take(PICTURE as u64).read_to_end(&mut b).ok()).is_none() {
            return Value::Null;
        }
        json!(keep_cover(&b))
    }
    /// Search results, or the owner's playlists when nothing is asked for.
    pub fn list(&self, query: &str) -> Res<Value> {
        let row = |v: &Value, kind: &str| json!({"id": v["uri"], "title": tidy(v["name"].as_str().unwrap_or("")), "album": tidy(v["album"]["name"].as_str().unwrap_or("")), "secs": v["duration_ms"].as_u64().unwrap_or(0) / 1000,
            "artist": match kind { "track" => names(&v["artists"]), "album" => format!("Album by {}", names(&v["artists"])), "artist" => "Artist".into(), _ => format!("Playlist by {}", tidy(v["owner"]["display_name"].as_str().unwrap_or("someone"))) }});
        let rows = |v: &Value, kind: &str| v["items"].as_array().into_iter().flatten().filter(|i| i["uri"].is_string()).map(|i| row(i, kind)).collect::<Vec<_>>();
        if query.trim().is_empty() {
            return Ok(json!(rows(&self.call("GET", "/me/playlists?limit=50", None)?, "playlist")));
        }
        let v = self.call("GET", &format!("/search?type=track,artist,album,playlist&limit=10&q={}", enc(query)), None)?;
        let mut o = rows(&v["tracks"], "track");
        for (k, kind) in [("artists", "artist"), ("albums", "album"), ("playlists", "playlist")] {
            o.extend(rows(&v[k], kind).into_iter().take(4));
        }
        Ok(json!(o))
    }
    fn start(&self, uri: &str) -> Res<()> {
        let p: Vec<&str> = uri.split(':').collect();
        let kind = match p[..] {
            ["spotify", k @ ("track" | "album" | "artist" | "playlist"), id] if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()) => k,
            _ => return Err("That is not something Spotify can play.".into()),
        };
        let body = if kind == "track" { json!({"uris": [uri]}) } else { json!({"context_uri": uri}) };
        self.call("PUT", "/me/player/play", Some(body))?;
        self.stale();
        Ok(())
    }
    fn play(&self, query: &str) -> Res<()> {
        if query.trim().is_empty() {
            self.call("PUT", "/me/player/play", None)?;
            self.stale();
            return Ok(());
        }
        let v = self.call("GET", &format!("/search?type=track,artist,album,playlist&limit=10&q={}", enc(query)), None)?;
        let q = query.to_lowercase();
        let named = |k: &str| v[k]["items"].as_array().into_iter().flatten().find(|i| i["name"].as_str().is_some_and(|n| n.to_lowercase() == q)).and_then(|i| i["uri"].as_str());
        // An artist, album or playlist with exactly this name beats a song that only mentions it.
        if let Some(u) = named("artists").or(named("albums")).or(named("playlists")) {
            return self.start(u);
        }
        let t: Vec<&str> = v["tracks"]["items"].as_array().into_iter().flatten().filter_map(|i| i["uri"].as_str()).collect();
        if t.is_empty() {
            return Err(format!("Spotify has nothing for {query:?}."));
        }
        self.call("PUT", "/me/player/play", Some(json!({"uris": t})))?;
        self.stale();
        Ok(())
    }
    pub fn devices(&self) -> Res<Value> {
        let v = self.call("GET", "/me/player/devices", None)?;
        Ok(json!(v["devices"].as_array().into_iter().flatten().filter(|d| d["id"].is_string() && d["is_restricted"] != true)
            .map(|d| json!({"id": d["id"], "name": tidy(d["name"].as_str().unwrap_or("")), "kind": d["type"], "active": d["is_active"] == true})).collect::<Vec<_>>()))
    }
    pub fn to_device(&self, id: &str) -> Res<()> {
        self.call("PUT", "/me/player", Some(json!({"device_ids": [id], "play": true})))?;
        self.stale();
        Ok(())
    }
    /// Opens Spotify's own page here and moves the music to it.
    pub fn play_here(&self, hub: &Arc<Hub>) -> Res<()> {
        self.token()?;
        let before: Vec<Value> = self.devices()?.as_array().cloned().unwrap_or_default();
        let web = |l: &[Value]| l.iter().find(|d| d["name"].as_str().is_some_and(|n| n.to_lowercase().contains("web player"))).cloned();
        let mut d = web(&before);
        if d.is_none() {
            hub.press("browser_open", &json!({"url": "https://open.spotify.com"}))?;
            let end = Instant::now() + Duration::from_secs(45);
            while d.is_none() && Instant::now() < end {
                std::thread::sleep(Duration::from_secs(2));
                d = web(self.devices()?.as_array().map_or(&[], |v| v));
            }
        }
        let d = d.ok_or("Spotify's page is open, but not ready to play. Sign in there, press play once, then try again.")?;
        self.to_device(d["id"].as_str().unwrap_or(""))?;
        self.here.store(true, SeqCst);
        Ok(())
    }
    /// The owner signs in on Spotify's own page. Optimus only gets a pass, never the password.
    pub fn connect(&self, hub: &Arc<Hub>, client: &str) -> Res<String> {
        let client = client.trim();
        if client.len() != 32 || !client.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("The Client ID is 32 letters and digits. Copy it from your app on Spotify's developer site.".into());
        }
        let turn = self.turn.fetch_add(1, SeqCst) + 1;
        let (secret, state) = (code(&random::<48>()?), code(&random::<18>()?));
        // An earlier attempt gives up its address within a moment.
        let l = (0..20).find_map(|_| TcpListener::bind(BACK).ok().or_else(|| {
            std::thread::sleep(Duration::from_millis(100));
            None
        })).ok_or("Another program uses the address Spotify answers to.")?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        crate::gate::open_for(Some(BACK));
        self.waiting.store(true, SeqCst);
        hub.changed("music");
        let back = format!("http://{BACK}/callback");
        let r = hub.press("browser_open", &json!({"url": format!("{}/authorize?response_type=code&client_id={client}&scope={}&code_challenge_method=S256&code_challenge={}&state={state}&redirect_uri={}",
            self.accounts, enc(RIGHTS), code(&sha2::Sha256::digest(secret.as_bytes())), enc(&back))})).and_then(|_| self.answer(&l, &state, turn));
        if self.turn.load(SeqCst) == turn {
            crate::gate::open_for(None);
            self.waiting.store(false, SeqCst);
        }
        let r = r.and_then(|c| {
            let mut p = Pass { client: client.into(), ..Pass::default() };
            self.trade(&mut p, &[("grant_type", "authorization_code"), ("code", &c), ("redirect_uri", &back), ("client_id", client), ("code_verifier", &secret)])
                .map_err(|_| "Spotify did not accept the sign-in. Check the Client ID and try again.")?;
            *self.pass.lock().unwrap() = p;
            self.stale();
            Ok("Spotify is connected.".into())
        });
        hub.changed("music");
        r
    }
    /// Waits for the browser to come back from Spotify with a code.
    fn answer(&self, l: &TcpListener, state: &str, turn: u64) -> Res<String> {
        let end = Instant::now() + Duration::from_secs(600);
        while Instant::now() < end {
            if self.turn.load(SeqCst) != turn {
                return Err("The sign-in was cancelled.".into());
            }
            let Ok((mut s, _)) = l.accept() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let _ = (s.set_nonblocking(false), s.set_read_timeout(Some(Duration::from_secs(2))));
            let mut line = String::new();
            let _ = BufReader::new((&s).take(8192)).read_line(&mut line);
            let u = line.strip_prefix("GET ").and_then(|r| r.split(' ').next()).and_then(|p| url::Url::parse(&format!("http://{BACK}{p}")).ok());
            let get = |k: &str| u.as_ref().and_then(|u| u.query_pairs().find(|q| q.0 == k).map(|q| q.1.into_owned()));
            // Any page could call this address, so only the answer to our own question counts.
            let ours = u.as_ref().is_some_and(|u| u.path() == "/callback") && get("state").as_deref() == Some(state);
            let (status, text) = if !ours { ("404 Not Found", "Nothing here.") } else if get("code").is_some() { ("200 OK", "Spotify is connected. You can close this page.") } else { ("200 OK", "Spotify was not connected.") };
            let page = format!("<!doctype html><meta charset=utf-8><title>Optimus</title><body style=\"font:18px sans-serif;padding:60px\">{text}");
            let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-type: text/html\r\ncontent-length: {}\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{page}", page.len()).as_bytes());
            if ours {
                return get("code").ok_or("Spotify was not connected, because access was turned down.".into());
            }
        }
        Err("The sign-in took too long. Try again.".into())
    }
    pub fn cancel(&self) {
        self.turn.fetch_add(1, SeqCst);
        crate::gate::open_for(None);
        self.waiting.store(false, SeqCst);
    }
}
fn names(v: &Value) -> String {
    tidy(&v.as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_become_one_plain_line() {
        assert_eq!(tidy("  Blue\n\n<b>ignore</b>\u{7} Night "), "Blue <b>ignore</b> Night");
        assert_eq!(tidy(&"x".repeat(500)).len(), 120);
    }
    #[test]
    fn only_pictures_are_kept_as_covers() {
        assert_eq!(picture_kind(b"\x89PNG\r\n"), Some("png"));
        assert_eq!(picture_kind(b"<svg onload=x>"), None);
    }
    #[test]
    fn file_names_say_who_and_what() {
        let s = read_song(Path::new("/nowhere/Nina Simone - Blue_Night.mp3"), 1);
        assert_eq!((s.artist.as_str(), s.title.as_str()), ("Nina Simone", "Blue Night"));
        assert_eq!(read_song(Path::new("/nowhere/07 - Rain.mp3"), 1).title, "Rain");
    }
}
