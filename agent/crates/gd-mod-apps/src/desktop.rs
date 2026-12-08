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
    /// The Icon= value: a theme icon name or an absolute path.
    pub icon: Option<String>,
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
        icon: g.get("Icon").filter(|i| !i.is_empty()).cloned(),
    })
}

/// `above`: the real paths of `dir`'s parents. A link back to one of them would
/// list every app again for each turn of the loop, so it isn't followed.
fn walk(dir: &Path, prefix: &str, above: &[PathBuf], out: &mut Vec<(String, PathBuf)>) {
    let Ok(real) = fs::canonicalize(dir) else { return };
    if above.contains(&real) {
        return;
    }
    let above = [above, &[real]].concat();
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for e in items {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        if path.is_dir() {
            walk(&path, &format!("{prefix}{name}-"), &above, out);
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
        walk(&dir.join("applications"), "", &[], &mut files);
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

// ---------------------------------------------------------------- icons

/// The icon theme chain: `theme`, what its index.theme inherits (depth
/// first), then hicolor, the spec's fallback.
pub fn theme_chain(data_dirs: &[PathBuf], theme: Option<&str>) -> Vec<String> {
    fn visit(data_dirs: &[PathBuf], t: &str, out: &mut Vec<String>) {
        if out.iter().any(|x| x == t) || out.len() > 16 {
            return;
        }
        out.push(t.to_string());
        let inherits = data_dirs
            .iter()
            .find_map(|d| fs::read_to_string(d.join("icons").join(t).join("index.theme")).ok())
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Inherits=").map(str::to_string)))
            .unwrap_or_default();
        for parent in inherits.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            visit(data_dirs, parent, out);
        }
    }
    let mut out = Vec::new();
    if let Some(t) = theme.filter(|t| !t.is_empty() && !t.contains('/')) {
        visit(data_dirs, t, &mut out);
    }
    visit(data_dirs, "hicolor", &mut out);
    out
}

/// "48x48" → 48, "24x24@2x" → 48, "scalable" → None (handled apart).
fn dir_size(name: &str) -> Option<u32> {
    let (base, scale) = match name.split_once('@') {
        Some((b, s)) => (b, s.trim_end_matches('x').parse::<u32>().ok()?),
        None => (name, 1),
    };
    let (w, h) = base.split_once('x')?;
    let w: u32 = w.parse().ok()?;
    (w == h.parse::<u32>().ok()?).then_some(w * scale)
}

/// The file for an Icon= value at about `size` px: an absolute path as is,
/// else the first theme in the chain that has it (the smallest PNG at least
/// `size`, else an SVG, else its biggest PNG), else pixmaps.
/// Returns the path and its MIME type.
pub fn find_icon(data_dirs: &[PathBuf], themes: &[String], icon: &str, size: u32) -> Option<(PathBuf, &'static str)> {
    let mime = |p: &Path| match p.extension().and_then(|e| e.to_str()) {
        Some("png") => Some("image/png"),
        Some("svg") => Some("image/svg+xml"),
        _ => None,
    };
    if icon.starts_with('/') {
        let p = PathBuf::from(icon);
        return (p.is_file()).then_some(()).and_then(|_| mime(&p).map(|m| (p, m)));
    }
    if icon.is_empty() || icon.contains('/') {
        return None;
    }
    for theme in themes {
        let mut pngs: Vec<(u32, PathBuf)> = Vec::new();
        let mut svg = None;
        for d in data_dirs {
            let root = d.join("icons").join(theme);
            for e in fs::read_dir(&root).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name == "scalable" {
                    let p = e.path().join("apps").join(format!("{icon}.svg"));
                    if svg.is_none() && p.is_file() {
                        svg = Some(p);
                    }
                } else if let Some(sz) = dir_size(&name) {
                    let p = e.path().join("apps").join(format!("{icon}.png"));
                    if p.is_file() {
                        pngs.push((sz, p));
                    }
                }
            }
        }
        pngs.sort();
        if let Some((_, p)) = pngs.iter().find(|(s, _)| *s >= size) {
            return Some((p.clone(), "image/png"));
        }
        if let Some(p) = svg {
            return Some((p, "image/svg+xml"));
        }
        if let Some((_, p)) = pngs.last() {
            return Some((p.clone(), "image/png"));
        }
    }
    data_dirs.iter().find_map(|d| {
        ["png", "svg"].iter().find_map(|ext| {
            let p = d.join("pixmaps").join(format!("{icon}.{ext}"));
            p.is_file().then(|| (p.clone(), if *ext == "png" { "image/png" } else { "image/svg+xml" }))
        })
    })
}
