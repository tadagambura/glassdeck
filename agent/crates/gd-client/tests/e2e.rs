//! End to end over real TLS on 127.0.0.1: pairing, calls, subscriptions,
//! refusals, revocation, rate limits.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use futures::stream::BoxStream;
use gd_client::{Client, ClientError, Options, PairedHost, pair};
use gd_core::error::{CONFIRM_REQUIRED, FORBIDDEN, RATE_LIMITED};
use gd_core::*;
use gd_net::{DeviceStore, Identity, Limits, Pairing, Server};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const SCHEMAS: &str = r#"{ "$defs": {
  "empty": { "$id": "t/empty", "type": "object", "additionalProperties": false },
  "msg":   { "$id": "t/msg", "type": "object", "required": ["text"], "properties": { "text": { "type": "string", "maxLength": 100 } }, "additionalProperties": false },
  "any":   { "$id": "t/any" },
  "tick":  { "$id": "t/tick", "type": "object", "required": ["n"], "properties": { "n": { "type": "integer" } } }
} }"#;

static METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "watch",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "t/empty",
        result_schema: "t/any",
    },
    MethodSpec {
        name: "echo",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "t/msg",
        result_schema: "t/any",
    },
    MethodSpec {
        name: "icon",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "t/empty",
        result_schema: "t/any",
    },
    MethodSpec { name: "upload", scope: "audio", risk: Risk::Benign, params_schema: "t/empty", result_schema: "t/any" },
    MethodSpec {
        name: "shutdown",
        scope: "power.shutdown",
        risk: Risk::Destructive,
        params_schema: "t/empty",
        result_schema: "t/any",
    },
];
static TOPICS: &[TopicSpec] =
    &[TopicSpec { name: "tick", scope: "monitor.read", schema: "t/tick", min_interval_ms: 10 }];

#[derive(Default)]
struct Demo {
    uploaded: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

const ICON: &[u8] = b"\x89PNG fake icon bytes";

#[async_trait]
impl Module for Demo {
    fn id(&self) -> &'static str {
        "demo"
    }
    async fn probe(&self, _host: &Host) -> Vec<Capability> {
        vec![Capability::available("demo.echo", 1, &["echo"])]
    }
    fn methods(&self) -> &'static [MethodSpec] {
        METHODS
    }
    fn topics(&self) -> &'static [TopicSpec] {
        TOPICS
    }
    async fn call(&self, ctx: &CallCtx, method: &str, params: Value) -> Result<Value, RpcError> {
        Ok(match method {
            "echo" => json!({ "text": params["text"] }),
            "watch" => {
                let blobs = ctx.blobs.as_ref().ok_or_else(|| RpcError::backend("no blobs"))?;
                let handler: gd_core::StreamHandler = Box::new(|mut conn: gd_core::StreamConn| {
                    Box::pin(async move {
                        for n in 1u8..=3 {
                            let _ = conn.out.send(vec![2, n]).await;
                        }
                        // echo one input message, then wait for the deck to hang up
                        if let Some(t) = conn.input.recv().await {
                            let _ = conn.out.send(format!("echo:{t}").into_bytes()).await;
                            // a video key frame of a busy 1080p screen: well over the 64 KiB RPC limit
                            let _ = conn.out.send(vec![2; 200_000]).await;
                        }
                        conn.closed.cancelled().await;
                    })
                });
                json!({ "stream": blobs.stream(&ctx.device, handler)? })
            }
            "icon" => {
                let blobs = ctx.blobs.as_ref().ok_or_else(|| RpcError::backend("no blobs"))?;
                json!({ "icon": blobs.offer(&ctx.device, "image/png", ICON.to_vec())? })
            }
            "upload" => {
                let blobs = ctx.blobs.as_ref().ok_or_else(|| RpcError::backend("no blobs"))?;
                let slot = self.uploaded.clone();
                let done: BlobSink = Box::new(move |bytes| {
                    Box::pin(async move {
                        if bytes.starts_with(b"bad") {
                            return Err("That isn't a sound file.".to_string());
                        }
                        *slot.lock().unwrap() = Some(bytes);
                        Ok(())
                    })
                });
                json!({ "upload": blobs.accept(&ctx.device, 1000, done)? })
            }
            _ => json!({ "done": true }),
        })
    }
    async fn subscribe(&self, _ctx: &CallCtx, _topic: &str, _p: Value) -> Result<BoxStream<'static, Value>, RpcError> {
        Ok(Box::pin(futures::stream::iter((1..=3).map(|n| json!({ "n": n })))))
    }
}

struct Rig {
    addr: String,
    server: Arc<Server>,
    devices: Arc<DeviceStore>,
    pairing: Arc<Pairing>,
    uploaded: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    _dir: tempfile::TempDir,
    _stop: tokio_util::sync::DropGuard,
}

async fn rig(limits: Limits) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut schemas = SchemaStore::new();
    schemas.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    let blobs = Arc::new(gd_core::blob::MemoryBlobs::new());
    let mut router = Router::new(schemas, AuditLog::new(dir.path().join("audit.jsonl"))).with_blobs(blobs.clone());
    let demo = Demo::default();
    let uploaded = demo.uploaded.clone();
    router.register(Arc::new(demo)).unwrap();
    let host = Host::without_buses(
        HostFacts {
            os: "linux".into(),
            os_version: None,
            hostname: "test-host".into(),
            desktop: DesktopFacts { kind: "none".into(), version: None, server: "none".into() },
        },
        Value::Null,
    );
    let devices = Arc::new(DeviceStore::in_memory());
    let pairing = Arc::new(Pairing::new());
    let server = Server::new(
        Identity::generate("host").unwrap(),
        Arc::new(host),
        Arc::new(router),
        devices.clone(),
        pairing.clone(),
        blobs,
        limits,
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let stop = CancellationToken::new();
    tokio::spawn(server.clone().serve(listener, stop.clone()));
    Rig { addr, server, devices, pairing, uploaded, _dir: dir, _stop: stop.drop_guard() }
}

/// Opens a pairing window and approves the first request if its words match `expect`.
fn approve_next(rig: &Rig, approve: bool) -> (String, tokio::task::JoinHandle<Option<[String; 4]>>) {
    let mut w = rig.pairing.open(Duration::from_secs(60));
    let code = w.code.clone();
    let h = tokio::spawn(async move {
        let req = w.requests.recv().await?;
        let words = req.words.clone();
        let _ = req.answer.send(approve);
        // keep the window's receiver alive until the deck has its answer
        tokio::time::sleep(Duration::from_millis(200)).await;
        Some(words)
    });
    (code, h)
}

async fn paired(rig: &Rig) -> (Identity, PairedHost) {
    let deck = Identity::generate("deck").unwrap();
    let (code, owner) = approve_next(rig, true);
    let mut seen = None;
    let host = pair(&rig.addr, &code, "EliteBook", &deck, async |w| {
        seen = Some(w);
        true
    })
    .await
    .unwrap();
    assert_eq!(owner.await.unwrap().unwrap(), seen.unwrap(), "both screens show the same words");
    (deck, host)
}

#[tokio::test]
async fn pair_then_call_and_subscribe() {
    let rig = rig(Limits::default()).await;
    let (deck, host) = paired(&rig).await;
    assert_eq!(host.id, rig.server.host_id());
    assert_eq!(host.name, "test-host");
    let dev = rig.devices.get(deck.id()).unwrap();
    assert_eq!(dev.name, "EliteBook");
    assert!(dev.scopes.contains("monitor.read") && !dev.scopes.contains("power.shutdown"));
    assert!(!rig.pairing.is_open(), "a successful pairing closes the window");

    let c = Client::connect(&host, &deck, Options::default()).await.unwrap();
    let hello = c.hello().await.unwrap();
    assert_eq!(hello["host"]["id"], host.id.as_str());
    assert_eq!(hello["capabilities"][0]["id"], "demo.echo");
    assert_eq!(hello["device"]["name"], "EliteBook");
    // each method's risk, so the deck knows how to confirm it
    let methods = hello["methods"].as_array().unwrap();
    let shutdown = methods.iter().find(|m| m["method"] == "demo.shutdown").unwrap();
    assert_eq!(shutdown["risk"], "destructive");
    assert_eq!(shutdown["scope"], "power.shutdown");
    assert!(methods.iter().any(|m| m["method"] == "demo.upload" && m["risk"] == "benign"));

    assert_eq!(c.call("demo.echo", json!({ "text": "hi" })).await.unwrap(), json!({ "text": "hi" }));

    let mut sub = c.subscribe("demo.tick", json!({})).await.unwrap();
    for n in 1..=3 {
        assert_eq!(sub.events.recv().await.unwrap(), json!({ "n": n }));
    }
    assert!(sub.events.recv().await.is_none(), "the stream ended");
}

#[tokio::test]
async fn scopes_and_confirmation_over_the_network() {
    let rig = rig(Limits::default()).await;
    let (deck, host) = paired(&rig).await;
    let c = Client::connect(&host, &deck, Options::default()).await.unwrap();

    let e = c.call("demo.shutdown", json!({})).await.unwrap_err();
    assert!(matches!(e, ClientError::Rpc(ref r) if r.code == FORBIDDEN), "{e:?}");

    rig.devices.grant(deck.id(), &["power.shutdown".into()]).unwrap();
    let ClientError::Rpc(e) = c.call("demo.shutdown", json!({})).await.unwrap_err() else { panic!() };
    assert_eq!(e.code, CONFIRM_REQUIRED);
    let token = e.data.unwrap()["confirm_token"].as_str().unwrap().to_string();
    assert_eq!(c.call("demo.shutdown", json!({ "$confirm": token })).await.unwrap(), json!({ "done": true }));
}

#[tokio::test]
async fn wrong_codes_close_the_window() {
    let rig = rig(Limits::default()).await;
    let (code, _owner) = approve_next(&rig, true);
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let deck = Identity::generate("deck").unwrap();
    for _ in 0..3 {
        let e = pair(&rig.addr, wrong, "x", &deck, async |_| true).await.unwrap_err();
        assert!(e.to_string().contains("Wrong code"), "{e}");
    }
    let e = pair(&rig.addr, &code, "x", &deck, async |_| true).await.unwrap_err();
    assert!(matches!(e, ClientError::Refused(ref m) if m.contains("No pairing window")), "{e:?}");
    assert!(rig.devices.list().is_empty());
}

#[tokio::test]
async fn the_deck_saying_no_wins_over_the_owners_yes() {
    let rig = rig(Limits::default()).await;
    for delay_ms in [0, 300] {
        let (code, _owner) = approve_next(&rig, true);
        let deck = Identity::generate("deck").unwrap();
        let e = pair(&rig.addr, &code, "x", &deck, async |_| {
            // answer both before and after the owner's yes has arrived
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            false
        })
        .await
        .unwrap_err();
        assert!(e.to_string().contains("didn't match"), "{e}");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(rig.devices.list().is_empty(), "nothing stored (delay {delay_ms})");
    }
}

#[tokio::test]
async fn the_owner_can_say_no() {
    let rig = rig(Limits::default()).await;
    let (code, _owner) = approve_next(&rig, false);
    let deck = Identity::generate("deck").unwrap();
    let e = pair(&rig.addr, &code, "x", &deck, async |_| true).await.unwrap_err();
    assert!(e.to_string().contains("Not approved"), "{e}");
    assert!(rig.devices.list().is_empty());
}

#[tokio::test]
async fn no_window_no_pairing() {
    let rig = rig(Limits::default()).await;
    let deck = Identity::generate("deck").unwrap();
    let e = pair(&rig.addr, "123456", "x", &deck, async |_| true).await.unwrap_err();
    assert!(matches!(e, ClientError::Refused(_)), "{e:?}");
}

#[tokio::test]
async fn unpaired_decks_and_impostor_hosts_are_refused() {
    let first = rig(Limits::default()).await;
    let (_deck, host) = paired(&first).await;

    // a deck the host doesn't know
    let stranger = Identity::generate("stranger").unwrap();
    let e = Client::connect(&host, &stranger, Options::default()).await.err().unwrap();
    assert!(matches!(e, ClientError::Refused(ref m) if m.contains("isn't paired")), "{e:?}");

    // the right deck, but the host isn't the one it pinned
    let other = rig(Limits::default()).await;
    let fake = PairedHost { id: host.id.clone(), name: host.name.clone(), addr: other.addr.clone() };
    let e = Client::connect(&fake, &_deck, Options::default()).await.err().unwrap();
    assert!(matches!(e, ClientError::Connect(ref m) if m.contains("not the paired PC")), "{e:?}");
}

#[tokio::test]
async fn revoking_ends_the_session() {
    let rig = rig(Limits::default()).await;
    let (deck, host) = paired(&rig).await;
    let c = Client::connect(&host, &deck, Options::default()).await.unwrap();
    c.hello().await.unwrap();
    rig.devices.revoke(deck.id()).unwrap();
    rig.server.disconnect_device(deck.id());
    tokio::time::timeout(Duration::from_secs(2), c.closed().cancelled()).await.unwrap();
    assert!(Client::connect(&host, &deck, Options::default()).await.is_err());
}

#[tokio::test]
async fn quiet_sessions_close_and_pings_keep_them_open() {
    let limits = Limits { idle_timeout: Duration::from_millis(400), ..Limits::default() };
    let rig = rig(limits).await;
    let (deck, host) = paired(&rig).await;

    let pinging =
        Client::connect(&host, &deck, Options { ping_every: Duration::from_millis(100), ..Options::default() })
            .await
            .unwrap();
    let silent = Client::connect(&host, &deck, Options { ping_every: Duration::from_secs(60), ..Options::default() })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), silent.closed().cancelled()).await.unwrap();
    assert!(!pinging.closed().is_cancelled());
    pinging.hello().await.unwrap();
}

#[tokio::test]
async fn a_session_cut_off_silently_ends() {
    let rig = rig(Limits::default()).await;
    let (deck, mut host) = paired(&rig).await;
    // a relay that stops carrying data but never closes, like a lost network
    let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let to = std::mem::replace(&mut host.addr, relay.local_addr().unwrap().to_string());
    let cut = tokio_util::sync::CancellationToken::new();
    let c2 = cut.clone();
    tokio::spawn(async move {
        let (mut a, _) = relay.accept().await.unwrap();
        let mut b = tokio::net::TcpStream::connect(to).await.unwrap();
        tokio::select! {
            () = c2.cancelled() => std::future::pending::<()>().await,
            _ = tokio::io::copy_bidirectional(&mut a, &mut b) => {}
        }
    });
    let opts = Options {
        ping_every: Duration::from_millis(50),
        ping_timeout: Duration::from_millis(500),
        ..Options::default()
    };
    let c = Client::connect(&host, &deck, opts).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(!c.closed().is_cancelled(), "answered pings keep it");
    assert!(c.check(Duration::from_secs(2)).await);
    cut.cancel();
    // asked as the network goes: the PC never refused, so the deck may ask again
    let asked = c.subscribe("demo.tick", json!({})).await;
    assert!(matches!(asked, Err(gd_client::ClientError::Closed)), "{:?}", asked.err());
    tokio::time::timeout(Duration::from_secs(3), c.closed().cancelled()).await.expect("noticed");
    assert!(!c.check(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn bursts_are_rate_limited() {
    let limits = Limits { rate_burst: 5.0, rate_per_sec: 1.0, ..Limits::default() };
    let rig = rig(limits).await;
    let (deck, host) = paired(&rig).await;
    let c = Client::connect(&host, &deck, Options { ping_every: Duration::from_secs(60), ..Options::default() })
        .await
        .unwrap();
    let mut limited = 0;
    for _ in 0..10 {
        if let Err(ClientError::Rpc(e)) = c.call("demo.echo", json!({ "text": "x" })).await {
            assert_eq!(e.code, RATE_LIMITED);
            limited += 1;
        }
    }
    assert!(limited >= 4, "{limited}");
}

#[tokio::test]
async fn blobs_download_and_upload_once_per_token() {
    let rig = rig(Limits::default()).await;
    let (deck, host) = paired(&rig).await;
    let c = Client::connect(&host, &deck, Options::default()).await.unwrap();

    let r = c.call("demo.icon", json!({})).await.unwrap();
    let path = r["icon"]["path"].as_str().unwrap().to_string();
    assert_eq!(r["icon"]["expires_s"], 60);
    let (mime, bytes) = c.get_blob(&path).await.unwrap();
    assert_eq!((mime.as_str(), bytes.as_slice()), ("image/png", ICON));
    let e = c.get_blob(&path).await.unwrap_err();
    assert!(e.to_string().contains("already used"), "{e}");

    // another paired deck can't use this deck's token
    let path = c.call("demo.icon", json!({})).await.unwrap()["icon"]["path"].as_str().unwrap().to_string();
    let (deck2, host2) = paired(&rig).await;
    let c2 = Client::connect(&host2, &deck2, Options::default()).await.unwrap();
    assert!(c2.get_blob(&path).await.is_err());
    assert!(c.get_blob(&path).await.is_ok(), "still there for its owner");

    let up = |r: Value| r["upload"]["path"].as_str().unwrap().to_string();
    c.put_blob(&up(c.call("demo.upload", json!({})).await.unwrap()), b"RIFF sound").await.unwrap();
    assert_eq!(rig.uploaded.lock().unwrap().as_deref(), Some(&b"RIFF sound"[..]));

    let e = c.put_blob(&up(c.call("demo.upload", json!({})).await.unwrap()), &[0u8; 1001]).await.unwrap_err();
    assert!(e.to_string().contains("too big"), "{e}");
    let e = c.put_blob(&up(c.call("demo.upload", json!({})).await.unwrap()), b"bad data").await.unwrap_err();
    assert!(e.to_string().contains("isn't a sound file"), "{e}");
    // a GET on an upload link is refused
    let p = up(c.call("demo.upload", json!({})).await.unwrap());
    assert!(c.get_blob(&p).await.unwrap_err().to_string().contains("Wrong method"));
}

#[tokio::test]
async fn streams_carry_frames_out_and_input_in() {
    let rig = rig(Limits::default()).await;
    let (deck, host) = paired(&rig).await;
    let c = Client::connect(&host, &deck, Options::default()).await.unwrap();
    let path = c.call("demo.watch", json!({})).await.unwrap()["stream"]["path"].as_str().unwrap().to_string();
    assert!(path.starts_with("/v1/stream/"));

    let mut s = c.open_stream(&path).await.unwrap();
    for n in 1u8..=3 {
        assert_eq!(s.messages.recv().await.unwrap(), vec![2, n]);
    }
    s.input.send("hi".into()).await.unwrap();
    assert_eq!(s.messages.recv().await.unwrap(), b"echo:hi");
    // a big frame arrives whole and doesn't end the stream (it did: 64 KiB cap)
    assert_eq!(s.messages.recv().await.unwrap().len(), 200_000);
    assert!(!s.closed.is_cancelled());
    assert!(c.open_stream(&path).await.is_err(), "single use");

    // revoking the deck closes its streams too
    let path = c.call("demo.watch", json!({})).await.unwrap()["stream"]["path"].as_str().unwrap().to_string();
    let s2 = c.open_stream(&path).await.unwrap();
    rig.devices.revoke(deck.id()).unwrap();
    rig.server.disconnect_device(deck.id());
    tokio::time::timeout(Duration::from_secs(2), s2.closed.cancelled()).await.unwrap();
    s.close();
}
