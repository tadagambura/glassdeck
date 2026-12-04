//! Saved monitor layouts ("profiles"): named arrangements kept on the PC, so
//! every deck sees the same ones. Applying one goes through the same trial as
//! a hand-made arrangement (temporary, back by itself unless kept).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::{ApplyLogical, ReqLogical, ReqMonitor};

pub const MAX_PROFILES: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub logical: Vec<ReqLogical>,
}

impl Profile {
    /// The connectors this profile uses.
    pub fn connectors(&self) -> Vec<String> {
        let mut c: Vec<String> =
            self.logical.iter().flat_map(|l| l.monitors.iter().map(|m| m.connector.clone())).collect();
        c.sort();
        c
    }
}

/// A layout as GNOME has it, in the shape a profile keeps.
pub fn from_layout(l: &[ApplyLogical]) -> Vec<ReqLogical> {
    l.iter()
        .map(|&(x, y, scale, transform, primary, ref mons)| ReqLogical {
            x,
            y,
            scale,
            transform,
            primary,
            monitors: mons.iter().map(|(c, m)| ReqMonitor { connector: c.clone(), mode: m.clone() }).collect(),
        })
        .collect()
}

/// A name a person typed: 1–40 characters, no control characters, trimmed.
pub fn clean_name(n: &str) -> Option<String> {
    let n = n.trim();
    (!n.is_empty() && n.chars().count() <= 40 && !n.chars().any(char::is_control)).then(|| n.to_string())
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `$XDG_DATA_HOME/glassdeck/display-profiles.json` (or ~/.local/share/…).
    pub fn default_path() -> Option<PathBuf> {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))?;
        Some(data.join("glassdeck/display-profiles.json"))
    }

    pub fn load(&self) -> Vec<Profile> {
        std::fs::read(&self.path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write(&self, all: &[Profile]) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Can't save profiles: {e}"))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, body).map_err(|e| format!("Can't save profiles: {e}"))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("Can't save profiles: {e}"))
    }

    /// Saves (or replaces, same name) a profile.
    pub fn save(&self, p: Profile) -> Result<(), String> {
        let mut all = self.load();
        if let Some(old) = all.iter_mut().find(|o| o.name.eq_ignore_ascii_case(&p.name)) {
            *old = p;
        } else if all.len() >= MAX_PROFILES {
            return Err(format!("There are already {MAX_PROFILES} saved layouts. Delete one first."));
        } else {
            all.push(p);
        }
        self.write(&all)
    }

    pub fn delete(&self, name: &str) -> Result<bool, String> {
        let mut all = self.load();
        let n = all.len();
        all.retain(|p| !p.name.eq_ignore_ascii_case(name));
        if all.len() == n {
            return Ok(false);
        }
        self.write(&all).map(|()| true)
    }

    pub fn get(&self, name: &str) -> Option<Profile> {
        self.load().into_iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn tmp() -> Store {
        let d =
            std::env::temp_dir().join(format!("gd-profiles-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&d);
        Store::new(d.join("glassdeck/display-profiles.json"))
    }

    fn desk() -> Vec<ApplyLogical> {
        vec![
            (1920, 0, 1.0, 1, false, vec![("HDMI-1".into(), "1920x1080@60.000".into())]),
            (0, 394, 1.0, 0, true, vec![("DP-1".into(), "1920x1080@60.000".into())]),
        ]
    }

    #[test]
    fn saves_replaces_and_deletes_by_name() {
        let s = tmp();
        assert!(s.load().is_empty(), "no file yet: no profiles");
        let p = Profile { name: "Desk".into(), logical: from_layout(&desk()) };
        s.save(p.clone()).unwrap();
        assert_eq!(s.get("desk"), Some(p.clone()), "names match without case");
        assert_eq!(p.connectors(), vec!["DP-1", "HDMI-1"]);
        assert_eq!(p.logical[0].transform, 1, "portrait kept");
        let mut q = p.clone();
        q.logical[0].x = 0;
        s.save(Profile { name: "DESK".into(), ..q }).unwrap();
        assert_eq!(s.load().len(), 1, "same name replaces");
        assert!(s.delete("Desk").unwrap());
        assert!(!s.delete("Desk").unwrap());
        assert!(s.load().is_empty());
    }

    #[test]
    fn there_is_a_limit_and_names_are_checked() {
        let s = tmp();
        for i in 0..MAX_PROFILES {
            s.save(Profile { name: format!("p{i}"), logical: vec![] }).unwrap();
        }
        assert!(s.save(Profile { name: "one more".into(), logical: vec![] }).is_err());
        assert_eq!(clean_name("  Gaming  "), Some("Gaming".into()));
        assert_eq!(clean_name(""), None);
        assert_eq!(clean_name("a\nb"), None);
        assert_eq!(clean_name(&"x".repeat(41)), None);
    }
}
