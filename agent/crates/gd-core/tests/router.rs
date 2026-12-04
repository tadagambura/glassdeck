#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use gd_core::error::{BACKEND, CONFIRM_REQUIRED, FORBIDDEN, INVALID_PARAMS, METHOD_NOT_FOUND};
use gd_core::*;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const SCHEMAS: &str = r#"{
  "$defs": {
    "empty":   { "$id": "test/empty", "type": "object", "additionalProperties": false },
    "pid":     { "$id": "test/pid", "type": "object", "required": ["pid"],
                 "properties": { "pid": { "type": "integer", "minimum": 1 } }, "additionalProperties": false },
    "okres":   { "$id": "test/ok", "type": "object", "required": ["ok"], "properties": { "ok": { "const": true } } }
  }
}"#;

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "echo",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "test/empty",
        result_schema: "test/ok",
    },
    MethodSpec {
        name: "kill",
        scope: "process.kill",
        risk: Risk::Consequential,
        params_schema: "test/pid",
        result_schema: "test/ok",
    },
    MethodSpec {
        name: "shutdown",
        scope: "power.shutdown",
        risk: Risk::Destructive,
        params_schema: "test/empty",
        result_schema: "test/ok",
    },
    MethodSpec {
        name: "slow",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "test/empty",
        result_schema: "test/ok",
    },
    MethodSpec {
        name: "bad",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "test/empty",
        result_schema: "test/ok",
    },
];

#[derive(Default)]
struct Demo {
    calls: AtomicUsize,
    cancelled: AtomicUsize,
}

#[async_trait]
impl Module for Demo {
    fn id(&self) -> &'static str {
        "demo"
    }
    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        vec![
            Capability::available("demo.echo", 1, &["echo"]),
            Capability::available("demo.gpu", 1, &[]).with_status(CapStatus::Degraded, "NVML isn't installed"),
        ]
    }
    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }
    async fn call(&self, ctx: &CallCtx, method: &str, _params: Value) -> Result<Value, RpcError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match method {
            "slow" => {
                ctx.cancel.cancelled().await;
                self.cancelled.fetch_add(1, Ordering::SeqCst);
                Err(RpcError::backend("cancelled"))
            }
            "bad" => Ok(json!({ "ok": "yes" })),
            _ => Ok(json!({ "ok": true })),
        }
    }
}

fn schemas() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    s
}

fn caller(device: &str, scopes: &[&str]) -> Caller {
    Caller {
        device: DeviceId(device.into()),
        name: format!("{device}-name"),
        scopes: scopes.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(),
        session: SessionId(1),
    }
}

fn setup(dir: &tempfile::TempDir) -> (Router, Arc<Demo>) {
    let demo = Arc::new(Demo::default());
    let mut r =
        Router::new(schemas(), AuditLog::new(dir.path().join("audit.jsonl"))).with_timeout(Duration::from_millis(200));
    r.register(demo.clone()).unwrap();
    (r, demo)
}

fn audit_lines(dir: &tempfile::TempDir) -> Vec<Value> {
    std::fs::read_to_string(dir.path().join("audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

const ALL: &[&str] = &["monitor.read", "process.kill", "power.shutdown"];

#[tokio::test]
async fn unknown_methods_are_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = setup(&dir);
    let c = caller("a", ALL);
    for m in ["nope", "demo.nope", "other.echo", "demo"] {
        let e = r.call(&c, CancellationToken::new(), m, json!({})).await.unwrap_err();
        assert_eq!(e.code, METHOD_NOT_FOUND, "{m}");
    }
}

#[tokio::test]
async fn missing_scope_is_refused_before_the_module_runs() {
    let dir = tempfile::tempdir().unwrap();
    let (r, demo) = setup(&dir);
    let e = r
        .call(&caller("a", &["monitor.read"]), CancellationToken::new(), "demo.kill", json!({ "pid": 5 }))
        .await
        .unwrap_err();
    assert_eq!(e.code, FORBIDDEN);
    assert_eq!(e.data.unwrap()["scope"], "process.kill");
    assert_eq!(demo.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn params_are_checked_against_the_schema() {
    let dir = tempfile::tempdir().unwrap();
    let (r, demo) = setup(&dir);
    let c = caller("a", ALL);
    for bad in [json!({}), json!({ "pid": 0 }), json!({ "pid": "1" }), json!({ "pid": 3, "extra": 1 }), json!([1])] {
        let e = r.call(&c, CancellationToken::new(), "demo.kill", bad.clone()).await.unwrap_err();
        assert_eq!(e.code, INVALID_PARAMS, "{bad}");
    }
    assert_eq!(demo.calls.load(Ordering::SeqCst), 0);
    // null params mean {}
    assert_eq!(r.call(&c, CancellationToken::new(), "demo.echo", Value::Null).await.unwrap(), json!({ "ok": true }));
}

#[tokio::test]
async fn destructive_calls_need_a_matching_single_use_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let (r, demo) = setup(&dir);
    let a = caller("a", ALL);
    let b = caller("b", ALL);
    let token = |e: RpcError| {
        assert_eq!(e.code, CONFIRM_REQUIRED);
        e.data.unwrap()["confirm_token"].as_str().unwrap().to_string()
    };

    let t = token(r.call(&a, CancellationToken::new(), "demo.shutdown", json!({})).await.unwrap_err());
    assert_eq!(demo.calls.load(Ordering::SeqCst), 0);

    // another device can't use it
    let e = r.call(&b, CancellationToken::new(), "demo.shutdown", json!({ "$confirm": t })).await.unwrap_err();
    assert_eq!(e.code, CONFIRM_REQUIRED);
    assert_eq!(demo.calls.load(Ordering::SeqCst), 0);

    // it was consumed by that attempt, so ask again and use it properly
    let t = token(r.call(&a, CancellationToken::new(), "demo.shutdown", json!({})).await.unwrap_err());
    r.call(&a, CancellationToken::new(), "demo.shutdown", json!({ "$confirm": t.clone() })).await.unwrap();
    assert_eq!(demo.calls.load(Ordering::SeqCst), 1);

    // single use
    let e = r.call(&a, CancellationToken::new(), "demo.shutdown", json!({ "$confirm": t })).await.unwrap_err();
    assert_eq!(e.code, CONFIRM_REQUIRED);
    assert_eq!(demo.calls.load(Ordering::SeqCst), 1);

    // a non-string token is a bad request
    let e = r.call(&a, CancellationToken::new(), "demo.shutdown", json!({ "$confirm": 1 })).await.unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
}

#[tokio::test]
async fn consequential_calls_are_audited_and_reads_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = setup(&dir);
    let c = caller("a", ALL);
    r.call(&c, CancellationToken::new(), "demo.echo", json!({})).await.unwrap();
    assert!(audit_lines(&dir).is_empty());

    r.call(&c, CancellationToken::new(), "demo.kill", json!({ "pid": 7_654_321 })).await.unwrap();
    let lines = audit_lines(&dir);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["outcome"], "requested");
    assert_eq!(lines[1]["outcome"], "ok");
    assert_eq!(lines[1]["method"], "demo.kill");
    assert_eq!(lines[1]["device"], "a");
    assert_eq!(lines[1]["risk"], "consequential");
    // params are digested, never stored
    assert!(!std::fs::read_to_string(dir.path().join("audit.jsonl")).unwrap().contains("7654321"));
}

#[tokio::test]
async fn no_audit_log_means_no_consequential_action() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("not-a-dir");
    std::fs::write(&blocker, b"x").unwrap();
    let demo = Arc::new(Demo::default());
    let mut r = Router::new(schemas(), AuditLog::new(blocker.join("audit.jsonl")));
    r.register(demo.clone()).unwrap();
    let e = r.call(&caller("a", ALL), CancellationToken::new(), "demo.kill", json!({ "pid": 2 })).await.unwrap_err();
    assert_eq!(e.code, BACKEND);
    assert_eq!(demo.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn slow_calls_time_out_and_are_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let (r, demo) = setup(&dir);
    let e = r.call(&caller("a", ALL), CancellationToken::new(), "demo.slow", json!({})).await.unwrap_err();
    assert_eq!(e.code, BACKEND);
    assert_eq!(e.message, "That took too long, so GlassDeck stopped waiting.");
    // the module's future is dropped, so it never got to finish
    assert_eq!(demo.cancelled.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn disconnect_cancels_a_running_call() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = setup(&dir);
    let session = CancellationToken::new();
    let s2 = session.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        s2.cancel();
    });
    let e = r.call(&caller("a", ALL), session, "demo.slow", json!({})).await.unwrap_err();
    assert_eq!(e.message, "The deck disconnected.");
}

#[tokio::test]
async fn results_that_break_their_schema_are_not_passed_on() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = setup(&dir);
    let e = r.call(&caller("a", ALL), CancellationToken::new(), "demo.bad", json!({})).await.unwrap_err();
    assert_eq!(e.code, BACKEND);
}

#[tokio::test]
async fn registration_rejects_bad_modules() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, _) = setup(&dir);
    assert!(r.register(Arc::new(Demo::default())).unwrap_err().contains("twice"));

    // a module naming a schema that isn't registered
    let mut bare = Router::new(SchemaStore::new(), AuditLog::new(dir.path().join("a2")));
    assert!(bare.register(Arc::new(Demo::default())).unwrap_err().contains("not registered"));
}

#[tokio::test]
async fn capabilities_are_collected_with_their_status() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = setup(&dir);
    let host = Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "test".into(),
            desktop: DesktopFacts { kind: "gnome".into(), version: Some("50.1".into()), server: "wayland".into() },
        },
        Value::Null,
    );
    let caps = r.capabilities(&host).await;
    assert_eq!(caps.len(), 2);
    assert_eq!(caps[1].status, CapStatus::Degraded);
    assert_eq!(serde_json::to_value(&caps[1]).unwrap()["status"], "degraded");
}

#[test]
fn methods_lists_every_method_with_scope_and_risk() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = setup(&dir);
    let m = r.methods();
    let names: Vec<_> = m.iter().map(|x| x.method.as_str()).collect();
    assert_eq!(names, ["demo.bad", "demo.echo", "demo.kill", "demo.shutdown", "demo.slow"]);
    let v = serde_json::to_value(&m).unwrap();
    assert_eq!(v[3], json!({ "method": "demo.shutdown", "scope": "power.shutdown", "risk": "destructive" }));
    assert_eq!(v[2]["risk"], "consequential");
    assert_eq!(v[1]["risk"], "read");
}
