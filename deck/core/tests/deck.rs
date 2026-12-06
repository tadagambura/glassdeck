//! The deck against a real agent transport on 127.0.0.1: pairing with the
//! words, calls, subscriptions across a dropped session, forgetting a PC.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use futures::stream::BoxStream;
use gd_core::*;
use gd_deck::{Deck, EVENT, Emit, Options, PAIR_WORDS, Store};
use gd_net::{DeviceStore, Identity, Limits, Pairing, Server};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const SCHEMAS: &str = r#"{ "$defs": {
  "msg":  { "$id": "t/msg", "type": "object", "required": ["text"], "properties": { "text": { "type": "string" } } },
  "any":  { "$id": "t/any" },
  "empty": { "$id": "t/empty", "type": "object" },
  "tick": { "$id": "t/tick", "type": "object", "required": ["n"], "properties": { "n": { "type": "integer" } } }
} }"#;

static METHODS: &[MethodSpec] = &[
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
    MethodSpec {
        name: "upload",
        scope: "monitor.read",
        risk: Risk::Benign,
        params_schema: "t/empty",
        result_schema: "t/any",
    },
    MethodSpec {
        name: "watch",
        scope: "monitor.read",
        risk: Risk::Read,
        params_schema: "t/empty",
        result_schema: "t/any",
    },
];

const ICON: &[u8] = b"\x89PNG fake icon bytes";
static TOPICS: &[TopicSpec] = &[
    TopicSpec { name: "three", scope: "monitor.read", schema: "t/tick", min_interval_ms: 10 },
    TopicSpec { name: "forever", scope: "monitor.read", schema: "t/tick", min_interval_ms: 10 },
];

struct Demo;

#[async_trait::async_trait]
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
        let blobs = || ctx.blobs.as_ref().ok_or_else(|| RpcError::backend("no blobs"));
        Ok(match method {
            "icon" => json!(blobs()?.offer(&ctx.device, "image/png", ICON.to_vec())?),
            "upload" => {
                let done: gd_core::blob::BlobSink = Box::new(|bytes| {
                    Box::pin(async move {
                        if bytes.starts_with(b"bad") { Err("That isn't a sound file.".to_string()) } else { Ok(()) }
                    })
                });
                json!(blobs()?.accept(&ctx.device, 1000, done)?)
            }
            "watch" => {
                // three frames, then echo input until the deck hangs up; {"end": true}: the PC says bye and ends it
                let end = params["end"].as_bool().unwrap_or(false);
                let handler: gd_core::StreamHandler = Box::new(move |mut conn: gd_core::StreamConn| {
                    Box::pin(async move {
                        for n in 1u8..=3 {
                            let _ = conn.out.send(vec![2, n]).await;
                        }
                        if end {
                            let _ = conn.out.send(b"\x05{\"reason\":\"stopped on the PC\"}".to_vec()).await;
                            return;
                        }
                        loop {
                            tokio::select! {
                                t = conn.input.recv() => match t {
                                    Some(t) => { let _ = conn.out.send(format!("echo:{t}").into_bytes()).await; }
                                    None => return,
                                },
                                () = conn.closed.cancelled() => return,
                            }
                        }
                    })
                });
                json!(blobs()?.stream(&ctx.device, handler)?)
            }
            _ => json!({ "text": params["text"] }),
        })
    }
    async fn subscribe(&self, _ctx: &CallCtx, topic: &str, _p: Value) -> Result<BoxStream<'static, Value>, RpcError> {
        if topic == "three" {
            return Ok(Box::pin(futures::stream::iter((1..=3).map(|n| json!({ "n": n })))));
        }
        Ok(Box::pin(futures::stream::unfold(0, |n| async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Some((json!({ "n": n }), n + 1))
        })))
    }
}

struct Rig {
    addr: String,
    server: Arc<Server>,
    devices: Arc<DeviceStore>,
    pairing: Arc<Pairing>,
    _stop: tokio_util::sync::DropGuard,
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut schemas = SchemaStore::new();
    schemas.add_bundle(&serde_json::from_str(SCHEMAS).unwrap()).unwrap();
    let blobs = Arc::new(gd_core::blob::MemoryBlobs::new());
    let mut router = Router::new(schemas, AuditLog::new(dir.path().join("audit.jsonl"))).with_blobs(blobs.clone());
    router.register(Arc::new(Demo)).unwrap();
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
        Limits::default(),
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let stop = CancellationToken::new();
    tokio::spawn(server.clone().serve(listener, stop.clone()));
    Rig { addr, server, devices, pairing, _stop: stop.drop_guard() }
}

/// Collects what the deck would send to the web view.
struct Events(mpsc::UnboundedSender<(String, Value)>);
impl Emit for Events {
    fn emit(&self, event: &str, payload: Value) {
        let _ = self.0.send((event.to_string(), payload));
    }
}

fn open(dir: &std::path::Path) -> (Arc<Deck>, mpsc::UnboundedReceiver<(String, Value)>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let deck = Deck::open(Store::new(dir), "EliteBook", Arc::new(Events(tx)), Options::default()).unwrap();
    (deck, rx)
}

async fn next(rx: &mut mpsc::UnboundedReceiver<(String, Value)>) -> (String, Value) {
    tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.expect("an event in time").unwrap()
}

/// Pairs, answering the words with `matches`, while the PC's owner approves.
async fn pair(
    rig: &Rig,
    deck: &Arc<Deck>,
    rx: &mut mpsc::UnboundedReceiver<(String, Value)>,
    matches: bool,
) -> Result<gd_deck::HostView, gd_deck::DeckError> {
    let mut w = rig.pairing.open(Duration::from_secs(60));
    let code = w.code.clone();
    let (go, wait) = tokio::sync::oneshot::channel::<()>();
    let owner = tokio::spawn(async move {
        let req = w.requests.recv().await?;
        // a person reads both screens before answering
        let _ = wait.await;
        let words = req.words.clone();
        let _ = req.answer.send(true);
        tokio::time::sleep(Duration::from_millis(200)).await;
        Some(words)
    });
    let d = deck.clone();
    let addr = rig.addr.clone();
    let job = tokio::spawn(async move { d.pair(&addr, &code, "EliteBook").await });
    let (ev, p) = next(rx).await;
    assert_eq!(ev, PAIR_WORDS);
    assert_eq!(p["words"].as_array().unwrap().len(), 4);
    let r = if matches {
        assert!(deck.confirm_pair(true));
        assert_eq!(next(rx).await, (gd_deck::PAIR_STATUS.to_string(), json!({ "stage": "approve_on_pc" })));
        let _ = go.send(());
        job.await.unwrap()
    } else {
        // the owner says yes first; the deck's no must still stop it
        let _ = go.send(());
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(deck.confirm_pair(false));
        let r = job.await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        r
    };
    if r.is_ok() {
        let owner_words = owner.await.unwrap().unwrap();
        assert_eq!(p["words"], json!(owner_words), "both screens showed the same words");
    }
    r
}

#[tokio::test]
async fn pair_call_subscribe_and_survive_a_dropped_session() {
    let rig = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let (deck, mut rx) = open(dir.path());
    assert!(deck.hosts().is_empty());

    let host = pair(&rig, &deck, &mut rx, true).await.unwrap();
    assert_eq!(host.id, rig.server.host_id());
    assert_eq!(host.name, "test-host");
    assert_eq!(rig.devices.get(deck.device_id()).unwrap().name, "EliteBook");

    assert_eq!(deck.call(&host.id, "demo.echo", json!({ "text": "hi" })).await.unwrap(), json!({ "text": "hi" }));
    assert!(deck.hosts()[0].online);
    // blobs: a download, an upload, the PC's refusal, and a path that isn't a blob
    let icon = deck.call(&host.id, "demo.icon", json!({})).await.unwrap();
    let (mime, bytes) = deck.get_blob(&host.id, icon["path"].as_str().unwrap()).await.unwrap();
    assert_eq!((mime.as_str(), bytes.as_slice()), ("image/png", ICON));
    let up = deck.call(&host.id, "demo.upload", json!({})).await.unwrap();
    deck.put_blob(&host.id, up["path"].as_str().unwrap(), b"RIFF fine").await.unwrap();
    let up = deck.call(&host.id, "demo.upload", json!({})).await.unwrap();
    let e = deck.put_blob(&host.id, up["path"].as_str().unwrap(), b"bad bytes").await.unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("refused", "That isn't a sound file."));
    for bad in ["/v1/rpc", "/v1/blob/", "/v1/blob/../x", "https://evil/v1/blob/a"] {
        assert_eq!(deck.get_blob(&host.id, bad).await.unwrap_err().kind, "rpc", "{bad}");
    }

    // streams: frames in, input out, both ways of ending
    let (tx, mut got) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
    let watch = deck.call(&host.id, "demo.watch", json!({})).await.unwrap();
    let (t1, t2) = (tx.clone(), tx.clone());
    let s = deck
        .stream_open(
            &host.id,
            watch["path"].as_str().unwrap(),
            move |m| drop(t1.send(Some(m))),
            move || drop(t2.send(None)),
        )
        .await
        .unwrap();
    let mut recv = async || tokio::time::timeout(Duration::from_secs(5), got.recv()).await.unwrap().unwrap();
    for n in 1u8..=3 {
        assert_eq!(recv().await, Some(vec![2, n]));
    }
    deck.stream_send(&s, r#"{"t":"keyframe"}"#.into()).await.unwrap();
    assert_eq!(recv().await, Some(br#"echo:{"t":"keyframe"}"#.to_vec()));
    deck.stream_close(&s);
    assert_eq!(deck.stream_send(&s, "x".into()).await.unwrap_err().kind, "closed");
    let ended = deck.call(&host.id, "demo.watch", json!({ "end": true })).await.unwrap();
    let t3 = tx.clone();
    deck.stream_open(
        &host.id,
        ended["path"].as_str().unwrap(),
        move |m| drop(t3.send(Some(m))),
        move || drop(tx.send(None)),
    )
    .await
    .unwrap();
    for n in 1u8..=3 {
        assert_eq!(recv().await, Some(vec![2, n]), "everything the PC sent before ending it arrives");
    }
    assert_eq!(recv().await.unwrap()[0], 5, "the bye comes through");
    assert_eq!(recv().await, None, "then the end, once; the closed stream above never reported one");
    let reused = deck.stream_open(&host.id, watch["path"].as_str().unwrap(), |_| (), || ()).await;
    assert!(reused.is_err(), "single use");
    assert_eq!(deck.stream_open(&host.id, "/v1/blob/abc", |_| (), || ()).await.unwrap_err().kind, "rpc");

    assert!(!deck.hosts()[0].can_wake, "no MAC known before a hello that has one");
    assert!(deck.wake(&host.id).is_err());
    rig.server.set_wake_macs(vec!["02:00:00:00:00:01".into(), "not-a-mac".into()]);
    assert_eq!(deck.hello(&host.id).await.unwrap()["device"]["name"], "EliteBook");
    assert!(deck.hosts()[0].can_wake, "hello's host.macs are remembered");
    let saved = gd_deck::Store::new(dir.path()).hosts().unwrap();
    assert_eq!(saved[0].macs, ["02:00:00:00:00:01"], "kept on disk, bad ones dropped");

    // a stream the PC finishes
    let sub = deck.subscribe(&host.id, "demo.three", json!({})).await.unwrap();
    for n in 1..=3 {
        assert_eq!(next(&mut rx).await, (EVENT.to_string(), json!({ "sub": sub, "data": { "n": n } })));
    }
    assert_eq!(next(&mut rx).await.1, json!({ "sub": sub, "ended": true }));

    // a stream that outlives the session it started on
    let sub = deck.subscribe(&host.id, "demo.forever", json!({})).await.unwrap();
    assert_eq!(next(&mut rx).await.1["data"]["n"], 0);
    rig.server.disconnect_device(deck.device_id());
    let mut saw = Vec::new();
    loop {
        let (_, p) = next(&mut rx).await;
        assert_eq!(p["sub"], sub.as_str());
        if let Some(s) = p["status"].as_str() {
            saw.push(s.to_string());
            if s == "live" {
                break;
            }
        }
    }
    assert_eq!(saw, ["reconnecting", "live"]);
    assert_eq!(next(&mut rx).await.1["data"]["n"], 0, "a fresh stream on the new session");

    deck.unsubscribe(&sub);
    tokio::time::sleep(Duration::from_millis(150)).await;
    while let Ok((_, p)) = rx.try_recv() {
        assert!(p.get("data").is_some(), "only data that was already on its way: {p}");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(rx.try_recv().is_err(), "nothing after unsubscribing");

    // the registry and the key survive a restart
    drop(deck);
    let (deck, _rx) = open(dir.path());
    assert_eq!(deck.hosts().len(), 1);
    assert_eq!(deck.call(&host.id, "demo.echo", json!({ "text": "again" })).await.unwrap()["text"], "again");

    deck.forget(&host.id).unwrap();
    assert!(deck.hosts().is_empty());
    let e = deck.call(&host.id, "demo.echo", json!({ "text": "x" })).await.unwrap_err();
    assert_eq!(e.kind, "unknown_host");
    assert!(open(dir.path()).0.hosts().is_empty(), "forgetting is saved");
}

#[tokio::test]
async fn words_that_do_not_match_stop_pairing() {
    let rig = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let (deck, mut rx) = open(dir.path());
    let e = pair(&rig, &deck, &mut rx, false).await.unwrap_err();
    assert_eq!(e.kind, "pairing");
    assert!(deck.hosts().is_empty());
    assert!(rig.devices.list().is_empty(), "{e:?} {:?}", rig.devices.list());
    assert!(!deck.confirm_pair(true), "nothing is waiting any more");
}

#[tokio::test]
async fn errors_reach_the_ui_with_their_kind() {
    let dir = tempfile::tempdir().unwrap();
    let (deck, _rx) = open(dir.path());
    let e = deck.pair("127.0.0.1:1", "12345", "x").await.unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), ("pairing", "The code is 6 digits."));
    let e = deck.pair("127.0.0.1:1", "123456", "x").await.unwrap_err();
    assert_eq!(e.kind, "connect");
    let e = deck.pair("http://x", "123456", "x").await.unwrap_err();
    assert_eq!(e.kind, "connect");
}

/// Another address of the same PC, with its own off switch.
async fn also_at(rig: &Rig) -> (String, CancellationToken) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let stop = CancellationToken::new();
    tokio::spawn(rig.server.clone().serve(listener, stop.clone()));
    (addr, stop)
}

/// An address where nothing listens.
async fn nobody() -> String {
    TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string()
}

/// Reopens the deck in `dir` with its one PC at these addresses.
fn reopen(dir: &std::path::Path, addr: &str, lan: &[&str]) -> (Arc<Deck>, mpsc::UnboundedReceiver<(String, Value)>) {
    let store = Store::new(dir);
    let mut hosts = store.hosts().unwrap();
    hosts[0].addr = addr.to_string();
    hosts[0].lan = lan.iter().map(|s| s.to_string()).collect();
    store.save_hosts(&hosts).unwrap();
    open(dir)
}

#[tokio::test]
async fn a_lan_address_answers_when_the_main_one_does_not() {
    let rig = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let (deck, mut rx) = open(dir.path());
    let id = pair(&rig, &deck, &mut rx, true).await.unwrap().id;
    drop(deck);
    let dead = nobody().await;

    // the main address wins when it works, though the LAN one would too
    let (lan, _lan_stop) = also_at(&rig).await;
    let (deck, _rx) = reopen(dir.path(), &rig.addr, &[&lan]);
    assert_eq!(deck.hosts()[0].via, None, "no session yet");
    deck.hello(&id).await.unwrap();
    assert_eq!(deck.hosts()[0].via.as_deref(), Some(rig.addr.as_str()));
    drop(deck);

    // Tailscale is down: its name doesn't resolve, or nothing answers there
    for main in ["glassdeck-test.invalid:8788", &dead] {
        let (deck, _rx) = reopen(dir.path(), main, &[&dead, &lan]);
        deck.hello(&id).await.unwrap();
        let h = deck.hosts().remove(0);
        assert_eq!((h.online, h.via.as_deref(), h.addr.as_str()), (true, Some(lan.as_str()), main));
        // blobs open their own connection: they must use the address that works
        let icon = deck.call(&id, "demo.icon", json!({})).await.unwrap();
        assert_eq!(deck.get_blob(&id, icon["path"].as_str().unwrap()).await.unwrap().1, ICON);
    }

    // something takes the connection and never speaks
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (deck, _rx) = reopen(dir.path(), &silent.local_addr().unwrap().to_string(), &[&lan]);
    tokio::time::timeout(Duration::from_secs(5), deck.hello(&id)).await.expect("not held up by it").unwrap();

    // nothing answers: the error is about the address the person knows
    let dead2 = nobody().await;
    let (deck, _rx) = reopen(dir.path(), &dead, &[&dead2]);
    let e = deck.hello(&id).await.unwrap_err();
    assert_eq!(e.kind, "connect");
    assert!(e.message.contains(&dead), "{}", e.message);
    assert!(!deck.hosts()[0].online);
}

#[tokio::test]
async fn the_pin_is_checked_at_every_address() {
    let real = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let (deck, mut rx) = open(dir.path());
    let id = pair(&real, &deck, &mut rx, true).await.unwrap().id;
    // another GlassDeck PC that even knows this deck, at the PC's LAN address
    let other = rig().await;
    pair(&other, &deck, &mut rx, true).await.unwrap();
    let other_id = other.server.host_id().to_string();
    deck.forget(&other_id).unwrap();
    drop(deck);

    let (deck, _rx) = reopen(dir.path(), &nobody().await, &[&other.addr]);
    assert_eq!(deck.hello(&id).await.unwrap_err().kind, "connect");
    assert_eq!(deck.call(&id, "demo.echo", json!({ "text": "x" })).await.unwrap_err().kind, "connect");
    assert!(!deck.hosts()[0].online);
    assert_eq!(other.server.session_count(), 0, "the deck never opened a session with it");

    let (deck, _rx) = reopen(dir.path(), &other.addr, &[]);
    let e = deck.hello(&id).await.unwrap_err();
    assert!(e.message.contains("not the paired PC"), "{}", e.message);

    // it can't get in the real PC's way either
    let (deck, _rx) = reopen(dir.path(), &other.addr, &[&other.addr, &real.addr]);
    assert_eq!(deck.hello(&id).await.unwrap()["host"]["id"], id.as_str());
    assert_eq!(deck.hosts()[0].via.as_deref(), Some(real.addr.as_str()));

    // a revoked deck hears that from the PC, not "can't reach"
    real.devices.revoke(deck.device_id()).unwrap();
    let (deck, _rx) = reopen(dir.path(), &nobody().await, &[&real.addr]);
    assert_eq!(deck.hello(&id).await.unwrap_err().kind, "refused");
}

#[tokio::test]
async fn the_deck_learns_lan_addresses_from_hello_and_moves_a_subscription_there() {
    let rig = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let (deck, mut rx) = open(dir.path());
    let id = pair(&rig, &deck, &mut rx, true).await.unwrap().id;
    let lan = || Store::new(dir.path()).hosts().unwrap().remove(0).lan;
    deck.hello(&id).await.unwrap();
    assert!(lan().is_empty(), "an agent that doesn't say");
    let said = Arc::new(std::sync::Mutex::new(vec!["192.168.1.219:8788".to_string(), "8.8.8.8:8788".to_string()]));
    let s = said.clone();
    rig.server.set_lan_addrs(Box::new(move || s.lock().unwrap().clone()));
    deck.hello(&id).await.unwrap();
    assert_eq!(lan(), ["192.168.1.219:8788"], "saved, private addresses only");
    *said.lock().unwrap() = vec!["192.168.1.50:8788".into()];
    deck.hello(&id).await.unwrap();
    assert_eq!(lan(), ["192.168.1.50:8788"], "follows a DHCP change");
    said.lock().unwrap().clear();
    deck.hello(&id).await.unwrap();
    assert_eq!(lan(), ["192.168.1.50:8788"], "kept while the PC has none to offer");
    drop(deck);

    // the main address goes away under a live subscription
    let (main, main_stop) = also_at(&rig).await;
    let (deck, mut rx) = reopen(dir.path(), &main, &[&rig.addr]);
    deck.subscribe(&id, "demo.forever", json!({})).await.unwrap();
    assert_eq!(deck.hosts()[0].via.as_deref(), Some(main.as_str()));
    main_stop.cancel();
    rig.server.disconnect_device(deck.device_id());
    while next(&mut rx).await.1["status"] != "live" {}
    assert_eq!(deck.hosts()[0].via.as_deref(), Some(rig.addr.as_str()));
}

/// A way to the PC that can go silent without closing, like a laptop that
/// slept or changed network: connections stay open and carry nothing.
async fn silenceable(to: &str) -> (String, CancellationToken) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let silent = CancellationToken::new();
    let (to, quiet) = (to.to_string(), silent.clone());
    tokio::spawn(async move {
        while let Ok((mut a, _)) = listener.accept().await {
            let (to, quiet) = (to.clone(), quiet.clone());
            tokio::spawn(async move {
                let mut b = tokio::net::TcpStream::connect(to).await.unwrap();
                tokio::select! {
                    biased;
                    () = quiet.cancelled() => std::future::pending::<()>().await, // holds both ends open
                    _ = tokio::io::copy_bidirectional(&mut a, &mut b) => {}
                }
            });
        }
    });
    (addr, silent)
}

#[tokio::test]
async fn refresh_finds_out_who_answers_now() {
    let rig = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let (deck, mut rx) = open(dir.path());
    let id = pair(&rig, &deck, &mut rx, true).await.unwrap().id;
    drop(deck);

    // a PC nobody has talked to yet: hosts() can't know it's on, refresh asks
    let (tail, silent) = silenceable(&rig.addr).await;
    let (deck, mut rx) = reopen(dir.path(), &tail, &[&rig.addr]);
    assert!(!deck.hosts()[0].online);
    let h = deck.refresh().await.remove(0);
    assert_eq!((h.online, h.via.as_deref()), (true, Some(tail.as_str())));

    // a healthy session is kept, and what runs on it isn't interrupted
    deck.subscribe(&id, "demo.forever", json!({})).await.unwrap();
    let before = rig.server.session_count();
    assert!(deck.refresh().await[0].online);
    assert_eq!(rig.server.session_count(), before);
    while let Ok((_, p)) = rx.try_recv() {
        assert!(p.get("data").is_some(), "only data, no reconnect: {p}");
    }

    // the network changed: the old session looks open but is dead
    silent.cancel();
    assert!(deck.hosts()[0].online, "nothing has told the deck");
    let h = deck.refresh().await.remove(0);
    assert_eq!((h.online, h.via.as_deref()), (true, Some(rig.addr.as_str())), "reached another way");
    while next(&mut rx).await.1["status"] != "live" {}
    drop(deck);

    // a PC that's off is reported off
    let (deck, _rx) = reopen(dir.path(), &nobody().await, &[]);
    assert!(!deck.refresh().await[0].online);
    let empty = tempfile::tempdir().unwrap();
    assert!(open(empty.path()).0.refresh().await.is_empty());
}
