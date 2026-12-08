//! Live check: the whole Extra Display path (display.start and its stream)
//! still shows the pointer after the screens are rearranged. It adds a monitor
//! and moves the pointer, so run it in a headless GNOME with two monitors, not
//! on a desktop someone is using. A headless GNOME's monitors all count as
//! virtual, so the agent's own placement finds nothing to place there: the
//! check rearranges them itself, which GNOME announces the same way.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gd_core::{BlobSink, BlobToken, Blobs, CallCtx, DesktopFacts, DeviceId, Host, HostFacts, RpcError};
use gd_core::{StreamConn, StreamHandler};
use gd_mod_display::layout;
use serde_json::{Value, json};
use tokio::time::sleep;

#[derive(Default)]
struct Catch(Mutex<Option<StreamHandler>>);

impl Blobs for Catch {
    fn offer(&self, _: &DeviceId, _: &str, _: Vec<u8>) -> Result<BlobToken, RpcError> {
        Err(RpcError::backend("not here"))
    }
    fn accept(&self, _: &DeviceId, _: u64, _: BlobSink) -> Result<BlobToken, RpcError> {
        Err(RpcError::backend("not here"))
    }
    fn stream(&self, _: &DeviceId, h: StreamHandler) -> Result<BlobToken, RpcError> {
        *self.0.lock().unwrap() = Some(h);
        Ok(BlobToken { path: "/v1/stream/x".into(), expires_s: 60 })
    }
}

#[tokio::main]
async fn main() {
    let bus = zbus::Connection::session().await.unwrap();
    let facts = HostFacts {
        os: "linux".into(),
        os_version: None,
        hostname: "check".into(),
        desktop: DesktopFacts { kind: "gnome".into(), version: None, server: "wayland".into() },
    };
    let host = Host::without_buses(facts, Value::Null);
    #[cfg(unix)] // elsewhere it only has to compile
    let host = Host { session_bus: Some(bus.clone()), ..host };
    let m = gd_mod_display::module();
    m.probe(&host).await;
    let catch = Arc::new(Catch::default());
    let ctx = CallCtx::for_test_with_blobs(catch.clone());
    m.call(&ctx, "start", json!({ "width": 1920, "height": 1080 })).await.unwrap();

    let (out, mut frames) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
    let (input, rx) = tokio::sync::mpsc::channel(64);
    let closed = tokio_util::sync::CancellationToken::new();
    let handler = catch.0.lock().unwrap().take().unwrap();
    let run = tokio::spawn(handler(StreamConn { out, input: rx, closed: closed.clone() }));
    let n = Arc::new(AtomicU64::new(0));
    let n2 = n.clone();
    tokio::spawn(async move {
        while let Some(f) = frames.recv().await {
            if matches!(f[0], 2 | 3) {
                n2.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    // like the deck: stats every 2 s, or the agent thinks it's gone
    let stats = input.clone();
    tokio::spawn(async move {
        while stats.send(json!({ "t": "stats", "decoded": 1, "dropped": 0 }).to_string()).await.is_ok() {
            sleep(Duration::from_secs(2)).await;
        }
    });

    let pointer = async |what: &str| {
        let send = async |x: f64| {
            input.send(json!({ "t": "pointer", "x": x, "y": 0.5, "buttons": 0 }).to_string()).await.unwrap();
        };
        send(0.4).await;
        sleep(Duration::from_millis(700)).await;
        let before = n.load(Ordering::SeqCst);
        for i in 0..60 {
            send(0.4 + f64::from(i) * 0.002).await;
            sleep(Duration::from_millis(16)).await;
        }
        sleep(Duration::from_millis(500)).await;
        let got = n.load(Ordering::SeqCst) - before;
        println!("{what}: 60 pointer moves gave {got} frames");
        got
    };
    let dc = layout::DisplayConfig::new(&bus).await.unwrap();
    sleep(Duration::from_secs(8)).await; // the agent has given up placing it
    let mut least = pointer("as GNOME placed it").await;
    for turn in ["rearranged", "rearranged again"] {
        // the last screen first, side by side
        let (_, monitors, logical, _) = dc.state().await.unwrap();
        let mut x = 0;
        let mut want = Vec::new();
        for l in logical.iter().rev() {
            let conn = &l.5[0].0;
            let modes = &monitors.iter().find(|m| &m.0.0 == conn).unwrap().1;
            let mode = modes.iter().find(|m| m.6.contains_key("is-current")).unwrap();
            want.push((x, 0, l.2, l.3, l.4, vec![(conn.clone(), mode.0.clone())]));
            x += mode.1;
        }
        dc.apply(&want, false).await.unwrap();
        sleep(Duration::from_secs(3)).await;
        least = least.min(pointer(turn).await);
    }
    closed.cancel();
    run.await.unwrap();
    assert!(least > 30, "the pointer isn't shown after a layout change");
}
