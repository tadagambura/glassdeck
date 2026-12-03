//! Desktop entry files (freedesktop Desktop Entry Specification), and which
//! apps are running.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Desktop file id, e.g. "org.gnome.Nautilus.desktop" or "vendor-tool.desktop".
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub comment: Option<String>,
    pub categories: Vec<String>,
}

pub fn valid_id(id: &str) -> bool {
    let Some(stem) = id.strip_suffix(".desktop") else { return false };
    !stem.is_empty() && stem.len() <= 200 && stem.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The `[Desktop Entry]` group's unlocalized keys.
fn group(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
            continue;
        }
        if !inside || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if !k.contains('[') {
                out.entry(k.to_string()).or_insert_with(|| v.trim().to_string());
            }
        }
    }
    out
}

fn list(v: Option<&String>) -> Vec<String> {
    v.map(|s| s.split(';').filter(|x| !x.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

/// Whether the app grid would show this entry on these desktops.
pub fn parse(id: &str, path: &Path, text: &str, desktops: &[String]) -> Option<Entry> {
    let g = group(text);
    let yes = |k: &str| g.get(k).is_some_and(|v| v == "true");
    if g.get("Type").map(String::as_str) != Some("Application") || yes("NoDisplay") || yes("Hidden") {
        return None;
    }
    let only = list(g.get("OnlyShowIn"));
    if !only.is_empty() && !only.iter().any(|d| desktops.contains(d)) {
        return None;
    }
    if list(g.get("NotShowIn")).iter().any(|d| desktops.contains(d)) {
        return None;
    }
    let name = g.get("Name").filter(|n| !n.is_empty())?.chars().take(200).collect();
    Some(Entry {
        id: id.to_string(),
        path: path.to_path_buf(),
        name,
        comment: g.get("Comment").filter(|c| !c.is_empty()).cloned(),
        categories: list(g.get("Categories")),
    })
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for e in items {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        if path.is_dir() {
            walk(&path, &format!("{prefix}{name}-"), out);
        } else if name.ends_with(".desktop") {
            out.push((format!("{prefix}{name}"), path));
        }
    }
}

/// Every shown app. A desktop file id found in an earlier data dir hides the
/// same id in later ones, even if the earlier one is hidden (that's how a user
/// hides a system app). Sorted by name.
pub fn scan(data_dirs: &[PathBuf], desktops: &[String]) -> Vec<Entry> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for dir in data_dirs {
        let mut files = Vec::new();
        walk(&dir.join("applications"), "", &mut files);
        for (id, path) in files {
            if !valid_id(&id) || !seen.insert(id.clone()) {
                continue;
            }
            if let Some(e) = fs::read_to_string(&path).ok().and_then(|t| parse(&id, &path, &t, desktops)) {
                out.push(e);
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    out
}

/// Desktop file ids (without `.desktop`) that have a running process, from
/// the systemd scopes launchers put apps in.
pub fn running_ids(proc_dir: &Path) -> BTreeSet<String> {
    fs::read_dir(proc_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())))
        .filter_map(|e| fs::read_to_string(e.path().join("cgroup")).ok())
        .filter_map(|cg| gd_mod_process::proc::app_id(&cg))
        .collect()
}
