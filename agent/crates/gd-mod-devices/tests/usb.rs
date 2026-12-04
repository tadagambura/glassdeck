#![allow(clippy::unwrap_used)]

use std::path::Path;

use gd_core::{CallCtx, Module, SchemaStore};
use gd_mod_devices::{DevicesModule, SCHEMAS, kinds, schema_id};
use serde_json::{Value, json};

fn dev(root: &Path, name: &str, files: &[(&str, &str)]) {
    let d = root.join(name);
    std::fs::create_dir_all(&d).unwrap();
    for (f, v) in files {
        std::fs::write(d.join(f), format!("{v}\n")).unwrap();
    }
}

fn iface(root: &Path, name: &str, c: &str, s: &str, p: &str) {
    dev(root, name, &[("bInterfaceClass", c), ("bInterfaceSubClass", s), ("bInterfaceProtocol", p)]);
}

#[test]
fn kinds_from_interfaces() {
    assert_eq!(
        kinds(&[(3, 1, 2), (3, 0, 1), (3, 0, 1)]),
        vec!["mouse"],
        "a gaming mouse's macro interfaces aren't a keyboard"
    );
    assert_eq!(kinds(&[(3, 1, 2), (3, 1, 1)]), vec!["mouse", "keyboard"], "a combo receiver");
    assert_eq!(kinds(&[(3, 0, 0)]), vec!["hid"]);
    assert_eq!(kinds(&[(0xff, 0x5d, 1)]), vec!["controller"]);
    assert_eq!(kinds(&[(0xe0, 1, 1), (0xe0, 1, 1)]), vec!["bluetooth"]);
    assert!(kinds(&[(0xff, 0, 0)]).is_empty());
}

#[tokio::test]
async fn lists_devices_like_the_i7() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    dev(r, "usb1", &[("idVendor", "1d6b"), ("idProduct", "0002")]);
    iface(r, "1-0:1.0", "09", "00", "00");
    dev(
        r,
        "1-2",
        &[
            ("idVendor", "1532"),
            ("idProduct", "0098"),
            ("manufacturer", "Razer"),
            ("product", "Razer DeathAdder Essential"),
            ("speed", "12"),
        ],
    );
    iface(r, "1-2:1.0", "03", "01", "02");
    iface(r, "1-2:1.1", "03", "00", "01");
    dev(r, "1-9", &[("idVendor", "05e3"), ("idProduct", "0608"), ("product", "USB2.0 Hub"), ("speed", "480")]);
    iface(r, "1-9:1.0", "09", "00", "00");
    dev(
        r,
        "1-9.3",
        &[
            ("idVendor", "1462"),
            ("idProduct", "7d46"),
            ("manufacturer", "MSI"),
            ("product", "MYSTIC LIGHT "),
            ("speed", "12"),
        ],
    );
    iface(r, "1-9.3:1.0", "03", "00", "00");
    dev(r, "1-14", &[("idVendor", "8087"), ("idProduct", "0a2a"), ("speed", "12")]);
    iface(r, "1-14:1.0", "e0", "01", "01");

    let m = DevicesModule::new(r);
    let v = m.call(&CallCtx::for_test(), "usb", json!({})).await.unwrap();
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str::<Value>(SCHEMAS).unwrap()).unwrap();
    s.check(&schema_id("UsbResult"), &v).unwrap();
    let got: Vec<(String, Value)> = v["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["id"].as_str().unwrap().to_string(), d["kinds"].clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("1-14".into(), json!(["bluetooth"])),
            ("1-2".into(), json!(["mouse"])),
            ("1-9".into(), json!(["hub"])),
            ("1-9.3".into(), json!(["hid"])),
        ],
        "root hubs and interfaces left out"
    );
    let razer = &v["devices"][1];
    assert_eq!(
        (razer["product"].as_str(), razer["speed_mbps"].as_f64()),
        (Some("Razer DeathAdder Essential"), Some(12.0))
    );
    assert!(v["devices"][0]["manufacturer"].is_null(), "missing strings are null");
    assert_eq!(v["devices"][3]["product"], "MYSTIC LIGHT", "trimmed");
}

#[tokio::test]
async fn no_usb_dir_is_empty_not_an_error() {
    let m = DevicesModule::new("/nonexistent/usb");
    assert_eq!(m.call(&CallCtx::for_test(), "usb", json!({})).await.unwrap(), json!({ "devices": [] }));
}

#[tokio::test]
async fn real_sysfs() {
    // the PC running the tests: it must at least parse and validate
    let m = DevicesModule::new("/sys/bus/usb/devices");
    let v = m.call(&CallCtx::for_test(), "usb", json!({})).await.unwrap();
    let mut s = SchemaStore::new();
    s.add_bundle(&serde_json::from_str::<Value>(SCHEMAS).unwrap()).unwrap();
    s.check(&schema_id("UsbResult"), &v).unwrap();
    eprintln!("{}", serde_json::to_string_pretty(&v).unwrap());
}
