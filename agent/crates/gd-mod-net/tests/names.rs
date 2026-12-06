#![allow(clippy::unwrap_used)]
//! Neighbour names (src/names.rs). Every name and address here is made up.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gd_mod_net::names::{AT_ONCE, MAX_NAME, Names, Resolver, clean};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<Ipv4Addr>>,
    now: AtomicUsize,
    peak: AtomicUsize,
    delay: Duration,
}

#[gd_core::async_trait]
impl Resolver for Fake {
    async fn name(&self, ip: Ipv4Addr) -> Option<String> {
        self.asked.lock().unwrap().push(ip);
        self.peak.fetch_max(self.now.fetch_add(1, SeqCst) + 1, SeqCst);
        tokio::time::sleep(self.delay).await;
        self.now.fetch_sub(1, SeqCst);
        (ip.octets()[3] != 99).then(|| format!("device-{}.example.", ip.octets()[3]))
    }
}

fn nb(ip: &str, mac: &str, dev: &str) -> Value {
    json!({ "ip": ip, "mac": mac, "dev": dev, "state": "reachable" })
}

fn lan() -> HashSet<String> {
    HashSet::from(["eno1".to_string()])
}

async fn until(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..200 {
        if ok() {
            return tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test]
async fn names_come_with_the_next_snapshot_and_are_cached() {
    let r = Arc::new(Fake::default());
    let names = Names::new(r.clone());
    let mut n =
        vec![nb("192.168.50.10", "02:00:00:00:00:10", "eno1"), nb("192.168.50.99", "02:00:00:00:00:99", "eno1")];
    names.add(&mut n, &lan());
    assert_eq!((&n[0]["name"], &n[0]["name_src"]), (&Value::Null, &Value::Null));
    until("both lookups", || r.asked.lock().unwrap().len() == 2).await;
    names.add(&mut n, &lan());
    assert_eq!((&n[0]["name"], &n[0]["name_src"]), (&json!("device-10.example"), &json!("reverse-dns")));
    assert_eq!((&n[1]["name"], &n[1]["name_src"]), (&Value::Null, &Value::Null));
    names.add(&mut n, &lan());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.asked.lock().unwrap().len(), 2, "no name is cached too");
    // the address now belongs to another device: the old name isn't reused
    let mut other = vec![nb("192.168.50.10", "02:00:00:00:00:77", "eno1")];
    names.add(&mut other, &lan());
    assert_eq!(other[0]["name"], Value::Null);
}

#[tokio::test]
async fn a_slow_resolver_never_holds_up_a_snapshot_or_piles_up() {
    let r = Arc::new(Fake { delay: Duration::from_millis(60), ..Default::default() });
    let names = Names::new(r.clone());
    let all = || (1..=12).map(|i| nb(&format!("10.0.0.{i}"), "02:00:00:00:00:01", "eno1")).collect::<Vec<_>>();
    let t = Instant::now();
    for _ in 0..5 {
        names.add(&mut all(), &lan());
    }
    // a second batch, so the limit has to hold across snapshots
    names.add(&mut [nb("10.0.1.1", "02:00:00:00:00:02", "eno1")], &lan());
    assert!(t.elapsed() < Duration::from_millis(50), "add() doesn't wait: {:?}", t.elapsed());
    until("every lookup", || r.asked.lock().unwrap().len() == 13 && r.now.load(SeqCst) == 0).await;
    assert_eq!(r.asked.lock().unwrap().len(), 13, "one lookup per address, however many snapshots ask");
    assert!(r.peak.load(SeqCst) <= AT_ONCE, "{} at once", r.peak.load(SeqCst));
}

#[tokio::test]
async fn only_private_ipv4_on_the_lan_is_looked_up() {
    let r = Arc::new(Fake::default());
    let mut n = vec![
        nb("203.0.113.5", "02:00:00:00:00:01", "eno1"),   // public
        nb("100.100.1.1", "02:00:00:00:00:02", "eno1"),   // Tailscale's range
        nb("fd00::5", "02:00:00:00:00:03", "eno1"),       // IPv6
        nb("172.19.0.15", "02:00:00:00:00:04", "br-abc"), // a container
        nb("172.16.0.7", "02:00:00:00:00:05", "eno1"),
    ];
    Names::new(r.clone()).add(&mut n, &lan());
    until("the one lookup", || !r.asked.lock().unwrap().is_empty()).await;
    assert_eq!(*r.asked.lock().unwrap(), [Ipv4Addr::new(172, 16, 0, 7)]);
    assert!(n.iter().all(|x| x["name"].is_null() && x["name_src"].is_null()));
}

#[test]
fn names_are_untrusted_text() {
    assert_eq!(clean("printer_2.example.").as_deref(), Some("printer_2.example"));
    assert_eq!(clean("caf\u{e9}-tv").as_deref(), Some("caf\u{e9}-tv"));
    assert_eq!(clean("<img src=x>\u{202e}\u{7}\ntv").as_deref(), Some("imgsrcxtv"));
    assert_eq!(clean(&"a".repeat(300)).unwrap().len(), MAX_NAME);
    for junk in ["", ".", "--", "\u{200b}", "192.168.50.10", "10.50.168.192.in-addr.arpa."] {
        assert_eq!(clean(junk), None, "{junk:?}");
    }
}

/// This PC's real neighbours and resolver. Prints counts only, never names.
#[tokio::test]
#[ignore]
async fn live_names() {
    let m =
        gd_mod_net::NetModule::new(Arc::new(gd_mod_net::Commands)).with_names(Arc::new(gd_mod_net::names::ReverseDns));
    for wait in [0, 5, 15] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let t = Instant::now();
        let v = m.snapshot().await.unwrap();
        let took = t.elapsed();
        let mut store = gd_core::SchemaStore::new();
        store.add_bundle(&serde_json::from_str(gd_mod_net::SCHEMAS).unwrap()).unwrap();
        store.check(&gd_mod_net::schema_id("SnapshotResult"), &v).unwrap();
        let n = v["neighbours"].as_array().unwrap();
        eprintln!("{took:?}: {} neighbours, {} named", n.len(), n.iter().filter(|x| !x["name"].is_null()).count());
    }
}
