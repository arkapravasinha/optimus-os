use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Res<T> = Result<T, String>;

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
}
pub fn data_dir() -> PathBuf {
    home().join(".local/share/optimus")
}
pub fn config_dir() -> PathBuf {
    home().join(".config/optimus")
}
pub fn runtime_dir() -> PathBuf {
    std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| data_dir().join("run"))
}
pub fn socket_path() -> PathBuf {
    runtime_dir().join("optimus.sock")
}
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Runs a program without a shell. Arguments are never interpreted. Fails on a non-zero exit or timeout.
pub fn run(argv: &[&str], timeout_s: u64) -> Res<String> {
    run_with(argv, None, timeout_s)
}
/// The same, with something to read. Secrets go this way, because arguments show in the process list.
pub fn run_with(argv: &[&str], input: Option<&str>, timeout_s: u64) -> Res<String> {
    let mut child = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} is not available: {e}", argv[0]))?;
    if let (Some(t), Some(mut i)) = (input, child.stdin.take()) {
        use std::io::Write;
        let _ = i.write_all(t.as_bytes());
    }
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let drain = |r: &mut dyn Read| {
        let mut b = Vec::new();
        let _ = r.take(1 << 20).read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    };
    let out = std::thread::spawn(move || drain(&mut so));
    let err = std::thread::spawn(move || drain(&mut se));
    let end = Instant::now() + Duration::from_secs(timeout_s);
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} did not finish within {timeout_s}s", argv[0]));
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() {
        Ok(out.trim_end().to_string())
    } else {
        let m = if err.trim().is_empty() { out } else { err };
        Err(clip(m.trim(), 600))
    }
}

pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max).collect();
    t.push_str(" [cut]");
    t
}

/// Writes through a temporary file so a crash or full disk never leaves half a file behind.
pub fn write_atomic(path: &std::path::Path, data: &[u8], mode: u32) -> Res<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = path.parent().ok_or("no parent folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // Every write has its own name, because several files can be written in the same second.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = dir.join(format!(".optimus-tmp-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let go = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    go().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not write {}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("optimus-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn programs_get_arguments_as_they_are() {
        assert_eq!(run(&["printf", "%s", "$(id); `x` *"], 5).unwrap(), "$(id); `x` *");
        assert!(run(&["sh", "-c", "echo bad >&2; exit 3"], 5).unwrap_err().contains("bad"));
        assert_eq!(run_with(&["cat"], Some("a b\nc"), 5).unwrap(), "a b\nc");
        assert!(run(&["no-such-program"], 5).unwrap_err().contains("not available"));
    }
    #[test]
    fn slow_programs_are_ended() {
        let t = Instant::now();
        assert!(run(&["sleep", "20"], 1).unwrap_err().contains("did not finish"));
        assert!(t.elapsed() < Duration::from_secs(4));
    }
    #[test]
    fn a_flood_of_output_is_cut_and_does_not_hang() {
        assert!(run(&["sh", "-c", "head -c 3000000 /dev/zero | tr '\\0' a; true"], 10).map_or(true, |o| o.len() <= 1 << 20));
    }
    #[test]
    fn cutting_text_respects_letters() {
        assert_eq!(clip("h\u{e9}llo", 2), "h\u{e9} [cut]");
        assert_eq!(clip("ok", 2), "ok");
    }
    #[test]
    fn files_written_at_once_do_not_mix() {
        let d = tmp("mix");
        std::thread::scope(|s| {
            for i in 0..8 {
                let d = &d;
                s.spawn(move || for _ in 0..40 {
                    let (p, t) = (d.join(i.to_string()), i.to_string().repeat(5000));
                    write_atomic(&p, t.as_bytes(), 0o600).unwrap();
                    assert_eq!(std::fs::read_to_string(&p).unwrap(), t);
                });
            }
        });
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 8, "temporary files are left behind");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn private_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp("mode").join("k");
        write_atomic(&p, b"x", 0o600).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
}
