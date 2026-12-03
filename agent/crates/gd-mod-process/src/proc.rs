//! Reading `/proc/<pid>`: pure functions over text, plus a directory walk.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// One process as `/proc` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub state: char,
    /// utime + stime, in clock ticks.
    pub cpu_ticks: u64,
    pub threads: u64,
    /// Field 22: when it started, in clock ticks after boot.
    pub start_ticks: u64,
    pub uid: u32,
    pub rss_pages: u64,
    pub has_cmdline: bool,
    pub cgroup: String,
}

/// `/proc/<pid>/stat`. The name sits in parentheses and may itself contain
/// spaces or ')', so the fields are counted from the last ')'.
pub fn stat(text: &str) -> Option<(String, char, u32, u64, u64, u64)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let name = text.get(open + 1..close)?.to_string();
    let f: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // f[0] is field 3 (state); field N is f[N - 3]
    let state = f.first()?.chars().next()?;
    let ppid = f.get(1)?.parse().ok()?;
    let utime: u64 = f.get(11)?.parse().ok()?;
    let stime: u64 = f.get(12)?.parse().ok()?;
    let threads = f.get(17)?.parse().ok()?;
    let start = f.get(19)?.parse().ok()?;
    Some((name, state, ppid, utime + stime, threads, start))
}

/// The real uid from `/proc/<pid>/status`.
pub fn uid(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:")?.split_whitespace().next()?.parse().ok())
}

/// `/etc/passwd`: uid → user name.
pub fn users(passwd: &str) -> BTreeMap<u32, String> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            Some((f.get(2)?.parse().ok()?, f.first()?.to_string()))
        })
        .collect()
}

/// The desktop app a process belongs to, from the systemd scope its launcher
/// put it in (`app-gnome-org.gnome.Nautilus-1234.scope`, `snap.firefox.firefox-<uuid>.scope`).
/// The result is the `.desktop` id without the suffix, so it matches `apps.list`.
pub fn app_id(cgroup: &str) -> Option<String> {
    let unit = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?.rsplit('/').next()?;
    let unit = unit.strip_suffix(".scope")?;
    if let Some(rest) = unit.strip_prefix("snap.") {
        // snap.<snap>.<app>-<uuid>
        let (snap, app) = rest.split_once('.')?;
        let app = match app.rsplit_once('-') {
            Some((a, tail)) if tail.len() == 12 && tail.chars().all(|c| c.is_ascii_hexdigit()) => {
                // the uuid is 8-4-4-4-12: drop all five parts
                a.rsplitn(5, '-').last().unwrap_or(a)
            }
            _ => app,
        };
        return Some(format!("{snap}_{app}"));
    }
    let rest = unit.strip_prefix("app-")?;
    let rest = ["gnome-", "flatpak-", "kde-"].iter().find_map(|p| rest.strip_prefix(p)).unwrap_or(rest);
    // drop a trailing -<number> (the launcher's instance id)
    let rest = match rest.rsplit_once('-') {
        Some((id, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => id,
        _ => rest,
    };
    let id = rest.replace("\\x2d", "-");
    (!id.is_empty()).then_some(id)
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// One process, or None if it ended while we were reading it.
pub fn read_proc(proc_dir: &Path, pid: u32) -> Option<Proc> {
    let dir = proc_dir.join(pid.to_string());
    let (name, state, ppid, cpu_ticks, threads, start_ticks) = stat(&read(&dir.join("stat"))?)?;
    let uid = uid(&read(&dir.join("status")).unwrap_or_default()).unwrap_or(u32::MAX);
    let rss_pages =
        read(&dir.join("statm")).and_then(|s| s.split_whitespace().nth(1).and_then(|x| x.parse().ok())).unwrap_or(0);
    let has_cmdline = read(&dir.join("cmdline")).is_some_and(|c| !c.is_empty());
    let cgroup = read(&dir.join("cgroup")).unwrap_or_default();
    Some(Proc { pid, ppid, name, state, cpu_ticks, threads, start_ticks, uid, rss_pages, has_cmdline, cgroup })
}

/// Every process under `proc_dir`.
pub fn all(proc_dir: &Path) -> Vec<Proc> {
    let mut out: Vec<Proc> = fs::read_dir(proc_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| read_proc(proc_dir, pid))
        .collect();
    out.sort_by_key(|p| p.pid);
    out
}

/// Total CPU time from the `cpu` line of `/proc/stat`, in clock ticks.
pub fn total_ticks(stat: &str) -> u64 {
    stat.lines()
        .find_map(|l| l.strip_prefix("cpu "))
        .map(|r| r.split_whitespace().take(8).filter_map(|x| x.parse::<u64>().ok()).sum())
        .unwrap_or(0)
}

/// Names that keep the session or the system running. `end` refuses them.
const PROTECTED: &[&str] = &[
    "systemd",
    "init",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-lau",
    "gnome-shell",
    "gnome-session-b",
    "gnome-session-c",
    "gnome-session-s",
    "gnome-session",
    "gdm",
    "gdm-session-wor",
    "gdm-wayland-ses",
    "gdm-x-session",
    "Xwayland",
    "Xorg",
    "kwin_wayland",
    "kwin_x11",
    "plasmashell",
    "sddm",
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "pulseaudio",
    "sshd",
    "polkitd",
    "NetworkManager",
    "wpa_supplicant",
    "tailscaled",
    "glassdeckd",
];

/// True for processes `end` must not touch: kernel threads, pid 1, other
/// users' processes, the agent itself, and the session and desktop core.
pub fn protected(p: &Proc, own_uid: u32, own_pid: u32) -> bool {
    p.pid <= 2
        || p.ppid == 2
        || (!p.has_cmdline && p.rss_pages == 0)
        || p.uid != own_uid
        || p.pid == own_pid
        || PROTECTED.contains(&p.name.as_str())
}
