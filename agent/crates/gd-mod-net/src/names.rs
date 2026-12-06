//! Names for LAN neighbours, from reverse DNS through this PC's own resolver
//! (home routers usually know the names their DHCP clients gave).
//!
//! - A name is whatever the device told the router, so it's a hint with a
//!   source, never an identity, and it's untrusted text: see `clean`.
//! - A snapshot never waits for DNS. It gets the names already cached and
//!   starts the missing lookups in the background, for the next one.
//! - Only private IPv4 addresses on a LAN interface are looked up.

use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde_json::{Value, json};

/// How old an answer, "no name" included, gets before it's looked up again.
/// It's still shown meanwhile, and forgotten at twice this.
pub const TTL: Duration = Duration::from_secs(600);
/// One lookup's limit.
pub const TIMEOUT: Duration = Duration::from_secs(2);
/// Lookups at once, over all snapshots.
pub const AT_ONCE: usize = 4;
/// The most addresses remembered or waiting.
pub const MAX: usize = 1024;
/// The longest name kept, in characters.
pub const MAX_NAME: usize = 64;

#[gd_core::async_trait]
pub trait Resolver: Send + Sync {
    /// The name this PC's resolver gives for an address, as it came.
    async fn name(&self, ip: Ipv4Addr) -> Option<String>;
}

/// `getent hosts <ip>`: the resolver this PC is already set up with.
pub struct ReverseDns;

#[gd_core::async_trait]
impl Resolver for ReverseDns {
    async fn name(&self, ip: Ipv4Addr) -> Option<String> {
        let out = tokio::process::Command::new("getent")
            .args(["hosts", &ip.to_string()])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .ok()?;
        String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1).map(str::to_string)
    }
}

/// A name fit to show: letters, digits, `.`, `-` and `_` only, so no control or
/// text-direction characters and no markup, and at most MAX_NAME characters.
/// An address or a reverse-zone name echoed back isn't a name.
pub fn clean(raw: &str) -> Option<String> {
    let raw = raw.trim_end_matches('.');
    if raw.parse::<std::net::IpAddr>().is_ok() || raw.to_ascii_lowercase().ends_with(".in-addr.arpa") {
        return None;
    }
    let name: String =
        raw.chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_')).take(MAX_NAME).collect();
    name.chars().any(char::is_alphanumeric).then_some(name)
}

/// An address and its MAC, so a reused address doesn't keep the last device's name.
type Key = (Ipv4Addr, String);

#[derive(Default)]
struct State {
    seen: HashMap<Key, (Instant, Option<String>)>,
    waiting: HashSet<Key>,
}

struct Inner {
    resolver: Arc<dyn Resolver>,
    slots: tokio::sync::Semaphore,
    state: Mutex<State>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn look_up(&self, key: Key) {
        let name = match self.slots.acquire().await {
            Ok(_slot) => tokio::time::timeout(TIMEOUT, self.resolver.name(key.0)).await.ok().flatten(),
            Err(_) => None,
        };
        let mut st = self.state();
        st.waiting.remove(&key);
        st.seen.insert(key, (Instant::now(), name.as_deref().and_then(clean)));
    }
}

pub struct Names(Arc<Inner>);

impl Names {
    pub fn new(resolver: Arc<dyn Resolver>) -> Self {
        Self(Arc::new(Inner { resolver, slots: tokio::sync::Semaphore::new(AT_ONCE), state: Default::default() }))
    }

    /// Gives each neighbour `name` and `name_src`, null when there's no name
    /// yet. `lan` is the interfaces whose neighbours may be looked up.
    pub fn add(&self, neighbours: &mut [Value], lan: &HashSet<String>) {
        let mut missing = Vec::new();
        {
            let mut st = self.0.state();
            st.seen.retain(|_, (at, _)| at.elapsed() < TTL * 2);
            for n in neighbours.iter_mut() {
                let mut name = None;
                if let Some(key) = key(n, lan) {
                    let mut fresh = false;
                    if let Some((at, known)) = st.seen.get(&key) {
                        name = known.clone();
                        fresh = at.elapsed() < TTL;
                    }
                    if !fresh && st.seen.len() + st.waiting.len() < MAX && st.waiting.insert(key.clone()) {
                        missing.push(key);
                    }
                }
                n["name_src"] = if name.is_some() { json!("reverse-dns") } else { Value::Null };
                n["name"] = json!(name);
            }
        }
        if missing.is_empty() {
            return;
        }
        let inner = self.0.clone();
        tokio::spawn(async move {
            futures::stream::iter(missing).for_each_concurrent(AT_ONCE, |k| inner.look_up(k)).await;
        });
    }
}

fn key(n: &Value, lan: &HashSet<String>) -> Option<Key> {
    let ip: Ipv4Addr = n["ip"].as_str()?.parse().ok()?;
    (ip.is_private() && lan.contains(n["dev"].as_str()?))
        .then(|| (ip, n["mac"].as_str().unwrap_or_default().to_string()))
}
