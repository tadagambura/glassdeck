//! What the deck keeps on disk, in `%APPDATA%\GlassDeck` on Windows:
//!
//! - `identity.sealed`: the device key and certificate (PEM), sealed with DPAPI
//! - `hosts.json`: the paired PCs (pinned id, name, address); nothing secret

use std::io;
use std::path::{Path, PathBuf};

use gd_client::PairedHost;
use gd_net::Identity;
use serde::{Deserialize, Serialize};

use crate::secret;

/// At most this many LAN addresses are kept and tried per PC.
pub const MAX_LAN: usize = 4;

/// A paired PC as the deck remembers it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedHost {
    /// SHA-256 of the PC's public key: the pin.
    pub id: String,
    pub name: String,
    /// "host:port" it was paired at, tried first. Often a tailnet name.
    pub addr: String,
    /// More "ip:port"s to try when `addr` doesn't answer: the PC's LAN
    /// addresses, from its `session.hello` (`host.addrs`) or from discovery.
    /// Hints only, like `addr`: the PC must prove the pinned key at each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lan: Vec<String>,
    /// Seconds since 1970 when it was paired.
    #[serde(default)]
    pub paired_at: u64,
    /// For Wake-on-LAN, from the PC's `session.hello` (`host.macs`), wired first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macs: Vec<String>,
}

impl SavedHost {
    /// The PC at each address to try, `addr` first. Every one carries the same pin.
    pub fn paired(&self) -> Vec<PairedHost> {
        let mut addrs = vec![&self.addr];
        for a in &self.lan {
            if !addrs.contains(&a) {
                addrs.push(a);
            }
        }
        addrs
            .into_iter()
            .take(1 + MAX_LAN)
            .map(|a| PairedHost { id: self.id.clone(), name: self.name.clone(), addr: a.clone() })
            .collect()
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct HostsFile {
    version: u32,
    hosts: Vec<SavedHost>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `%APPDATA%\GlassDeck` on Windows; `$XDG_CONFIG_HOME/glassdeck-deck` (or
    /// `~/.config/glassdeck-deck`) elsewhere, for development.
    pub fn default_dir() -> io::Result<PathBuf> {
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        if cfg!(windows) {
            return env("APPDATA")
                .map(|d| d.join("GlassDeck"))
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA isn't set"));
        }
        env("XDG_CONFIG_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".config")))
            .map(|d| d.join("glassdeck-deck"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "neither XDG_CONFIG_HOME nor HOME is set"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn identity_path(&self) -> PathBuf {
        self.dir.join("identity.sealed")
    }

    fn hosts_path(&self) -> PathBuf {
        self.dir.join("hosts.json")
    }

    /// The deck's identity, made and sealed on first use.
    ///
    /// A file that exists but won't open is an error, never a reason to make a
    /// new key: a new key would silently unpair the deck from every PC.
    pub fn identity(&self, name: &str) -> io::Result<Identity> {
        let path = self.identity_path();
        match std::fs::read(&path) {
            Ok(sealed) => {
                let pem = secret::unseal(&sealed)?;
                let pem = String::from_utf8(pem).map_err(|_| invalid("the deck's key isn't text"))?;
                Identity::from_pem(&pem).map_err(|e| invalid(&e.to_string()))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = Identity::generate(name).map_err(|e| io::Error::other(e.to_string()))?;
                gd_net::fsutil::write_private(&path, &secret::seal(id.to_pem().as_bytes())?)?;
                Ok(id)
            }
            Err(e) => Err(e),
        }
    }

    /// Paired PCs. No file yet means none.
    pub fn hosts(&self) -> io::Result<Vec<SavedHost>> {
        match std::fs::read(self.hosts_path()) {
            Ok(b) => {
                let f: HostsFile =
                    serde_json::from_slice(&b).map_err(|e| invalid(&format!("hosts.json is damaged: {e}")))?;
                Ok(f.hosts)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    pub fn save_hosts(&self, hosts: &[SavedHost]) -> io::Result<()> {
        let f = HostsFile { version: 1, hosts: hosts.to_vec() };
        let b = serde_json::to_vec_pretty(&f).map_err(io::Error::other)?;
        gd_net::fsutil::write_private(&self.hosts_path(), &b)
    }
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_identity_survives_a_restart_and_is_not_stored_in_the_clear_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("GlassDeck"));
        let a = s.identity("deck").unwrap();
        let b = Store::new(dir.path().join("GlassDeck")).identity("deck").unwrap();
        assert_eq!(a.id(), b.id());
        let raw = std::fs::read(s.identity_path()).unwrap();
        if cfg!(windows) {
            assert!(!String::from_utf8_lossy(&raw).contains("PRIVATE KEY"));
        }
    }

    #[test]
    fn a_damaged_key_is_an_error_not_a_new_identity() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path());
        std::fs::write(s.identity_path(), b"GDPLAIN1nonsense").unwrap();
        assert!(s.identity("deck").is_err());
        assert_eq!(std::fs::read(s.identity_path()).unwrap(), b"GDPLAIN1nonsense", "left alone");
    }

    #[test]
    fn hosts_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path());
        assert!(s.hosts().unwrap().is_empty());
        let h = SavedHost {
            id: "ab".repeat(32),
            name: "i7".into(),
            addr: "pc.tail.ts.net:8788".into(),
            lan: vec!["10.0.0.2:8788".into()],
            paired_at: 5,
            macs: vec!["02:00:00:00:00:01".into()],
        };
        s.save_hosts(std::slice::from_ref(&h)).unwrap();
        assert_eq!(s.hosts().unwrap(), vec![h]);
    }

    #[test]
    fn a_file_with_one_address_per_pc_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path());
        let id = "ab".repeat(32);
        let old = format!(
            r#"{{"version":1,"hosts":[{{"id":"{id}","name":"i7","addr":"pc.tail.ts.net:8788","paired_at":5,"macs":["02:00:00:00:00:01"]}}]}}"#
        );
        std::fs::write(s.hosts_path(), old).unwrap();
        let mut hosts = s.hosts().unwrap();
        assert!(hosts[0].lan.is_empty());
        let tried = |h: &SavedHost| h.paired().into_iter().map(|p| (p.id, p.addr)).collect::<Vec<_>>();
        assert_eq!(tried(&hosts[0]), [(id.clone(), "pc.tail.ts.net:8788".to_string())]);
        s.save_hosts(&hosts).unwrap();
        assert!(!std::fs::read_to_string(s.hosts_path()).unwrap().contains("lan"), "unchanged until one is learned");

        hosts[0].lan = vec!["10.0.0.2:8788".into(), "pc.tail.ts.net:8788".into()];
        assert_eq!(
            tried(&hosts[0]),
            [(id.clone(), "pc.tail.ts.net:8788".to_string()), (id, "10.0.0.2:8788".to_string())],
            "main address first, none twice, the same pin on each"
        );
    }
}
