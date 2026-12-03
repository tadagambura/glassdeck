//! Paired decks, stored on the host (readable only by the agent's user).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

/// What a newly paired deck may do until the owner grants more on the host.
pub const DEFAULT_SCOPES: &[&str] = &["monitor.read", "audio", "media", "apps.launch", "power.lock"];
/// A device that hasn't connected for this long must pair again.
pub const EXPIRY_SECS: i64 = 90 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub scopes: BTreeSet<String>,
    pub paired_at: i64,
    pub expires_at: i64,
    #[serde(default)]
    pub last_seen: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    devices: BTreeMap<String, Device>,
}

pub fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Valid scope names: lowercase words joined by dots, e.g. "power.shutdown".
pub fn valid_scope(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
}

pub struct DeviceStore {
    path: Option<PathBuf>,
    inner: RwLock<File>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("couldn't read {0}: {1}")]
    Read(String, String),
    #[error("couldn't save the device list: {0}")]
    Save(#[from] std::io::Error),
    #[error("no device matches '{0}'")]
    NotFound(String),
    #[error("'{0}' matches more than one device; use more of its id")]
    Ambiguous(String),
    #[error("'{0}' isn't a valid scope name")]
    BadScope(String),
}

impl DeviceStore {
    /// Opens the store at `path`, creating an empty one if it doesn't exist.
    pub fn open(path: PathBuf) -> Result<Self, StoreError> {
        let file = if path.exists() {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| StoreError::Read(path.display().to_string(), e.to_string()))?;
            serde_json::from_str(&text).map_err(|e| StoreError::Read(path.display().to_string(), e.to_string()))?
        } else {
            File { version: 1, devices: BTreeMap::new() }
        };
        Ok(Self { path: Some(path), inner: RwLock::new(file) })
    }

    /// An in-memory store, for tests.
    pub fn in_memory() -> Self {
        Self { path: None, inner: RwLock::new(File { version: 1, devices: BTreeMap::new() }) }
    }

    fn save(&self, file: &File) -> Result<(), StoreError> {
        if let Some(p) = &self.path {
            let bytes = serde_json::to_vec_pretty(file).map_err(std::io::Error::other)?;
            crate::fsutil::write_private(p, &bytes)?;
        }
        Ok(())
    }

    fn write<T>(&self, f: impl FnOnce(&mut File) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let mut g = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let out = f(&mut g)?;
        self.save(&g)?;
        Ok(out)
    }

    /// The device with this exact id, if paired and not expired.
    pub fn get(&self, id: &str) -> Option<Device> {
        let g = self.inner.read().unwrap_or_else(|e| e.into_inner());
        g.devices.get(id).filter(|d| d.expires_at > now()).cloned()
    }

    pub fn list(&self) -> Vec<Device> {
        let g = self.inner.read().unwrap_or_else(|e| e.into_inner());
        g.devices.values().cloned().collect()
    }

    pub fn add(&self, id: &str, name: &str) -> Result<Device, StoreError> {
        let t = now();
        let d = Device {
            id: id.to_string(),
            name: name.to_string(),
            scopes: DEFAULT_SCOPES.iter().map(|s| s.to_string()).collect(),
            paired_at: t,
            expires_at: t + EXPIRY_SECS,
            last_seen: None,
        };
        self.write(|f| {
            f.devices.insert(id.to_string(), d.clone());
            Ok(d)
        })
    }

    /// Records a connection and pushes expiry out again. Saves at most once a minute per device.
    pub fn touch(&self, id: &str) -> Result<(), StoreError> {
        let t = now();
        {
            let g = self.inner.read().unwrap_or_else(|e| e.into_inner());
            if g.devices.get(id).and_then(|d| d.last_seen).is_some_and(|s| t - s < 60) {
                return Ok(());
            }
        }
        self.write(|f| {
            if let Some(d) = f.devices.get_mut(id)
                && d.expires_at > t
            {
                d.last_seen = Some(t);
                d.expires_at = t + EXPIRY_SECS;
            }
            Ok(())
        })
    }

    /// Finds one device by id prefix (at least 6 characters) or exact name.
    pub fn resolve(&self, who: &str) -> Result<String, StoreError> {
        let g = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let hits: Vec<&Device> = g
            .devices
            .values()
            .filter(|d| d.name == who || (who.len() >= 6 && d.id.starts_with(&who.to_lowercase())))
            .collect();
        match hits.as_slice() {
            [d] => Ok(d.id.clone()),
            [] => Err(StoreError::NotFound(who.into())),
            _ => Err(StoreError::Ambiguous(who.into())),
        }
    }

    pub fn grant(&self, id: &str, scopes: &[String]) -> Result<Device, StoreError> {
        if let Some(bad) = scopes.iter().find(|s| !valid_scope(s)) {
            return Err(StoreError::BadScope(bad.clone()));
        }
        self.write(|f| {
            let d = f.devices.get_mut(id).ok_or_else(|| StoreError::NotFound(id.into()))?;
            d.scopes.extend(scopes.iter().cloned());
            Ok(d.clone())
        })
    }

    pub fn ungrant(&self, id: &str, scopes: &[String]) -> Result<Device, StoreError> {
        self.write(|f| {
            let d = f.devices.get_mut(id).ok_or_else(|| StoreError::NotFound(id.into()))?;
            for s in scopes {
                d.scopes.remove(s);
            }
            Ok(d.clone())
        })
    }

    pub fn revoke(&self, id: &str) -> Result<Device, StoreError> {
        self.write(|f| f.devices.remove(id).ok_or_else(|| StoreError::NotFound(id.into())))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn add_grant_revoke_and_persist() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("devices.json");
        let s = DeviceStore::open(p.clone()).unwrap();
        let id = "ab".repeat(32);
        s.add(&id, "EliteBook").unwrap();
        assert!(s.get(&id).unwrap().scopes.contains("monitor.read"));
        assert!(!s.get(&id).unwrap().scopes.contains("power.shutdown"));
        assert_eq!(s.resolve("EliteBook").unwrap(), id);
        assert_eq!(s.resolve("ababab").unwrap(), id);
        assert!(s.resolve("abab").is_err());
        s.grant(&id, &["power.shutdown".into()]).unwrap();
        assert!(s.grant(&id, &["Power Shutdown".into()]).is_err());

        let again = DeviceStore::open(p).unwrap();
        assert!(again.get(&id).unwrap().scopes.contains("power.shutdown"));
        again.revoke(&id).unwrap();
        assert!(again.get(&id).is_none());
    }

    #[test]
    fn expired_devices_are_not_returned() {
        let s = DeviceStore::in_memory();
        s.add("x", "old").unwrap();
        s.write(|f| {
            f.devices.get_mut("x").unwrap().expires_at = now() - 1;
            Ok(())
        })
        .unwrap();
        assert!(s.get("x").is_none());
        s.touch("x").unwrap();
        assert!(s.get("x").is_none(), "touch must not revive an expired device");
    }
}
