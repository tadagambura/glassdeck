//! Names for LAN neighbours, for the map: reverse DNS through the PC's own
//! resolver (the router usually knows its DHCP clients, e.g. "archibald.lan").
//! A name is a hint, so it carries its source. Lookups run together with a
//! short timeout and are cached for ten minutes, misses included.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

type Named = Option<(String, &'static str)>;

pub const TTL: Duration = Duration::from_secs(600);
pub const TIMEOUT: Duration = Duration::from_millis(800);

#[gd_core::async_trait]
pub trait Resolver: Send + Sync {
    /// A name for this address and where it came from, or None.
    async fn name(&self, ip: IpAddr) -> Option<(String, &'static str)>;
}

/// No lookups: names stay null.
pub struct NoNames;

#[gd_core::async_trait]
impl Resolver for NoNames {
    async fn name(&self, _: IpAddr) -> Option<(String, &'static str)> {
        None
    }
}

/// `getent hosts <ip>`: NSS, so systemd-resolved's PTR lookups.
pub struct ReverseDns;

#[gd_core::async_trait]
impl Resolver for ReverseDns {
    async fn name(&self, ip: IpAddr) -> Option<(String, &'static str)> {
        let out = tokio::process::Command::new("getent")
            .args(["hosts", &ip.to_string()])
            .kill_on_drop(true)
            .output()
            .await
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let name = text.split_whitespace().nth(1)?.trim_end_matches('.');
        // a reverse zone echoing the address back isn't a name
        (!name.is_empty() && name.parse::<IpAddr>().is_err() && !name.ends_with(".arpa"))
            .then(|| (name.to_string(), "reverse-dns"))
    }
}

pub struct Cache {
    r: Arc<dyn Resolver>,
    seen: Mutex<HashMap<IpAddr, (Instant, Named)>>,
}

impl Cache {
    pub fn new(r: Arc<dyn Resolver>) -> Self {
        Self { r, seen: Mutex::new(HashMap::new()) }
    }

    async fn one(&self, ip: IpAddr) -> Option<(String, &'static str)> {
        if let Some((at, v)) = self.seen.lock().ok()?.get(&ip).cloned()
            && at.elapsed() < TTL
        {
            return v;
        }
        let v = tokio::time::timeout(TIMEOUT, self.r.name(ip)).await.ok().flatten();
        if let Ok(mut m) = self.seen.lock() {
            m.retain(|_, (at, _)| at.elapsed() < TTL);
            m.insert(ip, (Instant::now(), v.clone()));
        }
        v
    }

    /// Adds `name` and `name_src` (both null when unknown) to each neighbour.
    pub async fn name_all(&self, nbs: &mut [Value]) {
        let ips: Vec<Option<IpAddr>> = nbs.iter().map(|n| n["ip"].as_str().and_then(|s| s.parse().ok())).collect();
        let found = futures::future::join_all(ips.iter().map(|ip| async move {
            match ip {
                Some(ip) => self.one(*ip).await,
                None => None,
            }
        }))
        .await;
        for (n, f) in nbs.iter_mut().zip(found) {
            let (name, src) = f.map_or((Value::Null, Value::Null), |(a, b)| (json!(a), json!(b)));
            n["name"] = name;
            n["name_src"] = src;
        }
    }
}
