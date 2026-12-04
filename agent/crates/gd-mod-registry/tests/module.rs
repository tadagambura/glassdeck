#![allow(clippy::unwrap_used)]

//! The registry end to end through the module: unknown keys become pending,
//! approval, persistence across a restart, an IP change, revocation, the
//! recovery window, and every result passes its schema.

use gd_core::*;
use gd_mod_registry::{RegistryModule, SCHEMAS, logic, schema_id};
use serde_json::{Value, json};

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn as_dev(id: &str) -> CallCtx {
    CallCtx { device: DeviceId(id.into()), ..CallCtx::for_test() }
}

fn checkin(host: &str, ip: &str) -> Value {
    json!({
        "hostname": host, "os": "Ubuntu 24.04", "agent_version": "0.1.0",
        "interfaces": [{ "name": "eno1", "kind": "ethernet", "mac": "02:00:00:00:00:01", "addrs": [format!("{ip}/24")], "up": true,
                         "ssid": null, "signal_dbm": null, "speed_mbps": 1000 }],
        "gateway": "192.168.1.254", "subnet": "192.168.1.0/24", "dns": ["192.168.1.254"],
        "services": [{ "name": "glassdeckd", "running": true }],
        "health": { "cpu_pct": 3.0, "memory_pct": 40.0, "uptime_s": 100 },
    })
}

async fn call(m: &RegistryModule, who: &str, method: &str, p: Value) -> Result<Value, RpcError> {
    let s = store();
    let spec = m.methods().iter().find(|x| x.name == method).unwrap();
    s.check(spec.params_schema, &p).unwrap_or_else(|e| panic!("{method} params: {e:?}"));
    let v = m.call(&as_dev(who), method, p).await?;
    s.check(spec.result_schema, &v).unwrap_or_else(|e| panic!("{method} result: {e:?}"));
    Ok(v)
}

#[tokio::test]
async fn off_unless_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let m = RegistryModule::new(dir.path().join("registry"), false, logic::RECOVERY_WINDOW_MS);
    let e = m.call(&as_dev("x"), "list", json!({})).await.unwrap_err();
    assert_eq!(e.code, RpcError::unsupported("registry", "").code);
}

#[tokio::test]
async fn unknown_key_is_pending_until_approved_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registry");
    {
        let m = RegistryModule::new(path.clone(), true, 0);
        let r = call(&m, "key-n95", "checkin", checkin("archie-n95", "192.168.1.30")).await.unwrap();
        assert_eq!(r["trust"], "pending");
        let l = call(&m, "deck", "list", json!({})).await.unwrap();
        let d = &l["devices"][0];
        assert_eq!(d["trust"], "pending");
        assert_eq!(d["claimed"]["hostname"], "archie-n95", "what it says is kept as claimed");
        assert_eq!(d["discrepancies"], json!([]), "a pending device isn't reconciled");
        call(&m, "deck", "approve", json!({ "id": "key-n95" })).await.unwrap();
        call(
            &m,
            "deck",
            "update",
            json!({ "id": "key-n95", "name": "N95", "role": "associate", "parent": "archie",
            "interfaces": [{ "mac": "02:00:00:00:00:01", "name": "eno1", "reserved_ip": "192.168.1.30" }],
            "expectations": [{ "service": "glassdeckd" }] }),
        )
        .await
        .unwrap();
    }
    // a new process on the same files: everything is still there
    let m = RegistryModule::new(path, true, 0);
    let r = call(&m, "key-n95", "checkin", checkin("archie-n95", "192.168.1.30")).await.unwrap();
    assert_eq!(r["trust"], "registered");
    let l = call(&m, "deck", "list", json!({})).await.unwrap();
    let d = &l["devices"][0];
    assert_eq!(d["name"], "N95");
    assert_eq!(d["status"], "online");
    assert_eq!(d["discrepancies"], json!([]));
}

#[tokio::test]
async fn an_ip_change_is_an_event_and_a_discrepancy() {
    let dir = tempfile::tempdir().unwrap();
    let m = RegistryModule::new(dir.path().join("registry"), true, 0);
    call(&m, "k", "checkin", checkin("inspiron", "192.168.1.40")).await.unwrap();
    call(&m, "deck", "approve", json!({ "id": "k" })).await.unwrap();
    call(
        &m,
        "deck",
        "update",
        json!({ "id": "k", "interfaces": [{ "mac": "02:00:00:00:00:01", "reserved_ip": "192.168.1.40" }] }),
    )
    .await
    .unwrap();
    let r = call(&m, "k", "checkin", checkin("inspiron", "192.168.1.99")).await.unwrap();
    assert_eq!(r["events"], json!(["addresses-changed"]));
    let d = call(&m, "deck", "device", json!({ "id": "k" })).await.unwrap();
    assert_eq!(d["device"]["discrepancies"][0]["kind"], "ip-mismatch");
    assert!(d["events"].as_array().unwrap().iter().any(|e| e["kind"] == "addresses-changed"));
}

#[tokio::test]
async fn revoked_key_stays_revoked_and_isnt_updated() {
    let dir = tempfile::tempdir().unwrap();
    let m = RegistryModule::new(dir.path().join("registry"), true, 0);
    call(&m, "k", "checkin", checkin("x", "192.168.1.50")).await.unwrap();
    call(&m, "deck", "revoke", json!({ "id": "k" })).await.unwrap();
    let r = call(&m, "k", "checkin", checkin("x", "192.168.1.51")).await.unwrap();
    assert_eq!(r["trust"], "revoked");
    let d = call(&m, "deck", "device", json!({ "id": "k" })).await.unwrap();
    assert_eq!(
        logic::reported_v4(&d["device"]["observed"])[0].1,
        "192.168.1.50",
        "a revoked key's report isn't stored"
    );
}

#[tokio::test]
async fn a_new_key_claiming_a_registered_name_is_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let m = RegistryModule::new(dir.path().join("registry"), true, 0);
    call(&m, "deck", "update", json!({ "id": "archie", "name": "Archie-MS-7D46", "role": "root" })).await.unwrap();
    let r = call(&m, "evil", "checkin", checkin("archie-ms-7d46", "192.168.1.66")).await.unwrap();
    assert_eq!(r["trust"], "pending");
    assert_eq!(r["events"], json!(["pending", "unknown-key-claims-name"]));
}

#[tokio::test]
async fn registered_by_hand_waits_then_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let started = gd_mod_registry::now_ms();
    let m = RegistryModule::new(dir.path().join("registry"), true, started);
    call(&m, "deck", "update", json!({ "id": "inspiron", "name": "Inspiron" })).await.unwrap();
    let l = m.list_at(started + 1000).await.unwrap();
    assert_eq!(l["recovering"], true);
    assert_eq!(l["devices"][0]["status"], "waiting");
    let l = m.list_at(started + logic::RECOVERY_WINDOW_MS + 1).await.unwrap();
    assert_eq!(l["devices"][0]["status"], "never");
    assert_eq!(l["devices"][0]["discrepancies"][0]["kind"], "missing");
}

#[tokio::test]
async fn bad_updates_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let m = RegistryModule::new(dir.path().join("registry"), true, 0);
    assert!(m.call(&as_dev("d"), "update", json!({ "id": "nameless" })).await.is_err(), "a new device needs a name");
    m.call(&as_dev("d"), "update", json!({ "id": "a", "name": "A" })).await.unwrap();
    assert!(m.call(&as_dev("d"), "update", json!({ "id": "a", "parent": "a" })).await.is_err());
    assert!(m
        .call(&as_dev("d"), "update", json!({ "id": "a", "interfaces": [{ "mac": "02:00:00:00:00:09", "reserved_ip": "1.1.1.1", "static_ip": "1.1.1.2" }] }))
        .await
        .is_err());
    assert_eq!(schema_id("ListResult"), "urn:glassdeck:v1:registry:ListResult");
}

#[tokio::test]
async fn dhcp_plan_needs_the_pool_then_proposes() {
    let dir = tempfile::tempdir().unwrap();
    let m = RegistryModule::new(dir.path().join("registry"), true, 0);
    let mut c = checkin("archie-n95", "192.168.1.30");
    c["controller"] = json!(true);
    c["neighbours"] = json!(["192.168.1.2", "192.168.1.3"]);
    call(&m, "n95", "checkin", c).await.unwrap();
    call(&m, "deck", "approve", json!({ "id": "n95" })).await.unwrap();
    call(&m, "deck", "update", json!({ "id": "n95", "interfaces": [{ "mac": "02:00:00:00:00:01", "name": "eno1" }] }))
        .await
        .unwrap();
    let p = call(&m, "deck", "dhcp_plan", json!({})).await.unwrap();
    assert_eq!(p["ok"], false);
    assert!(p["reason"].as_str().unwrap().contains("pool"));
    let p = call(&m, "deck", "dhcp_plan", json!({ "pool_start": "192.168.1.64", "pool_end": "192.168.1.253" }))
        .await
        .unwrap();
    assert_eq!(p["ok"], true);
    assert_eq!(p["proposals"][0]["ip"], "192.168.1.1", "free: below the pool, not the gateway (.254), not in use");
    // the pool is remembered
    assert_eq!(call(&m, "deck", "dhcp_plan", json!({})).await.unwrap()["ok"], true);
}
