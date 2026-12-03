//! The board: sound files in a folder, plus `board.json` for everything else.

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const AUDIO: &[&str] = &["mp3", "wav", "ogg", "flac", "m4a"];
const FILE: &str = "board.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub volume_pct: f64,
    pub color: Option<String>,
    #[serde(skip)]
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub volume_pct: f64,
    pub items: Vec<Item>,
}

impl Default for Board {
    fn default() -> Self {
        Self { volume_pct: 80.0, items: Vec::new() }
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 120
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || "._ -".contains(c))
        && id.rsplit_once('.').is_some_and(|(_, ext)| AUDIO.contains(&ext.to_lowercase().as_str()))
}

/// "air_horn-2.mp3" → "Air horn 2".
pub fn default_name(id: &str) -> String {
    let stem = id.rsplit_once('.').map_or(id, |(s, _)| s);
    let words = stem.replace(['_', '-'], " ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => id.to_string(),
    }
}

fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

impl Board {
    /// board.json joined with the folder: saved order first, then new files by
    /// name; entries whose file is gone are dropped.
    pub fn load(dir: &Path) -> std::io::Result<Board> {
        let mut b: Board =
            fs::read_to_string(dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let mut files: Vec<(String, u64)> = fs::read_dir(dir)?
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_str()?.to_string();
                let meta = e.metadata().ok()?;
                (meta.is_file() && valid_id(&name)).then_some((name, meta.len()))
            })
            .collect();
        files.sort();
        b.items.retain(|i| files.iter().any(|(f, _)| *f == i.id));
        for (f, bytes) in &files {
            match b.items.iter_mut().find(|i| i.id == *f) {
                Some(i) => i.bytes = *bytes,
                None => b.items.push(Item {
                    id: f.clone(),
                    name: default_name(f),
                    volume_pct: 100.0,
                    color: None,
                    bytes: *bytes,
                }),
            }
        }
        b.volume_pct = b.volume_pct.clamp(0.0, 100.0);
        Ok(b)
    }

    /// Writes board.json atomically (temp file, then rename).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let tmp = dir.join(".board.json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        fs::rename(tmp, dir.join(FILE))
    }

    /// Applies UpdateParams: name, volume_pct, color (null clears), position.
    pub fn update(&mut self, id: &str, p: &Value) -> Result<(), String> {
        let at = self.items.iter().position(|i| i.id == id).ok_or("That sound is gone.")?;
        let it = &mut self.items[at];
        if let Some(n) = p.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
            it.name = n.chars().take(200).collect();
        }
        if let Some(v) = p.get("volume_pct").and_then(Value::as_f64) {
            it.volume_pct = v.clamp(0.0, 100.0);
        }
        match p.get("color") {
            Some(Value::Null) => it.color = None,
            Some(Value::String(c)) if valid_color(c) => it.color = Some(c.to_lowercase()),
            _ => {}
        }
        if let Some(pos) = p.get("position").and_then(Value::as_u64) {
            let item = self.items.remove(at);
            let pos = (pos as usize).min(self.items.len());
            self.items.insert(pos, item);
        }
        Ok(())
    }
}

/// A PCM WAV file's length from its header, or None for anything else.
pub fn wav_length_ms(path: &Path) -> Option<u64> {
    let mut f = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    let buf = &buf[..n];
    if buf.len() < 12 || &buf[0..4] != b"RIFF" || &buf[8..12] != b"WAVE" {
        return None;
    }
    let u32le = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut byte_rate = None;
    let mut i = 12;
    while i + 8 <= buf.len() {
        let id = &buf[i..i + 4];
        let size = u32le(&buf[i + 4..i + 8]) as usize;
        if id == b"fmt " && i + 20 <= buf.len() {
            byte_rate = Some(u32le(&buf[i + 16..i + 20]) as u64);
        }
        if id == b"data" {
            let rate = byte_rate.filter(|r| *r > 0)?;
            let total = fs::metadata(path).ok()?.len();
            let data = (size as u64).min(total.saturating_sub((i + 8) as u64));
            return Some(data * 1000 / rate);
        }
        i += 8 + size + (size & 1);
    }
    None
}

/// Whether `data` starts like a file of this format. Uploads are checked so
/// the folder only ever holds audio, whatever the deck sends.
pub fn sniff(format: &str, data: &[u8]) -> bool {
    let at = |i: usize, m: &[u8]| data.get(i..i + m.len()) == Some(m);
    match format {
        "wav" => at(0, b"RIFF") && at(8, b"WAVE"),
        "flac" => at(0, b"fLaC"),
        "ogg" => at(0, b"OggS"),
        // an ID3 tag, or straight into an MPEG audio frame (11 sync bits)
        "mp3" => at(0, b"ID3") || (data.len() > 1 && data[0] == 0xFF && data[1] & 0xE0 == 0xE0),
        "m4a" => at(4, b"ftyp"),
        _ => false,
    }
}

/// A file name for an upload: the name reduced to safe characters, the
/// format's extension, and " 2", " 3"... if that name is taken.
pub fn upload_name(dir: &Path, name: &str, format: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "_ -".contains(c) { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut stem: String = clean.trim_start_matches('-').chars().take(100).collect();
    if stem.is_empty() {
        stem = "sound".into();
    }
    let mut n = 1;
    loop {
        let candidate = if n == 1 { format!("{stem}.{format}") } else { format!("{stem} {n}.{format}") };
        if !dir.join(&candidate).exists() {
            return candidate;
        }
        n += 1;
    }
}
