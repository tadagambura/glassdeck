#![allow(clippy::unwrap_used)]

//! The services module with fake systemd managers (nothing here starts or
//! stops a real unit), plus one #[ignore] test that only lists the real ones.

use std::sync::{Arc, Mutex};

use gd_core::*;
use gd_mod_services::{Backend, Fail, SCHEMAS, ServicesModule, UnitRow, Verb, merge, protected, schema_id};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    units: Vec<UnitRow>,
    calls: Mutex<Vec<String>>,
    deny: bool,
    down: bool,
}

#[async_trait]
impl Backend for Fake {
    async fn list(&self) -> Result<Vec<UnitRow>, Fail> {
        if self.down {
            return Err(Fail::Other("The name org.freedesktop.systemd1 was not provided".into()));
        }
        Ok(self.units.clone())
    }
    async fn act(&self, verb: Verb, unit: &str) -> Result<(), Fail> {
        if self.deny {
            return Err(Fail::Denied("Interactive authentication required.".into()));
        }
        self.calls.lock().unwrap().push(format!("{verb:?} {unit}"));
        Ok(())
    }
}

fn unit(name: &str, active: &str) -> UnitRow {
    UnitRow {
        name: name.into(),
        description: format!("{name} desc"),
        load: "loaded".into(),
        active: active.into(),
        sub: if active == "active" { "running".into() } else { "dead".into() },
        enabled: Some("enabled".into()),
    }
}

fn system() -> Fake {
    Fake {
        units: vec![unit("nginx.service", "active"), unit("dbus.service", "active"), unit("cups.service", "inactive")],
        ..Fake::default()
    }
}

fn user() -> Fake {
    Fake { units: vec![unit("syncthing.service", "failed")], ..Fake::default() }
}

fn store() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn ctx() -> CallCtx {
    CallCtx::for_test()
}

fn host() -> Host {
    Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "host".into(),
            desktop: DesktopFacts { kind: "gnome".into(), version: None, server: "wayland".into() },
        },
        Value::Null,
    )
}

fn with(sys: Option<Fake>, usr: Option<Fake>) -> (ServicesModule, Option<Arc<Fake>>, Option<Arc<Fake>>) {
    let s = sys.map(Arc::new);
    let u = usr.map(Arc::new);
    let m = ServicesModule::new(s.clone().map(|x| x as Arc<dyn Backend>), u.clone().map(|x| x as Arc<dyn Backend>));
    (m, s, u)
}

#[tokio::test]
async fn list_has_both_managers_and_matches_the_schema() {
    let (m, _, _) = with(Some(system()), Some(user()));
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    assert_eq!(v["buses"], json!({ "system": true, "user": true }));
    let units = v["units"].as_array().unwrap();
    assert_eq!(units.len(), 4);
    let sync = units.iter().find(|u| u["name"] == "syncthing.service").unwrap();
    assert_eq!((sync["bus"].as_str(), sync["active"].as_str()), (Some("user"), Some("failed")));
    assert_eq!(units.iter().find(|u| u["name"] == "dbus.service").unwrap()["protected"], true);
    assert_eq!(units.iter().find(|u| u["name"] == "nginx.service").unwrap()["protected"], false);

    let v = m.call(&ctx(), "list", json!({ "bus": "user" })).await.unwrap();
    assert_eq!(v["units"].as_array().unwrap().len(), 1);
    assert_eq!(v["buses"]["system"], false);
}

#[tokio::test]
async fn actions_reach_the_right_manager() {
    let (m, s, u) = with(Some(system()), Some(user()));
    for (method, verb) in
        [("start", "Start"), ("stop", "Stop"), ("restart", "Restart"), ("enable", "Enable"), ("disable", "Disable")]
    {
        let v = m.call(&ctx(), method, json!({ "name": "nginx.service", "bus": "system" })).await.unwrap();
        store().check(&schema_id("Ok"), &v).unwrap();
        assert_eq!(s.as_ref().unwrap().calls.lock().unwrap().last().unwrap(), &format!("{verb} nginx.service"));
    }
    m.call(&ctx(), "restart", json!({ "name": "syncthing.service", "bus": "user" })).await.unwrap();
    assert_eq!(u.unwrap().calls.lock().unwrap().as_slice(), ["Restart syncthing.service"]);
}

#[tokio::test]
async fn only_listed_units_and_never_stopping_protected_ones() {
    let (m, s, _) = with(Some(system()), Some(user()));
    let e = m.call(&ctx(), "start", json!({ "name": "evil.service", "bus": "system" })).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND);
    let e = m.call(&ctx(), "start", json!({ "name": "syncthing.service", "bus": "system" })).await.unwrap_err();
    assert_eq!(e.code, error::NOT_FOUND, "a user unit isn't on the system bus");
    for method in ["stop", "restart", "disable"] {
        let e = m.call(&ctx(), method, json!({ "name": "dbus.service", "bus": "system" })).await.unwrap_err();
        assert_eq!(e.code, error::BACKEND);
        assert!(e.message.contains("won't stop or disable"), "{}", e.message);
    }
    m.call(&ctx(), "start", json!({ "name": "dbus.service", "bus": "system" })).await.unwrap();
    assert_eq!(s.unwrap().calls.lock().unwrap().as_slice(), ["Start dbus.service"]);
}

#[tokio::test]
async fn polkit_refusals_say_so_plainly() {
    let (m, _, _) = with(Some(Fake { deny: true, ..system() }), None);
    let e = m.call(&ctx(), "stop", json!({ "name": "nginx.service", "bus": "system" })).await.unwrap_err();
    assert_eq!(e.code, error::BACKEND);
    assert!(
        e.message.contains("doesn't let GlassDeck stop nginx.service") && e.message.contains("polkit"),
        "{}",
        e.message
    );
    assert_eq!(e.data.unwrap()["reason"], "polkit");
}

#[tokio::test]
async fn no_buses_is_unsupported_not_a_panic() {
    let m = ServicesModule::new(None, None);
    let caps = m.probe(&host()).await;
    assert_eq!(caps.len(), 1);
    assert_eq!(caps[0].status, CapStatus::Unsupported);
    assert_eq!(m.call(&ctx(), "list", json!({})).await.unwrap_err().code, error::UNSUPPORTED);
    let e = m.call(&ctx(), "start", json!({ "name": "nginx.service", "bus": "system" })).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED);
}

#[tokio::test]
async fn one_manager_down_is_degraded() {
    let (m, _, _) = with(Some(system()), Some(Fake { down: true, ..Fake::default() }));
    let caps = m.probe(&host()).await;
    assert_eq!(caps[0].status, CapStatus::Degraded);
    assert!(caps[0].note.as_deref().unwrap().contains("user manager didn't answer"));
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    assert_eq!(v["buses"], json!({ "system": true, "user": false }));

    let (m, _, _) = with(Some(system()), None);
    assert_eq!(m.probe(&host()).await[0].status, CapStatus::Degraded);
}

#[test]
fn merge_adds_installed_units_and_drops_templates() {
    let rows = merge(
        [unit("a.service", "active"), unit("b.socket", "active"), unit("getty@tty1.service", "active")],
        [
            ("a.service".into(), "enabled".into()),
            ("c.service".into(), "disabled".into()),
            ("getty@.service".into(), "enabled".into()),
        ],
    );
    let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["a.service", "c.service", "getty@tty1.service"]);
    assert_eq!(rows[1].active, "inactive");
    assert_eq!(rows[1].enabled.as_deref(), Some("disabled"));
}

#[test]
fn protected_units() {
    for n in [
        "dbus.service",
        "gdm.service",
        "glassdeckd.service",
        "NetworkManager.service",
        "user@1000.service",
        "tailscaled.service",
    ] {
        assert!(protected(n), "{n}");
    }
    for n in ["nginx.service", "cups.service", "docker.service"] {
        assert!(!protected(n), "{n}");
    }
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-services-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(gd_mod_services::module()).unwrap();
}

#[cfg(unix)]
/// Lists the i7's real services. Read-only: nothing is started or stopped.
#[tokio::test]
#[ignore]
async fn live_systemd_lists() {
    let sys = zbus::Connection::system().await.unwrap();
    let usr = zbus::Connection::session().await.ok();
    let m = ServicesModule::new(
        Some(Arc::new(gd_mod_services::Systemd(sys))),
        usr.map(|c| Arc::new(gd_mod_services::Systemd(c)) as Arc<dyn Backend>),
    );
    let v = m.call(&ctx(), "list", json!({})).await.unwrap();
    store().check(&schema_id("ListResult"), &v).unwrap();
    let units = v["units"].as_array().unwrap();
    eprintln!("{} units, buses {}", units.len(), v["buses"]);
    assert!(units.iter().any(|u| u["name"] == "dbus.service" || u["name"] == "dbus-broker.service"));
}
