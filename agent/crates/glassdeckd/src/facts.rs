//! What kind of machine and desktop the agent is running on.

use gd_core::{DesktopFacts, HostFacts};

fn os_release() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches('"').to_string())
}

pub fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "linux".into())
}

/// Desktop kind from `XDG_CURRENT_DESKTOP` (e.g. "ubuntu:GNOME").
pub fn desktop_kind(current: &str, has_display: bool) -> &'static str {
    let c = current.to_ascii_lowercase();
    if c.split(':').any(|p| p == "gnome") {
        "gnome"
    } else if c.split(':').any(|p| p == "kde") {
        "kde"
    } else if c.split(':').any(|p| p == "sway") {
        "sway"
    } else if has_display {
        "other"
    } else {
        "none"
    }
}

async fn gnome_version(bus: Option<&zbus::Connection>) -> Option<String> {
    let bus = bus?;
    let p = zbus::Proxy::new(bus, "org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell").await.ok()?;
    p.get_property::<String>("ShellVersion").await.ok()
}

pub async fn detect(name: &str, session_bus: Option<&zbus::Connection>) -> HostFacts {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let wayland = !env("WAYLAND_DISPLAY").is_empty();
    let x11 = !env("DISPLAY").is_empty();
    let server = match env("XDG_SESSION_TYPE").as_str() {
        "wayland" => "wayland",
        "x11" => "x11",
        _ if wayland => "wayland",
        _ if x11 => "x11",
        _ => "none",
    };
    let kind = desktop_kind(&env("XDG_CURRENT_DESKTOP"), wayland || x11);
    let version = if kind == "gnome" { gnome_version(session_bus).await } else { None };
    HostFacts {
        os: "linux".into(),
        os_version: os_release(),
        hostname: if name.is_empty() { hostname() } else { name.to_string() },
        desktop: DesktopFacts { kind: kind.into(), version, server: server.into() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_kinds() {
        assert_eq!(desktop_kind("ubuntu:GNOME", true), "gnome");
        assert_eq!(desktop_kind("KDE", true), "kde");
        assert_eq!(desktop_kind("sway", true), "sway");
        assert_eq!(desktop_kind("XFCE", true), "other");
        assert_eq!(desktop_kind("", false), "none");
    }
}
