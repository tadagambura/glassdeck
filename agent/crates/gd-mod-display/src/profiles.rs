//! Saved monitor layouts: named arrangements kept on the PC, so every deck
//! sees the same ones. Switching to one goes through the same trial as a
//! hand-made arrangement (temporary, back by itself unless kept).
//!
//! A layout remembers which monitors it was made for, not just their sockets:
//! one that moved to another port is found again, and a different monitor on
//! the old port isn't mistaken for it.

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::layout::{self, ReqLogical, ReqMonitor, State};

pub const MAX_PROFILES: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedMonitor {
    pub connector: String,
    pub vendor: String,
    pub product: String,
    pub serial: String,
    /// What people call it, for "… isn't connected".
    pub name: String,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLogical {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub transform: u32,
    pub primary: bool,
    pub monitors: Vec<SavedMonitor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub logical: Vec<SavedLogical>,
}

impl Profile {
    /// The real screens as they are now, without any Extra Display.
    pub fn capture(name: String, st: &State) -> Self {
        let logical = layout::from_origin(layout::current_layout(st))
            .into_iter()
            .map(|(x, y, scale, transform, primary, mons)| SavedLogical {
                x,
                y,
                scale,
                transform,
                primary,
                monitors: mons
                    .into_iter()
                    .filter_map(|(connector, mode)| {
                        let m = st.1.iter().find(|m| m.0.0 == connector)?;
                        let (_, vendor, product, serial) = m.0.clone();
                        Some(SavedMonitor { connector, vendor, product, serial, name: layout::monitor_name(m), mode })
                    })
                    .collect(),
            })
            .collect();
        Self { name, logical }
    }

    /// This layout for the monitors connected now, or the names of those that aren't.
    pub fn resolve(&self, st: &State) -> Result<Vec<ReqLogical>, Vec<String>> {
        let saved: Vec<&SavedMonitor> = self.logical.iter().flat_map(|l| &l.monitors).collect();
        let is = |m: &SavedMonitor, id: &(String, String, String, String)| {
            (&m.vendor, &m.product, &m.serial) == (&id.1, &id.2, &id.3)
        };
        // first those still on their own port, so two of the same model keep their places
        let mut at: Vec<Option<String>> = saved
            .iter()
            .map(|m| st.1.iter().find(|c| c.0.0 == m.connector && is(m, &c.0)).map(|c| c.0.0.clone()))
            .collect();
        let mut used: HashSet<String> = at.iter().flatten().cloned().collect();
        for (m, slot) in saved.iter().zip(&mut at).filter(|(_, s)| s.is_none()) {
            *slot = st.1.iter().find(|c| is(m, &c.0) && !used.contains(&c.0.0)).map(|c| c.0.0.clone());
            used.extend(slot.clone());
        }
        let missing: Vec<String> =
            saved.iter().zip(&at).filter(|(_, s)| s.is_none()).map(|(m, _)| m.name.clone()).collect();
        if !missing.is_empty() {
            return Err(missing);
        }
        let mut at = at.into_iter().flatten();
        Ok(self
            .logical
            .iter()
            .map(|l| ReqLogical {
                x: l.x,
                y: l.y,
                scale: l.scale,
                transform: l.transform,
                primary: l.primary,
                monitors: l
                    .monitors
                    .iter()
                    .zip(&mut at)
                    .map(|(m, connector)| ReqMonitor { connector, mode: m.mode.clone() })
                    .collect(),
            })
            .collect())
    }
}

/// A name a person typed: 1–40 characters, no control characters, trimmed.
pub fn clean_name(n: &str) -> Option<String> {
    let n = n.trim();
    (!n.is_empty() && n.chars().count() <= 40 && !n.chars().any(char::is_control)).then(|| n.to_string())
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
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
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        Some(data.join("glassdeck/display-profiles.json"))
    }

    /// No file yet is no layouts. A file that can't be read is an error, so
    /// the next save doesn't write over it.
    pub fn load(&self) -> Result<Vec<Profile>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("Can't read the saved layouts ({}): {e}", self.path.display())),
        };
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("The saved layouts file is damaged ({}): {e}", self.path.display()))
    }

    fn write(&self, all: &[Profile]) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("Can't save the layouts: {e}");
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, body).map_err(failed)?;
        std::fs::rename(&tmp, &self.path).map_err(failed)
    }

    /// Saves a layout, replacing one of the same name.
    pub fn save(&self, p: Profile) -> Result<(), String> {
        let mut all = self.load()?;
        if let Some(old) = all.iter_mut().find(|o| same_name(&o.name, &p.name)) {
            *old = p;
        } else if all.len() >= MAX_PROFILES {
            return Err(format!("There are already {MAX_PROFILES} saved layouts. Delete one first."));
        } else {
            all.push(p);
        }
        self.write(&all)
    }

    /// False if there's none by that name.
    pub fn delete(&self, name: &str) -> Result<bool, String> {
        let mut all = self.load()?;
        let n = all.len();
        all.retain(|p| !same_name(&p.name, name));
        if all.len() == n {
            return Ok(false);
        }
        self.write(&all).map(|()| true)
    }

    pub fn get(&self, name: &str) -> Result<Option<Profile>, String> {
        Ok(self.load()?.into_iter().find(|p| same_name(&p.name, name)))
    }
}
