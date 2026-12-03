//! Bulk data outside JSON-RPC (docs/PROTOCOL.md §2 Bulk).
//!
//! A module that has bytes for the deck (an app icon, album art) calls
//! [`Blobs::offer`] and returns the token's path in its result; the deck
//! then GETs that path once. A module that wants bytes from the deck (a
//! soundboard upload) calls [`Blobs::accept`]; the deck PUTs the body once
//! and the module's sink receives it. Tokens are random, single-use, bound to
//! the device the call came from, and expire after [`TOKEN_TTL`].

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use serde::Serialize;

use crate::error::RpcError;
use crate::types::DeviceId;

pub const TOKEN_TTL: Duration = Duration::from_secs(60);
/// Largest blob a module may offer.
pub const MAX_OFFER: usize = 16 * 1024 * 1024;
/// Largest upload a module may accept.
pub const MAX_ACCEPT: u64 = 32 * 1024 * 1024;
/// Unused tokens one device may hold at once.
pub const MAX_PENDING_PER_DEVICE: usize = 64;

/// What a module puts in its result, e.g. `{"icon": token}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlobToken {
    /// e.g. "/v1/blob/3f9c…"; the deck uses it on the same host and port.
    pub path: String,
    pub expires_s: u32,
}

/// Receives an upload's body. Its error text goes back to the deck.
pub type BlobSink = Box<dyn FnOnce(Vec<u8>) -> BoxFuture<'static, Result<(), String>> + Send>;

/// A live stream with one deck (docs/DISPLAY.md §2): binary messages out, text in.
pub struct StreamConn {
    /// Binary messages to the deck. Bounded and small: use `try_send` to drop
    /// frames when the deck can't keep up, or `send` to wait.
    pub out: tokio::sync::mpsc::Sender<Vec<u8>>,
    /// Text messages from the deck (input events). Excess input is dropped, not queued.
    pub input: tokio::sync::mpsc::Receiver<String>,
    /// Fires when the socket closes, the device is revoked or the agent stops.
    /// Dropping `out` (returning from the handler) closes the socket.
    pub closed: tokio_util::sync::CancellationToken,
}

/// Runs a stream once the deck connects; it ends when the future returns.
pub type StreamHandler = Box<dyn FnOnce(StreamConn) -> BoxFuture<'static, ()> + Send>;

/// Frames waiting to go to the deck, per stream.
pub const STREAM_OUT_QUEUE: usize = 2;

pub trait Blobs: Send + Sync {
    /// One GET by `device` within [`TOKEN_TTL`] receives `data`.
    fn offer(&self, device: &DeviceId, mime: &str, data: Vec<u8>) -> Result<BlobToken, RpcError>;
    /// One PUT by `device` within [`TOKEN_TTL`], at most `max_bytes`, is handed to `done`.
    fn accept(&self, device: &DeviceId, max_bytes: u64, done: BlobSink) -> Result<BlobToken, RpcError>;
    /// One WebSocket from `device` within [`TOKEN_TTL`] on the returned path
    /// (`/v1/stream/<token>`) is handed to `handler`.
    fn stream(&self, device: &DeviceId, handler: StreamHandler) -> Result<BlobToken, RpcError>;
}

/// A pending transfer, as the transport takes it.
pub enum Pending {
    Offer { mime: String, data: Vec<u8> },
    Accept { max_bytes: u64, done: BlobSink },
    Stream { handler: StreamHandler },
}

struct Entry {
    device: DeviceId,
    until: Instant,
    pending: Pending,
}

/// The token table. The transport serves `/v1/blob/<token>` from it with [`MemoryBlobs::take`].
#[derive(Default)]
pub struct MemoryBlobs {
    entries: Mutex<HashMap<String, Entry>>,
}

pub const PATH_PREFIX: &str = "/v1/blob/";
pub const STREAM_PREFIX: &str = "/v1/stream/";

impl MemoryBlobs {
    pub fn new() -> Self {
        Self::default()
    }

    fn put(&self, device: &DeviceId, pending: Pending) -> Result<BlobToken, RpcError> {
        let prefix = if matches!(pending, Pending::Stream { .. }) { STREAM_PREFIX } else { PATH_PREFIX };
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        g.retain(|_, e| e.until > now);
        if g.values().filter(|e| &e.device == device).count() >= MAX_PENDING_PER_DEVICE {
            return Err(RpcError::rate_limited(1000));
        }
        let token = hex::encode(rand::random::<[u8; 24]>());
        g.insert(token.clone(), Entry { device: device.clone(), until: now + TOKEN_TTL, pending });
        Ok(BlobToken { path: format!("{prefix}{token}"), expires_s: TOKEN_TTL.as_secs() as u32 })
    }

    /// Removes and returns the transfer for `token` if `device` owns it and it hasn't expired.
    /// A token belonging to another device is left alone.
    pub fn take(&self, token: &str, device: &DeviceId) -> Option<Pending> {
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.get(token)?;
        if &e.device != device {
            return None;
        }
        let e = g.remove(token)?;
        (e.until > Instant::now()).then_some(e.pending)
    }

    pub fn len(&self) -> usize {
        self.entries.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Blobs for MemoryBlobs {
    fn offer(&self, device: &DeviceId, mime: &str, data: Vec<u8>) -> Result<BlobToken, RpcError> {
        if data.len() > MAX_OFFER {
            return Err(RpcError::backend("That file is too big to send to the deck."));
        }
        let mime = if mime.is_ascii() && !mime.contains(['\r', '\n']) { mime } else { "application/octet-stream" };
        self.put(device, Pending::Offer { mime: mime.to_string(), data })
    }

    fn accept(&self, device: &DeviceId, max_bytes: u64, done: BlobSink) -> Result<BlobToken, RpcError> {
        self.put(device, Pending::Accept { max_bytes: max_bytes.min(MAX_ACCEPT), done })
    }

    fn stream(&self, device: &DeviceId, handler: StreamHandler) -> Result<BlobToken, RpcError> {
        self.put(device, Pending::Stream { handler })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn tokens_are_single_use_and_bound_to_their_device() {
        let b = MemoryBlobs::new();
        let a = DeviceId("a".into());
        let t = b.offer(&a, "image/png", vec![1, 2, 3]).unwrap();
        let token = t.path.strip_prefix(PATH_PREFIX).unwrap();
        assert_eq!(token.len(), 48);
        assert!(b.take(token, &DeviceId("b".into())).is_none(), "another device can't use it");
        assert!(matches!(b.take(token, &a), Some(Pending::Offer { ref data, .. }) if data == &[1, 2, 3]));
        assert!(b.take(token, &a).is_none(), "single use");
    }

    #[test]
    fn pending_tokens_per_device_are_capped() {
        let b = MemoryBlobs::new();
        let a = DeviceId("a".into());
        for _ in 0..MAX_PENDING_PER_DEVICE {
            b.offer(&a, "x/y", vec![]).unwrap();
        }
        assert!(b.offer(&a, "x/y", vec![]).is_err());
        assert!(b.offer(&DeviceId("b".into()), "x/y", vec![]).is_ok());
    }
}
