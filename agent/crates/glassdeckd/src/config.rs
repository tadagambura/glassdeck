//! config.json: written with defaults on first start, then only read.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_PORT: u16 = 8788;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Addresses to listen on. "[::]:8788" covers IPv4 and IPv6 on Linux; on Windows an
    /// IPv6 socket is IPv6-only, so the Windows default lists 0.0.0.0 as well.
    pub listen: Vec<String>,
    /// Advertise `_glassdeck._tcp` on the LAN through Avahi so decks can find this PC.
    pub advertise: bool,
    /// Name shown to decks. Empty = the machine's hostname.
    pub name: String,
    /// Per-module settings, by module id.
    pub modules: serde_json::Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: default_listen(),
            advertise: true,
            name: String::new(),
            modules: serde_json::Map::new(),
        }
    }
}

#[cfg(not(windows))]
fn default_listen() -> Vec<String> {
    vec![format!("[::]:{DEFAULT_PORT}")]
}

#[cfg(windows)]
fn default_listen() -> Vec<String> {
    vec![format!("0.0.0.0:{DEFAULT_PORT}"), format!("[::]:{DEFAULT_PORT}")]
}

impl Config {
    /// Reads `path`, or writes the defaults there if it doesn't exist.
    pub fn load_or_create(path: &Path) -> Result<Self, String> {
        if path.exists() {
            let text = std::fs::read_to_string(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
            return serde_json::from_str(&text).map_err(|e| format!("{} is not valid: {e}", path.display()));
        }
        let cfg = Self::default();
        let bytes = serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?;
        gd_net::fsutil::write_private(path, &bytes).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
        Ok(cfg)
    }

    pub fn port(&self) -> u16 {
        self.listen.first().and_then(|a| a.rsplit_once(':')).and_then(|(_, p)| p.parse().ok()).unwrap_or(DEFAULT_PORT)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn defaults_are_written_once_and_partial_files_fill_in() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.json");
        let a = Config::load_or_create(&p).unwrap();
        assert_eq!(a, Config::default());
        assert_eq!(a.port(), 8788);
        std::fs::write(&p, r#"{ "listen": ["127.0.0.1:9000"] }"#).unwrap();
        let b = Config::load_or_create(&p).unwrap();
        assert_eq!(b.port(), 9000);
        assert!(b.advertise);
        std::fs::write(&p, "{ nope").unwrap();
        assert!(Config::load_or_create(&p).is_err());
    }
}
