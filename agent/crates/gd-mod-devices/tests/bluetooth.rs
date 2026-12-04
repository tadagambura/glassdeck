#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use gd_core::{CallCtx, Module, SchemaStore, error};
use gd_mod_devices::bt::{Adapter, Bluez, Device, signal};
use gd_mod_devices::{DevicesModule, SCHEMAS, schema_id};
use serde_json::{Value, json};

const PAD: &str = "/org/bluez/hci0/dev_00_11_22_33_44_55";
const HEADSET: &str = "/org/bluez/hci0/dev_66_77_88_99_AA_BB";
const STRANGER: &str = "/org/bluez/hci0/dev_CC_DD_EE_FF_00_11";

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
}

#[gd_core::async_trait]
impl Bluez for Fake {
    async fn list(&self) -> Result<(Vec<Adapter>, Vec<Device>), String> {
        let a = Adapter { id: "/org/bluez/hci0".into(), name: "PC".into(), powered: true, discovering: false };
        let dev = |id: &str, name: &str, paired, connected, rssi, battery_pct| Device {
            id: id.into(),
            adapter: a.id.clone(),
            name: Some(name.into()),
            icon: Some("input-gaming".into()),
            paired,
            connected,
            trusted: paired,
            rssi,
            battery_pct,
        };
        Ok((
            vec![a.clone()],
            vec![
                dev(PAD, "Wireless Controller", true, true, Some(-81), Some(60)),
                dev(HEADSET, "Headset", true, false, None, None),
                dev(STRANGER, "Someone's phone", false, false, Some(-55), None),
            ],
        ))
    }
    async fn connect(&self, id: &str) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("connect {id}"));
        Ok(())
    }
    async fn disconnect(&self, id: &str) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("disconnect {id}"));
        Ok(())
    }
}

fn schemas() -> SchemaStore {
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str::<Value>(SCHEMAS).unwrap()).unwrap();
    s
}

#[test]
fn signal_in_words() {
    assert_eq!(
        [signal(Some(-50)), signal(Some(-70)), signal(Some(-81)), signal(None)],
        [Some("good"), Some("fair"), Some("weak"), None]
    );
}

#[tokio::test]
async fn lists_and_validates() {
    let m = DevicesModule::new("/nonexistent").with_bluez(Arc::new(Fake::default()));
    let v = m.call(&CallCtx::for_test(), "bluetooth", json!({})).await.unwrap();
    schemas().check(&schema_id("BluetoothResult"), &v).unwrap();
    assert_eq!(v["devices"][0]["signal"], "weak", "the antenna-less radio shows as weak, honestly");
    assert_eq!(v["devices"][0]["battery_pct"], 60);
    assert!(v["devices"][1]["signal"].is_null(), "not heard: no signal, not 0");
}

#[tokio::test]
async fn connect_only_paired_listed_devices() {
    let fake = Arc::new(Fake::default());
    let m = DevicesModule::new("/nonexistent").with_bluez(fake.clone());
    let ctx = CallCtx::for_test();
    let p = json!({ "id": HEADSET });
    schemas().check(&schema_id("BtTargetParams"), &p).unwrap();
    assert_eq!(m.call(&ctx, "bt_connect", p).await.unwrap(), json!({ "ok": true }));
    m.call(&ctx, "bt_disconnect", json!({ "id": PAD })).await.unwrap();
    let e = m.call(&ctx, "bt_connect", json!({ "id": STRANGER })).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS, "unpaired: pairing is out of scope");
    let e = m.call(&ctx, "bt_connect", json!({ "id": "/org/bluez/hci0/dev_nope" })).await.unwrap_err();
    assert_eq!(e.code, error::INVALID_PARAMS);
    assert_eq!(*fake.calls.lock().unwrap(), vec![format!("connect {HEADSET}"), format!("disconnect {PAD}")]);
}

#[tokio::test]
async fn risks_and_scopes() {
    let m = DevicesModule::new("/nonexistent");
    let r: Vec<_> = m.methods().iter().map(|s| (s.name, s.scope, s.risk)).collect();
    use gd_core::Risk::*;
    assert_eq!(
        r,
        vec![
            ("usb", "monitor.read", Read),
            ("bluetooth", "monitor.read", Read),
            ("bt_connect", "devices.bluetooth", Consequential),
            ("bt_disconnect", "devices.bluetooth", Consequential),
        ]
    );
    let e = m.call(&CallCtx::for_test(), "bluetooth", json!({})).await.unwrap_err();
    assert_eq!(e.code, error::UNSUPPORTED, "no BlueZ: says so");
}

/// The real BlueZ on this PC, read only. `cargo test -- --ignored live_bluez`
#[tokio::test]
#[ignore]
async fn live_bluez() {
    let bus = zbus::Connection::system().await.unwrap();
    let (a, d) = gd_mod_devices::bt::SystemBluez(bus).list().await.unwrap();
    let v = json!({ "adapters": a.iter().map(Adapter::to_json).collect::<Vec<_>>(), "devices": d.iter().map(Device::to_json).collect::<Vec<_>>() });
    schemas().check(&schema_id("BluetoothResult"), &v).unwrap();
    eprintln!(
        "adapters {}: {:?}; devices: {}",
        a.len(),
        a.iter().map(|a| (&a.name, a.powered)).collect::<Vec<_>>(),
        d.len()
    );
}
