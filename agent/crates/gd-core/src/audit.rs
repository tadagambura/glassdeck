//! Append-only audit log of consequential and destructive calls.
//!
//! One JSON object per line. Params are recorded as a SHA-256 digest, not in
//! full, so the log never holds file contents or other private data.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::types::{DeviceId, Risk};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AuditRecord {
    pub ts: String,
    pub device: DeviceId,
    pub device_name: String,
    pub method: String,
    pub risk: Risk,
    pub params_sha256: String,
    /// "ok", or the error code and message.
    pub outcome: String,
}

pub fn digest(params: &Value) -> String {
    hex::encode(Sha256::digest(params.to_string().as_bytes()))
}

pub fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}

pub struct AuditLog {
    path: PathBuf,
    lock: Mutex<()>,
}

impl AuditLog {
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self { path: path.as_ref().to_path_buf(), lock: Mutex::new(()) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends and flushes to disk. A failure is logged and returned; the
    /// caller decides whether the action may still go ahead.
    pub async fn append(&self, rec: &AuditRecord) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(rec).map_err(std::io::Error::other)?;
        line.push(b'\n');
        let _g = self.lock.lock().await;
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let mut f = tokio::fs::OpenOptions::new().create(true).append(true).open(&self.path).await?;
        f.write_all(&line).await?;
        f.sync_data().await?;
        Ok(())
    }
}
