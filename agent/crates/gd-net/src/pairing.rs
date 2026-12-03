//! Pairing by one-time code + matching words (docs/PROTOCOL.md §4).
//!
//! The deck and the host run SPAKE2 with the 6-digit code as the password, so
//! the code never crosses the network and can't be guessed offline. Each side
//! then proves, with a key derived from SPAKE2, which TLS key it saw for the
//! other. A machine in the middle has different TLS keys and can't produce
//! those proofs without the code. Both screens finally show four words made
//! from the two keys; the owner confirms on the host that they match.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity as SpakeId, Password, Spake2};
use tokio::sync::{mpsc, oneshot};

pub const SUBPROTOCOL: &str = "glassdeck.pair.v1";
pub const DECK_ID: &[u8] = b"glassdeck-deck";
pub const HOST_ID: &[u8] = b"glassdeck-host";
/// Wrong codes allowed before the pairing window closes.
pub const MAX_ATTEMPTS: u8 = 3;

const WORDS: &str = include_str!("words.txt");

/// Messages on the pairing WebSocket, one JSON object per text frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PairMsg {
    /// deck → host
    Start { name: String, spake: String },
    /// host → deck
    Spake { spake: String },
    /// both ways: HMAC proving which TLS keys this side saw
    Confirm { mac: String },
    /// deck → host: the person said the words on the deck match. The host
    /// stores the deck only after this AND the owner's approval on the host.
    WordsMatch,
    /// host → deck, after both sides approved
    Done { host_id: String, host_name: String },
    /// either way
    Fail { reason: String },
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

pub fn encode(bytes: &[u8]) -> String {
    use base64::Engine;
    b64().encode(bytes)
}

pub fn decode(s: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    b64().decode(s).ok()
}

/// Deck side of SPAKE2: returns the state and the first message.
pub fn deck_start(code: &str) -> (Spake2<Ed25519Group>, Vec<u8>) {
    Spake2::<Ed25519Group>::start_a(&Password::new(code.as_bytes()), &SpakeId::new(DECK_ID), &SpakeId::new(HOST_ID))
}

/// Host side of SPAKE2.
pub fn host_start(code: &str) -> (Spake2<Ed25519Group>, Vec<u8>) {
    Spake2::<Ed25519Group>::start_b(&Password::new(code.as_bytes()), &SpakeId::new(DECK_ID), &SpakeId::new(HOST_ID))
}

fn proof_key(shared: &[u8], role: &[u8]) -> [u8; 32] {
    let hk = hkdf::Hkdf::<Sha256>::new(Some(b"glassdeck pair v1"), shared);
    let mut out = [0u8; 32];
    // 32 bytes is always a valid HKDF-SHA256 output length
    let _ = hk.expand(role, &mut out);
    out
}

/// The proof one side sends: HMAC over (its role, its own key id, the other's key id).
pub fn proof(shared: &[u8], role: &[u8], own_id: &str, peer_id: &str) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&proof_key(shared, role)).unwrap_or_else(|_| unreachable!());
    m.update(role);
    m.update(own_id.as_bytes());
    m.update(peer_id.as_bytes());
    hex::encode(m.finalize().into_bytes())
}

/// Constant-time check of a proof.
pub fn check_proof(shared: &[u8], role: &[u8], own_id: &str, peer_id: &str, mac: &str) -> bool {
    let Ok(bytes) = hex::decode(mac) else { return false };
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&proof_key(shared, role)).unwrap_or_else(|_| unreachable!());
    m.update(role);
    m.update(own_id.as_bytes());
    m.update(peer_id.as_bytes());
    m.verify_slice(&bytes).is_ok()
}

/// Four words from the EFF short wordlist (CC BY 3.0) derived from both keys.
pub fn words(host_id: &str, deck_id: &str) -> [String; 4] {
    let list: Vec<&str> = WORDS.lines().collect();
    let h = Sha256::new().chain_update(b"glassdeck words v1").chain_update(host_id).chain_update(deck_id).finalize();
    std::array::from_fn(|i| {
        let n = u16::from_be_bytes([h[2 * i], h[2 * i + 1]]) as usize % list.len();
        list[n].to_string()
    })
}

/// A 6-digit code from the OS random generator.
pub fn new_code() -> String {
    format!("{:06}", rand::random_range(0..1_000_000u32))
}

/// Device names: printable, trimmed, at most 40 characters.
pub fn clean_name(name: &str) -> Option<String> {
    let n: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(40).collect();
    (!n.is_empty()).then_some(n)
}

/// A deck that passed the code check and is waiting for the owner's yes or no on the host.
#[derive(Debug)]
pub struct PairRequest {
    pub name: String,
    pub device_id: String,
    pub words: [String; 4],
    pub answer: oneshot::Sender<bool>,
}

/// What the host prints and waits on while a pairing window is open.
pub struct PairWindow {
    pub code: String,
    pub expires_in: Duration,
    pub requests: mpsc::Receiver<PairRequest>,
}

struct Open {
    code: String,
    until: Instant,
    attempts_left: u8,
    busy: bool,
    to_owner: mpsc::Sender<PairRequest>,
}

/// The host's single pairing window. Closed unless the owner opened it.
#[derive(Default)]
pub struct Pairing {
    open: Mutex<Option<Open>>,
}

/// Why a pairing attempt can't start.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Closed,
    Busy,
}

impl Pairing {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens (or replaces) the window. Pairing stops working when `ttl` passes,
    /// after a success, after [`MAX_ATTEMPTS`] wrong codes, or when the returned
    /// receiver is dropped.
    pub fn open(&self, ttl: Duration) -> PairWindow {
        let code = new_code();
        let (tx, rx) = mpsc::channel(1);
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(Open {
            code: code.clone(),
            until: Instant::now() + ttl,
            attempts_left: MAX_ATTEMPTS,
            busy: false,
            to_owner: tx,
        });
        PairWindow { code, expires_in: ttl, requests: rx }
    }

    pub fn close(&self) {
        *self.open.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn is_open(&self) -> bool {
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_some_and(|o| o.until <= Instant::now() || o.to_owner.is_closed()) {
            *g = None;
        }
        g.is_some()
    }

    /// Claims the window for one attempt and returns its code and the channel to the owner.
    pub(crate) fn begin(&self) -> Result<(String, mpsc::Sender<PairRequest>), Refusal> {
        if !self.is_open() {
            return Err(Refusal::Closed);
        }
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let o = g.as_mut().ok_or(Refusal::Closed)?;
        if o.busy {
            return Err(Refusal::Busy);
        }
        o.busy = true;
        Ok((o.code.clone(), o.to_owner.clone()))
    }

    /// Ends an attempt. A wrong code uses up one try; success closes the window.
    pub(crate) fn finish(&self, outcome: Outcome) {
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let Some(o) = g.as_mut() else { return };
        o.busy = false;
        match outcome {
            Outcome::Paired => *g = None,
            Outcome::WrongCode => {
                o.attempts_left = o.attempts_left.saturating_sub(1);
                if o.attempts_left == 0 {
                    *g = None;
                }
            }
            Outcome::Abandoned => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Paired,
    WrongCode,
    Abandoned,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn same_code_gives_same_key_and_proofs_check() {
        let (a, ma) = deck_start("123456");
        let (b, mb) = host_start("123456");
        let ka = a.finish(&mb).unwrap();
        let kb = b.finish(&ma).unwrap();
        assert_eq!(ka, kb);
        let p = proof(&ka, b"deck", "D", "H");
        assert!(check_proof(&kb, b"deck", "D", "H", &p));
        assert!(!check_proof(&kb, b"deck", "D", "X", &p), "a different host key must fail");
        assert!(!check_proof(&kb, b"host", "D", "H", &p), "roles must not be swappable");
    }

    #[test]
    fn wrong_code_gives_different_keys() {
        let (a, ma) = deck_start("123456");
        let (b, mb) = host_start("123457");
        assert_ne!(a.finish(&mb).unwrap(), b.finish(&ma).unwrap());
    }

    #[test]
    fn words_are_stable_and_from_the_list() {
        let w = words("h", "d");
        assert_eq!(w, words("h", "d"));
        assert_ne!(w, words("h", "e"));
        assert!(w.iter().all(|x| WORDS.lines().any(|l| l == x)));
        assert_eq!(WORDS.lines().count(), 1296);
    }

    #[test]
    fn window_closes_after_three_wrong_codes() {
        let p = Pairing::new();
        let _w = p.open(Duration::from_secs(60));
        for _ in 0..MAX_ATTEMPTS {
            p.begin().unwrap();
            assert_eq!(p.begin().unwrap_err(), Refusal::Busy);
            p.finish(Outcome::WrongCode);
        }
        assert_eq!(p.begin().unwrap_err(), Refusal::Closed);
    }

    #[test]
    fn window_closes_when_the_owner_stops_waiting() {
        let p = Pairing::new();
        let w = p.open(Duration::from_secs(60));
        assert!(p.is_open());
        drop(w);
        assert!(!p.is_open());
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  Elite\u{7}Book  ").unwrap(), "EliteBook");
        assert!(clean_name("   ").is_none());
        assert_eq!(clean_name(&"x".repeat(99)).unwrap().len(), 40);
    }
}
