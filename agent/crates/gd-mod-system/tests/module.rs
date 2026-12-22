#![allow(clippy::unwrap_used)]

//! The system module against the i7 fixtures: every value it produces must pass
//! the v1 schema, and the numbers must match what the fixtures hold.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gd_core::*;
use gd_mod_system::parse;
use gd_mod_system::{SCHEMAS, Sources, SystemModule, schema_id, testing};
use serde_json::{Value, json};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/i7")
}

fn cat(file: &str) -> Option<Vec<String>> {
    Some(vec!["cat".into(), fixture().join(file).to_string_lossy().into_owned()])
}

fn module(gpu: bool) -> SystemModule {
    SystemModule::new(Sources {
        root: fixture(),
        df: cat("df.txt"),
        nvml: false,
        nvidia_smi: if gpu { cat("nvidia-smi-q.xml") } else { None },
    })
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

#[tokio::test]
async fn info_matches_the_fixture_and_the_schema() {
    let m = module(true);
    m.probe(&host()).await;
    let v = m.call(&ctx(), "info", json!({})).await.unwrap();
    store().check(&schema_id("InfoResult"), &v).unwrap();
    assert_eq!(v["hostname"], "host");
    assert_eq!(v["os"]["name"], "Ubuntu");
    assert_eq!(v["cpu"]["threads"], 24);
    assert!(v["cpu"]["cores"].as_u64().unwrap() <= 24);
    assert_eq!(v["gpus"][0]["name"], "NVIDIA GeForce RTX 3060");
    assert_eq!(v["gpus"][0]["vendor"], "nvidia");
    assert_eq!(v["desktop"], json!({"name": "gnome", "session": "wayland"}));
    assert!(v["memory_total_bytes"].as_u64().unwrap() > 16 << 30);
}

#[tokio::test]
async fn telemetry_matches_the_fixture_and_the_schema() {
    let v = testing::event_from(&module(true), 1.0).await.unwrap();
    store().check(&schema_id("TelemetryEvent"), &v).unwrap();

    assert_eq!(v["cpu"]["per_core_pct"].as_array().unwrap().len(), 24);
    assert!(v["cpu"]["temp_c"].as_f64().is_some(), "coretemp Package should give the CPU temperature");
    assert!(v["cpu"]["freq_mhz"].as_f64().unwrap() > 0.0);
    assert_eq!(v["fans"].as_array().unwrap().len(), 8);
    assert!(v["fans"].as_array().unwrap().iter().all(|f| f["id"].as_str().unwrap().starts_with("hwmon:nct6687:fan")));
    assert!(v["temps"].as_array().unwrap().len() >= 20);

    let gpu = &v["gpus"][0];
    assert_eq!(gpu["name"], "NVIDIA GeForce RTX 3060");
    assert_eq!(gpu["mem_total_bytes"], 12_884_901_888u64);

    // the NVMe system disk: mount and size from df, temperature from its hwmon
    let disks = v["disks"].as_array().unwrap();
    let nvme = disks.iter().find(|d| d["name"] == "nvme0n1").unwrap();
    assert_eq!(nvme["mount"], "/");
    assert_eq!(nvme["total_bytes"], 982_240_026_624u64);
    assert!(nvme["temp_c"].as_f64().is_some());
    assert_eq!(nvme["read_bps"], 0.0, "same counters twice: no traffic");

    // real interfaces only: no lo, docker, bridges or veths
    let net: Vec<(&str, &str)> = v["net"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["iface"].as_str().unwrap(), n["kind"].as_str().unwrap()))
        .collect();
    assert!(net.contains(&("eno1", "ethernet")));
    assert!(net.contains(&("wlp3s0", "wifi")));
    assert!(
        net.iter()
            .all(|(n, _)| *n != "lo" && !n.starts_with("veth") && !n.starts_with("docker") && !n.starts_with("br-"))
    );
}

#[tokio::test]
async fn no_gpu_is_degraded_not_zeros() {
    let m = module(false);
    let caps = m.probe(&host()).await;
    let gpu = caps.iter().find(|c| c.id == "system.gpu").unwrap();
    assert_eq!(gpu.status, CapStatus::Degraded);
    assert!(gpu.note.is_some());
    let v = testing::event_from(&m, 1.0).await.unwrap();
    assert_eq!(v["gpus"], json!([]));
    store().check(&schema_id("TelemetryEvent"), &v).unwrap();
}

#[tokio::test]
async fn registers_with_the_router() {
    let dir = std::env::temp_dir().join(format!("gd-sys-{}", std::process::id()));
    let mut r = Router::new(store(), AuditLog::new(dir.join("audit.jsonl")));
    r.register(Arc::new(module(true))).unwrap();
}

#[test]
fn glassdeckd_constructor() {
    assert_eq!(gd_mod_system::module().id(), "system");
}

#[tokio::test]
async fn telemetry_streams_until_cancelled() {
    let m = module(true);
    let c = ctx();
    let mut s = m.subscribe(&c, "telemetry", json!({"interval_ms": 1000})).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().unwrap();
    store().check(&schema_id("TelemetryEvent"), &first).unwrap();
    c.cancel.cancel();
    let end = tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap();
    assert!(end.is_none());
}

#[tokio::test]
async fn unknown_names_are_not_found() {
    let m = module(false);
    assert_eq!(m.call(&ctx(), "nope", json!({})).await.unwrap_err().code, error::METHOD_NOT_FOUND);
    assert!(m.subscribe(&ctx(), "nope", json!({})).await.is_err());
}

#[test]
fn parsers() {
    assert_eq!(parse::disk_of("/dev/nvme0n1p2"), "nvme0n1");
    assert_eq!(parse::disk_of("/dev/sda1"), "sda");
    assert_eq!(parse::disk_of("/dev/mmcblk0p1"), "mmcblk0");
    assert_eq!(parse::controller_of("nvme0n1"), "nvme0");
    assert_eq!(parse::controller_of("nvme12n3"), "nvme12");
    assert_eq!(parse::controller_of("sda"), "sda");

    let a = parse::CpuTimes { busy: 100, total: 1000 };
    let b = parse::CpuTimes { busy: 150, total: 1100 };
    assert_eq!(parse::util_pct(a, b), 50.0);
    assert_eq!(parse::util_pct(b, b), 0.0);

    let io = parse::disk_io(
        " 259 0 nvme0n1 10 0 8 0 20 0 16 0 0 0 0\n 259 1 nvme0n1p1 1 0 2 0 0 0 0 0 0 0 0\n   8 0 sda 1 0 4 0 1 0 2 0 0 0 0\n   8 1 sda1 1 0 4 0 1 0 2 0 0 0 0\n   7 0 loop0 1 0 4 0 0 0 0 0 0 0 0\n",
    );
    assert_eq!(io, vec![("nvme0n1".into(), 8 * 512, 16 * 512), ("sda".into(), 4 * 512, 2 * 512)]);

    let mounts = parse::df(
        "Filesystem Type Mounted on 1B-blocks Avail\n/dev/sdb1 exfat /mnt/My Drive 100 50\n/dev/nvme0n1p2 ext4 / 900 400\n/dev/nvme0n1p1 vfat /boot/efi 1000 900\n",
    );
    assert_eq!(mounts[0].target, "/mnt/My Drive");
    let main = parse::main_mounts(&mounts);
    assert_eq!(main["nvme0n1"].target, "/", "/ wins over a bigger partition on the same disk");

    assert_eq!(parse::nvidia("<nvidia_smi_log><driver_version>1</driver_version></nvidia_smi_log>"), vec![]);
    let g = parse::nvidia(
        "<driver_version>9</driver_version><gpu id=\"0\"><product_name>X</product_name><fan_speed>N/A</fan_speed><gpu_temp>41 C</gpu_temp></gpu>",
    );
    assert_eq!(g[0].fan_pct, None);
    assert_eq!(g[0].temp_c, Some(41.0));
}

/// Reads this machine. Run with `cargo test -p gd-mod-system -- --ignored` on the i7.
#[tokio::test]
#[ignore]
async fn live_host() {
    let m = SystemModule::default();
    let caps = m.probe(&host()).await;
    eprintln!("{caps:#?}");
    let info = m.call(&ctx(), "info", json!({})).await.unwrap();
    store().check(&schema_id("InfoResult"), &info).unwrap();
    let v = testing::event_from(&m, 1.0).await.unwrap();
    store().check(&schema_id("TelemetryEvent"), &v).unwrap();
    eprintln!("{}", serde_json::to_string_pretty(&v).unwrap());
}

/// On a machine with an NVIDIA driver: NVML and nvidia-smi agree, and NVML is fast.
/// `cargo test -p gd-mod-system --test module nvml_live -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs an NVIDIA GPU"]
async fn nvml_live() {
    let smi = SystemModule::new(Sources { nvml: false, ..Sources::default() });
    let nv = SystemModule::new(Sources { nvidia_smi: None, ..Sources::default() });
    let info = |v: &Value| v["gpus"].clone();
    let t = std::time::Instant::now();
    let a = smi.call(&ctx(), "info", json!({})).await.unwrap();
    let smi_ms = t.elapsed().as_millis();
    let _ = nv.call(&ctx(), "info", json!({})).await.unwrap(); // loads the library
    let t = std::time::Instant::now();
    let b = nv.call(&ctx(), "info", json!({})).await.unwrap();
    let nv_ms = t.elapsed().as_millis();
    eprintln!("nvidia-smi {smi_ms} ms: {}\nNVML {nv_ms} ms: {}", info(&a), info(&b));
    assert_eq!(info(&a), info(&b));
    let mut s = nv.subscribe(&ctx(), "telemetry", json!({"interval_ms": 1000})).await.unwrap();
    let _ = s.next().await.unwrap();
    let ev = s.next().await.unwrap();
    store().check(&schema_id("TelemetryEvent"), &ev).unwrap();
    eprintln!("telemetry gpus: {}", ev["gpus"]);
    assert!(ev["gpus"][0]["util_pct"].is_number());
}

/// The sysinfo backend (Windows) reads this machine for real and must give the
/// same shapes as the procfs one.
#[tokio::test]
async fn portable_backend_matches_the_schema() {
    let m = gd_mod_system::portable::PortableSystem::default();
    let caps = m.probe(&host()).await;
    assert!(caps.iter().any(|c| c.id == "system.telemetry" && c.status == CapStatus::Available));
    let info = m.call(&ctx(), "info", json!({})).await.unwrap();
    store().check(&schema_id("InfoResult"), &info).unwrap();
    assert!(info["memory_total_bytes"].as_u64().unwrap() > 0);
    let mut s = m.subscribe(&ctx(), "telemetry", json!({"interval_ms": 1000})).await.unwrap();
    for _ in 0..2 {
        let t = tokio::time::timeout(Duration::from_secs(5), s.next()).await.unwrap().unwrap();
        store().check(&schema_id("TelemetryEvent"), &t).unwrap();
        assert!(t["memory"]["total_bytes"].as_u64().unwrap() > 0);
        assert!(!t["cpu"]["per_core_pct"].as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn owner_names_fans_from_config() {
    // the i7's nct6687 calls CPU_FAN "System Fan #3"; config.json corrects it
    let cfg = json!({ "fans": {
        "hwmon:nct6687:fan5": { "label": "CPU FAN", "note": "AIO: pump + 2 radiator fans" },
        "hwmon:nct6687:fan7": { "label": " SYS FAN ", "note": "" },
        "hwmon:nct6687:fan1": { "note": "no label: ignored" },
    } });
    let names = gd_mod_system::fan_names(Some(&cfg));
    assert_eq!(names.len(), 2);
    let v = testing::event_from(&module(false).with_fan_names(names), 1.0).await.unwrap();
    store().check(&schema_id("TelemetryEvent"), &v).unwrap();
    let fan = |id: &str| v["fans"].as_array().unwrap().iter().find(|f| f["id"] == id).unwrap().clone();
    assert_eq!(fan("hwmon:nct6687:fan5")["label"], "CPU FAN");
    assert_eq!(fan("hwmon:nct6687:fan5")["note"], "AIO: pump + 2 radiator fans");
    assert_eq!(fan("hwmon:nct6687:fan7")["label"], "SYS FAN");
    assert_eq!(fan("hwmon:nct6687:fan7")["note"], Value::Null);
    assert_eq!(fan("hwmon:nct6687:fan1")["label"], "CPU Fan", "unnamed fans keep the driver's label");
    assert!(gd_mod_system::fan_names(None).is_empty());
}

#[tokio::test]
async fn streamed_telemetry_keeps_the_fan_names() {
    // what the deck gets: the subscription, not a direct telemetry() call
    let cfg = json!({ "fans": { "hwmon:nct6687:fan5": { "label": "CPU FAN", "note": "AIO" } } });
    let m = module(false).with_fan_names(gd_mod_system::fan_names(Some(&cfg)));
    let c = ctx();
    let mut s = m.subscribe(&c, "telemetry", json!({"interval_ms": 1000})).await.unwrap();
    let ev = tokio::time::timeout(Duration::from_secs(3), s.next()).await.unwrap().unwrap();
    let fan = ev["fans"].as_array().unwrap().iter().find(|f| f["id"] == "hwmon:nct6687:fan5").unwrap().clone();
    assert_eq!((fan["label"].as_str(), fan["note"].as_str()), (Some("CPU FAN"), Some("AIO")));
    c.cancel.cancel();
}

#[tokio::test]
async fn an_unmounted_disk_has_its_size_but_no_free_space() {
    let v = testing::event_from(&module(false), 1.0).await.unwrap();
    store().check(&schema_id("TelemetryEvent"), &v).unwrap();
    let disk = |n: &str| v["disks"].as_array().unwrap().iter().find(|d| d["name"] == n).unwrap().clone();
    let sdc = disk("sdc");
    assert_eq!((&sdc["mount"], &sdc["free_bytes"]), (&Value::Null, &Value::Null));
    assert_eq!(sdc["total_bytes"], 1_000_204_886_016u64);
    // a mounted one still gives its file system's size
    assert_eq!(disk("nvme0n1")["total_bytes"], 982_240_026_624u64);
    // no size file, or an empty card reader: unknown, never 0
    assert_eq!(parse::disk_size(&fixture().join("sys"), "sdb"), None);
}

#[test]
fn unconnected_board_sensors_are_left_out_but_low_readings_stay() {
    let sys = std::env::temp_dir().join(format!("gd-hwmon-{}", std::process::id()));
    let put = |dir: &str, files: &[(&str, &str)]| {
        let d = sys.join("class/hwmon").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        files.iter().for_each(|(f, t)| std::fs::write(d.join(f), t).unwrap());
    };
    put(
        "hwmon0",
        &[
            ("name", "nct6687\n"),
            ("temp1_input", "0\n"),
            ("temp2_input", "500\n"),
            ("temp3_input", "-4000\n"),
            ("fan1_input", "0\n"),
        ],
    );
    put("hwmon1", &[("name", "nvme\n"), ("temp1_input", "0\n")]);
    let (temps, fans) = parse::hwmon(&sys);
    std::fs::remove_dir_all(&sys).unwrap();
    let got: Vec<_> = temps.iter().map(|t| (t.id.as_str(), t.value_c)).collect();
    assert_eq!(got, [("hwmon:nct6687:temp2", 0.5), ("hwmon:nct6687:temp3", -4.0), ("hwmon:nvme:temp1", 0.0)]);
    assert_eq!(fans.len(), 1, "a stopped fan is a reading");
}

/// The i7's board chip under the in-kernel nct6683 driver (as read on 2026-12-22):
/// named `nct6687`, unlabelled fans, labelled temps, voltages and read-only PWM.
fn nct6683_board(sys: &std::path::Path, hwmon: &str) {
    let d = sys.join("class/hwmon").join(hwmon);
    std::fs::create_dir_all(&d).unwrap();
    let files = [
        ("name", "nct6687\n"),
        ("temp1_input", "32500\n"),
        ("temp1_label", "PECI 0.0\n"),
        ("temp2_input", "36500\n"),
        ("temp2_label", "Diode 0 (curr)\n"),
        ("fan1_input", "0\n"),
        ("fan5_input", "817\n"),
        ("fan7_input", "1807\n"),
        ("in8_input", "3344\n"),
        ("in8_label", "VCC\n"),
        ("pwm5", "33\n"),
    ];
    files.iter().for_each(|(f, t)| std::fs::write(d.join(f), t).unwrap());
}

#[test]
fn board_sensors_keep_their_ids_when_hwmon_is_renumbered() {
    let read = |order: &[(&str, bool)]| {
        let sys = std::env::temp_dir().join(format!("gd-nct6683-{}-{}", std::process::id(), order[0].0));
        for (dir, board) in order {
            if *board {
                nct6683_board(&sys, dir);
            } else {
                let d = sys.join("class/hwmon").join(dir);
                std::fs::create_dir_all(&d).unwrap();
                std::fs::write(d.join("name"), "coretemp\n").unwrap();
                std::fs::write(d.join("temp1_input"), "41000\n").unwrap();
                std::fs::write(d.join("temp1_label"), "Package id 0\n").unwrap();
            }
        }
        let got = parse::hwmon(&sys);
        std::fs::remove_dir_all(&sys).unwrap();
        got
    };
    // the board chip loads last at boot (hwmon4) or first after a manual reload (hwmon0)
    let late = read(&[("hwmon1", false), ("hwmon4", true)]);
    let early = read(&[("hwmon0", true), ("hwmon2", false)]);
    let ids = |(t, f): &(Vec<parse::Temp>, Vec<parse::Fan>)| {
        let mut v: Vec<String> = t.iter().map(|x| x.id.clone()).chain(f.iter().map(|x| x.id.clone())).collect();
        v.sort();
        v
    };
    assert_eq!(ids(&late), ids(&early));

    let (temps, fans) = late;
    let fan = |id: &str| fans.iter().find(|f| f.id == id).unwrap();
    assert_eq!((fan("hwmon:nct6687:fan5").rpm, fan("hwmon:nct6687:fan7").rpm), (817, 1807));
    assert_eq!(fan("hwmon:nct6687:fan5").label, "Fan 5", "an unlabelled fan gets a readable name");
    assert_eq!(fan("hwmon:nct6687:fan1").rpm, 0);
    let t = temps.iter().find(|t| t.id == "hwmon:nct6687:temp2").unwrap();
    assert_eq!((t.label.as_str(), t.value_c), ("Diode 0 (curr)", 36.5));
    // two board temps and coretemp, three fans: voltages (in8) and pwm5 are not read
    assert_eq!((temps.len(), fans.len()), (3, 3));
    assert_eq!(parse::cpu_temp(&temps), Some(41.0), "the CPU temperature still comes from coretemp");
}

#[test]
fn the_owners_fan_names_fit_the_nct6683_driver() {
    // the i7's config.json names fan5 and fan7: the ids the in-kernel driver gives
    let root = std::env::temp_dir().join(format!("gd-nct6683-cfg-{}", std::process::id()));
    nct6683_board(&root.join("sys"), "hwmon4");
    let cfg = json!({ "fans": {
        "hwmon:nct6687:fan5": { "label": "CPU FAN", "note": "AIO: pump + 2 radiator fans" },
        "hwmon:nct6687:fan7": { "label": "SYS FAN", "note": "Case fan at the back" },
    }});
    let (temps, fans) = parse::hwmon(&root.join("sys"));
    std::fs::remove_dir_all(&root).unwrap();
    let names = gd_mod_system::fan_names(Some(&cfg));
    assert!(!temps.is_empty());
    for id in ["hwmon:nct6687:fan5", "hwmon:nct6687:fan7"] {
        assert!(fans.iter().any(|f| f.id == id) && names.contains_key(id), "{id} is read and named");
    }
}
