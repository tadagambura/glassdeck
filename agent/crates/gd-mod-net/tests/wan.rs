#![allow(clippy::unwrap_used)]

use std::net::IpAddr;
use std::sync::Arc;

use gd_core::{CallCtx, Module, SchemaStore};
use gd_mod_net::wan::{Ping, Prober, parse_ping, reading};
use gd_mod_net::{NetModule, SCHEMAS, schema_id};
use serde_json::{Value, json};

fn schemas() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str::<Value>(SCHEMAS).unwrap()).unwrap();
    s
}

#[test]
fn parses_ping() {
    let ok = "PING 192.168.1.254 (192.168.1.254) 56(84) bytes of data.\n\n--- 192.168.1.254 ping statistics ---\n4 packets transmitted, 3 received, 25% packet loss, time 401ms\nrtt min/avg/max/mdev = 1.574/2.092/2.505/0.387 ms\n";
    let p = parse_ping(ok);
    assert_eq!((p.sent, p.received, p.avg_ms), (4, 3, Some(2.092)));
    assert_eq!(p.loss_pct(), 25.0);
    let ttl = "PING 1.1.1.1 (1.1.1.1) 56(84) bytes of data.\nFrom 172.16.16.105 icmp_seq=1 Time to live exceeded\n\n--- 1.1.1.1 ping statistics ---\n1 packets transmitted, 0 received, +1 errors, 100% packet loss, time 0ms\n";
    let p = parse_ping(ttl);
    assert_eq!(p.hop, Some("172.16.16.105".parse().unwrap()));
    assert!(!p.ok());
    assert_eq!(parse_ping(""), Ping::default());
}

/// Which hosts answer, by role.
struct Net {
    gateway: bool,
    link: bool,
    isp: bool,
    one_dns: bool,
    cloudflare: bool,
    google: bool,
    names: bool,
}

const GW: &str = "192.168.1.254";
const HOP: &str = "172.16.16.105";
const DNS: &str = "192.168.1.1";

#[gd_core::async_trait]
impl Prober for Net {
    async fn gateway(&self) -> Option<IpAddr> {
        self.link.then(|| GW.parse().unwrap())
    }
    async fn dns_server(&self) -> Option<IpAddr> {
        Some(DNS.parse().unwrap())
    }
    async fn ping(&self, host: IpAddr, ttl: Option<u8>) -> Ping {
        let h = host.to_string();
        if ttl.is_some() {
            return Ping {
                sent: 1,
                received: 0,
                avg_ms: None,
                hop: (self.gateway && self.isp).then(|| HOP.parse().unwrap()),
            };
        }
        let up = match h.as_str() {
            GW => self.gateway,
            HOP => self.gateway && self.isp,
            DNS => self.one_dns,
            "1.1.1.1" => self.gateway && self.isp && self.cloudflare,
            "8.8.8.8" => self.gateway && self.isp && self.google,
            _ => false,
        };
        if up {
            Ping { sent: 4, received: 4, avg_ms: Some(12.5), hop: None }
        } else {
            Ping { sent: 4, received: 0, avg_ms: None, hop: None }
        }
    }
    async fn resolve(&self) -> Result<f64, String> {
        if self.names && self.isp && self.gateway { Ok(18.0) } else { Err("no answer".into()) }
    }
    async fn public_ip(&self) -> Option<IpAddr> {
        (self.isp && self.gateway).then(|| "203.0.113.7".parse().unwrap())
    }
}

const ALL: Net =
    Net { gateway: true, link: true, isp: true, one_dns: true, cloudflare: true, google: true, names: true };

async fn verdict(n: Net) -> (String, Value) {
    let v = reading(&n, 1_780_000_000_000).await;
    schemas().check(&schema_id("WanResult"), &v).unwrap();
    (v["verdict"].as_str().unwrap().to_string(), v)
}

#[tokio::test]
async fn verdicts_from_evidence() {
    let (v, r) = verdict(ALL).await;
    assert_eq!(v, "ok");
    assert_eq!(r["taken_at"], 1_780_000_000_000_i64);
    let hop = r["probes"].as_array().unwrap().iter().find(|p| p["target"] == "first_hop").unwrap();
    assert_eq!(
        (hop["host"].as_str(), hop["ok"].as_bool(), hop["latency_ms"].as_f64()),
        (Some(HOP), Some(true), Some(12.5)),
        "the map's router→internet link is observed"
    );
    assert_eq!((r["dns_ms"].as_f64(), r["public_ip"].as_str()), (Some(18.0), Some("203.0.113.7")));

    assert_eq!(verdict(Net { link: false, gateway: false, ..ALL }).await.0, "local");
    assert_eq!(verdict(Net { gateway: false, ..ALL }).await.0, "router");
    let (v, r) = verdict(Net { isp: false, ..ALL }).await;
    assert_eq!(v, "isp");
    assert!(r["evidence"][0].as_str().unwrap().contains("ISP's first router"), "{r}");
    assert!(r["public_ip"].is_null() && r["dns_ms"].is_null(), "not measured: null, not made up");
    assert_eq!(verdict(Net { names: false, one_dns: false, ..ALL }).await.0, "isp");
    let (v, r) = verdict(Net { google: false, ..ALL }).await;
    assert_eq!(v, "external");
    assert!(r["evidence"][0].as_str().unwrap().starts_with("8.8.8.8"));
}

#[tokio::test]
async fn method_and_topic() {
    let m = NetModule::new(Arc::new(gd_mod_net::Commands)).with_prober(Arc::new(ALL));
    let ctx = CallCtx::for_test();
    let v = m.call(&ctx, "wan", json!({})).await.unwrap();
    assert_eq!(v["verdict"], "ok");
    assert!(m.topics().iter().any(|t| t.name == "wan" && t.scope == "monitor.read"));
    use futures::StreamExt;
    let first = m.subscribe(&ctx, "wan", json!({ "interval_ms": 10_000 })).await.unwrap().next().await.unwrap();
    assert_eq!(first["verdict"], "ok", "the first reading goes out at once");
}

/// This PC's real WAN, read only: `cargo test -p gd-mod-net --test wan -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_wan() {
    let v = reading(&gd_mod_net::wan::System, 0).await;
    schemas().check(&schema_id("WanResult"), &v).unwrap();
    for p in v["probes"].as_array().unwrap() {
        eprintln!("{} ok={} latency={} loss={}", p["target"], p["ok"], p["latency_ms"], p["loss_pct"]);
    }
    eprintln!(
        "dns_ms={} public_ip_known={} verdict={} evidence={}",
        v["dns_ms"],
        !v["public_ip"].is_null(),
        v["verdict"],
        v["evidence"]
    );
}

struct Counting(std::sync::Mutex<u32>);

#[gd_core::async_trait]
impl gd_mod_net::names::Resolver for Counting {
    async fn name(&self, ip: IpAddr) -> Option<(String, &'static str)> {
        *self.0.lock().unwrap() += 1;
        (ip.to_string() == "192.168.1.126").then(|| ("archibald.lan".to_string(), "reverse-dns"))
    }
}

#[tokio::test]
async fn neighbour_names_are_hints_and_cached() {
    let r = Arc::new(Counting(std::sync::Mutex::new(0)));
    let c = gd_mod_net::names::Cache::new(r.clone());
    let mut nbs = vec![json!({ "ip": "192.168.1.126" }), json!({ "ip": "192.168.1.50" })];
    c.name_all(&mut nbs).await;
    assert_eq!((&nbs[0]["name"], &nbs[0]["name_src"]), (&json!("archibald.lan"), &json!("reverse-dns")));
    assert!(nbs[1]["name"].is_null() && nbs[1]["name_src"].is_null());
    c.name_all(&mut nbs).await;
    assert_eq!(*r.0.lock().unwrap(), 2, "second snapshot is served from the cache, misses too");
}

#[tokio::test]
#[ignore]
async fn live_reverse_dns() {
    use gd_mod_net::names::Resolver;
    eprintln!("{:?}", gd_mod_net::names::ReverseDns.name("192.168.1.126".parse().unwrap()).await);
}
