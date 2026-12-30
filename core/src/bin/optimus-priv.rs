//! The only part of Optimus that runs as root. It offers a short fixed list of operations
//! and checks every argument. It never runs a command line it was given.
use std::process::{exit, Command};

fn package(n: &str) -> bool {
    n.len() >= 2 && n.len() < 100 && n.as_bytes()[0].is_ascii_alphanumeric() && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+-.".contains(&b))
        // A trailing + or - tells apt to install or remove, and would turn one operation into the other.
        && !n.ends_with('-') && !n.ends_with('+')
}
fn zone(z: &str) -> bool {
    !z.is_empty() && !z.starts_with(['/', '-', '.']) && !z.contains("..") && z.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
        && std::path::Path::new("/usr/share/zoneinfo").join(z).is_file()
}
/// Software Optimus itself depends on cannot be removed through it.
const KEEP: &[&str] = &["sudo", "apt", "dpkg", "systemd", "openssh-server", "network-manager", "labwc", "wayvnc", "bubblewrap", "chromium", "libc6", "bash", "coreutils", "pipewire", "wireplumber", "polkitd", "swaylock", "swayidle", "espeak-ng", "pocketsphinx", "at-spi2-core", "grim", "wtype", "wlrctl", "mako-notifier", "fonts-manrope"];
/// Names of everything that would go away, from a trial run that changes nothing.
fn lost(n: &str) -> Vec<String> {
    let o = Command::new("/usr/bin/apt-get").args(["-s", "remove", "--", n]).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("LC_ALL", "C.UTF-8").output();
    removed(&o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default())
}
/// Whether installing something would bring a part with this in its name, or whether it uses one that is there.
fn needs(n: &str, part: &str) -> bool {
    let o = Command::new("/usr/bin/apt-cache").args(["depends", "--recurse", "--no-recommends", "--no-suggests", "--no-conflicts", "--no-breaks", "--no-replaces", "--no-enhances", "--", n]).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("LC_ALL", "C.UTF-8").output();
    o.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| !l.starts_with([' ', '|']) && l.contains(part)))
}
fn removed(t: &str) -> Vec<String> {
    t.lines().filter_map(|l| l.strip_prefix("Remv ")?.split_whitespace().next().map(String::from)).collect()
}

fn sh(prog: &str, args: &[&str]) {
    let ok = Command::new(prog).args(args).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("DEBIAN_FRONTEND", "noninteractive").env("LC_ALL", "C.UTF-8").status().is_ok_and(|s| s.success());
    if !ok {
        eprintln!("{prog} failed");
        exit(1);
    }
}
const APT: &[&str] = &["-y", "-q", "-o", "Dpkg::Options::=--force-confold", "-o", "DPkg::Lock::Timeout=120"];
fn apt(rest: &[&str]) {
    sh("/usr/bin/apt-get", &[APT, rest].concat());
}

/// The account that called sudo. Never the administrator or a service.
fn caller() -> Option<String> {
    let id: u32 = std::env::var("SUDO_UID").ok()?.parse().ok()?;
    (1000..60000).contains(&id).then(|| std::env::var("SUDO_USER").ok()).flatten().filter(|u| !u.is_empty() && !u.starts_with('-') && u.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
}
/// The present and the new password, one per line.
fn passwords(t: &str) -> Option<(&str, &str)> {
    let mut l = t.strip_suffix('\n').unwrap_or(t).split('\n');
    let (old, new) = (l.next()?, l.next()?);
    (l.next().is_none() && (8..=200).contains(&new.len()) && !t.chars().any(|c| c.is_control() && c != '\n')).then_some((old, new))
}
fn feed(prog: &str, args: &[&str], input: &[u8]) -> bool {
    use std::io::Write;
    let c = Command::new(prog).args(args).env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").stdin(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
    c.is_ok_and(|mut c| c.stdin.take().is_some_and(|mut i| i.write_all(input).is_ok()) & c.wait().is_ok_and(|s| s.success()))
}
fn password() -> Result<(), &'static str> {
    use std::io::Read;
    let user = caller().ok_or("That operation is not allowed.")?;
    let mut t = String::new();
    std::io::stdin().take(4096).read_to_string(&mut t).map_err(|_| "This password cannot be used.")?;
    let (old, new) = passwords(&t).ok_or("This password cannot be used.")?;
    let now = Command::new("/usr/bin/passwd").args(["-S", &user]).env_clear().output().map_err(|_| "The account could not be read.")?;
    let now = String::from_utf8_lossy(&now.stdout).split_whitespace().nth(1).map(String::from).ok_or("The account could not be read.")?;
    // Only an account without a password can get one for nothing.
    if !["NP", "L"].contains(&now.as_str()) && !feed("/usr/sbin/unix_chkpwd", &[&user, "nonull"], format!("{old}\0").as_bytes()) {
        std::thread::sleep(std::time::Duration::from_secs(2));
        return Err("The current password is not right.");
    }
    feed("/usr/sbin/chpasswd", &[], format!("{user}:{new}\n").as_bytes()).then_some(()).ok_or("The password could not be saved.")
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.iter().map(|s| s.as_str()).collect::<Vec<_>>().as_slice() {
        ["install", n] if package(n) => {
            apt(&["update"]);
            let mut all = vec!["install", "--no-install-recommends", "--no-remove", "--", n];
            if n.starts_with("libreoffice-") {
                // Without this part it draws its own plain windows, which cannot be read by name.
                all.push("libreoffice-gtk3");
            }
            if needs(n, "jre") {
                // Java apps describe their buttons only through this.
                all.push("libatk-wrapper-java-jni");
            }
            apt(&all);
        }
        ["remove", n] if package(n) && !KEEP.contains(n) => {
            // Removing a shared part can take the system down with it.
            if let Some(k) = lost(n).iter().find(|p| KEEP.contains(&p.as_str())) {
                eprintln!("{n} stays, because the system needs it for {k}.");
                exit(2);
            }
            apt(&["remove", "--", n]);
        }
        ["update"] => {
            apt(&["update"]);
            apt(&["upgrade"]);
        }
        ["timezone", z] if zone(z) => sh("/usr/bin/timedatectl", &["set-timezone", z]),
        ["password"] => {
            if let Err(e) = password() {
                eprintln!("{e}");
                exit(2);
            }
        }
        ["power", "restart"] => sh("/usr/bin/systemctl", &["reboot"]),
        ["power", "shutdown"] => sh("/usr/bin/systemctl", &["poweroff"]),
        _ => {
            eprintln!("That operation is not allowed.");
            exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_trial_run_names_what_would_go() {
        assert_eq!(removed("Reading\nRemv labwc [0.8]\nRemv foo:arm64 [1]\nInst x\n"), ["labwc", "foo:arm64"]);
    }
    #[test]
    fn a_password_cannot_carry_a_second_account() {
        assert_eq!(passwords("old\nlong enough: x\n"), Some(("old", "long enough: x")));
        assert_eq!(passwords("\n12345678"), Some(("", "12345678")));
        for b in ["", "12345678", "\nshort\n", "\n12345678\nroot:12345678\n", "\n1234\r5678\n", "\n12345678\0\n"] {
            assert_eq!(passwords(b), None, "{b:?}");
        }
    }
    #[test]
    fn package_names_cannot_carry_options_or_paths() {
        assert!(package("vlc") && package("libstdc++6") && package("python3.13"));
        for b in ["", "-o", "--allow-downgrades", "a b", "vlc;id", "./x.deb", "/tmp/x.deb", "sudo-", "vlc+", "VLC", "$(id)"] {
            assert!(!package(b), "{b}");
        }
        assert!(!zone("../../etc/passwd") && !zone("-h") && !zone(""));
    }
}
