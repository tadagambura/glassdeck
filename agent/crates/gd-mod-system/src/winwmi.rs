//! Temperatures and GPU readings on Windows, from WMI's performance classes,
//! which any user may read (no admin, no vendor driver, no unsafe code).
//!
//! - `Win32_PerfFormattedData_Counters_ThermalZoneInformation`: the ACPI
//!   thermal zones (CPU, battery, charger, ...), in tenths of a kelvin. A zone
//!   with no sensor behind it reads 0 °C and is left out.
//! - `Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine`: use per
//!   process and engine. As in Task Manager, an engine's use is the sum over
//!   processes and a GPU's use is its busiest engine.
//! - `..._GPUAdapterMemory`: memory in use per GPU.
//! - `Win32_VideoController`: the GPU's name, vendor and driver.
//!
//! A WMI query takes 0.1–2 s (the first one up to 6 s), so one thread reads
//! them every two seconds and telemetry takes its latest readings. It stops
//! querying when nobody has asked for 30 s. The parsing is plain Rust so the
//! Linux tests cover it.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;

/// A thermal zone: stable id, label, °C.
pub type Zone = (String, String, f64);

/// A GPU and what WMI says about it now.
#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub vendor: &'static str,
    pub driver: Option<String>,
    pub util_pct: Option<f64>,
    pub mem_used_bytes: Option<u64>,
}

/// The LUID in a GPU counter instance such as
/// `pid_1234_luid_0x00000000_0x0000D1A3_phys_0_eng_0_engtype_3D`, lower case.
pub fn luid_of(instance: &str) -> Option<String> {
    let l = instance.to_ascii_lowercase();
    let rest = &l[l.find("luid_")? + 5..];
    let mut parts = rest.splitn(3, '_');
    let (hi, lo) = (parts.next()?, parts.next()?);
    let ok = |p: &str| p.len() == 10 && p.starts_with("0x") && p[2..].chars().all(|c| c.is_ascii_hexdigit());
    (ok(hi) && ok(lo)).then(|| format!("{hi}_{lo}"))
}

/// The engine a GPU Engine instance belongs to: its LUID plus
/// `phys_N_eng_M`, without the process.
fn engine_of(instance: &str) -> Option<(String, String)> {
    let luid = luid_of(instance)?;
    let l = instance.to_ascii_lowercase();
    let from = l.find("phys_")?;
    let to = l[from..].find("_engtype").map_or(l.len(), |i| from + i);
    Some((luid, l[from..to].to_string()))
}

/// Each GPU's use in percent from GPU Engine rows: the busiest engine, its
/// processes added up, at most 100.
pub fn gpu_util(rows: &[(String, f64)]) -> HashMap<String, f64> {
    let mut engines: HashMap<(String, String), f64> = HashMap::new();
    for (inst, v) in rows {
        if let Some(k) = engine_of(inst).filter(|_| v.is_finite() && *v >= 0.0) {
            *engines.entry(k).or_default() += v;
        }
    }
    let mut out: HashMap<String, f64> = HashMap::new();
    for ((luid, _), v) in engines {
        let e = out.entry(luid).or_default();
        *e = e.max(v.min(100.0));
    }
    out
}

/// Memory in use per GPU from GPU Adapter Memory rows (instances such as
/// `luid_0x00000000_0x0000D1A3_phys_0`; dedicated plus shared).
pub fn gpu_mem(rows: &[(String, f64)]) -> HashMap<String, u64> {
    let mut out: HashMap<String, u64> = HashMap::new();
    for (inst, v) in rows {
        if let Some(luid) = luid_of(inst).filter(|_| v.is_finite() && *v >= 0.0) {
            *out.entry(luid).or_default() += *v as u64;
        }
    }
    out
}

/// A thermal zone reading from its WMI name (`\_TZ.CPUZ`) and High
/// Precision Temperature (tenths of a kelvin). None for a zone with no
/// sensor (0 °C or below) or a reading no PC part gives.
pub fn zone(name: &str, tenths_k: f64) -> Option<Zone> {
    let c = tenths_k / 10.0 - 273.15;
    if !c.is_finite() || c <= 0.5 || c > 150.0 {
        return None;
    }
    let short = name.rsplit('.').next().unwrap_or(name).trim_start_matches('\\').to_ascii_uppercase();
    if short.is_empty() {
        return None;
    }
    // the names HP, Dell and Lenovo firmware give their zones
    let label = match short.as_str() {
        "CPUZ" | "CPU" | "CPUT" => "CPU".to_string(),
        "GFXZ" | "GFX" => "Graphics".to_string(),
        "BATZ" | "BAT" => "Battery".to_string(),
        "CHGZ" => "Charger".to_string(),
        "PCHZ" | "PCH" => "Chipset".to_string(),
        "EXTZ" => "Case".to_string(),
        "LOCZ" => "Board".to_string(),
        "SKNZ" | "SKIN" => "Skin".to_string(),
        _ => format!("Zone {short}"),
    };
    Some((format!("acpi:{}", short.to_ascii_lowercase()), label, (c * 10.0).round() / 10.0))
}

/// The CPU's temperature among zone readings, if a zone is the CPU's.
pub fn cpu_zone(zones: &[Zone]) -> Option<f64> {
    zones.iter().find(|(_, label, _)| label == "CPU").map(|z| z.2)
}

/// "nvidia", "amd", "intel" or "other" from a PNP device id
/// (`PCI\VEN_8086&DEV_5916&...`).
pub fn vendor(pnp: &str) -> &'static str {
    let u = pnp.to_ascii_uppercase();
    let ven = u.find("VEN_").map(|i| &u[i + 4..]).and_then(|v| v.get(..4)).unwrap_or("");
    match ven {
        "10DE" => "nvidia",
        "1002" | "1022" => "amd",
        "8086" => "intel",
        _ => "other",
    }
}

/// The GPUs: the PCI video controllers (name, PNP id, driver), with use and
/// memory from the counters. WMI doesn't say which counter LUID is which
/// controller, so readings go to a GPU only when the PC has just one; that
/// GPU gets the LUID with the most memory in use (others are Microsoft's
/// software adapters, holding a few KB).
pub fn gpus(
    controllers: &[(String, String, Option<String>)],
    util: &HashMap<String, f64>,
    mem: &HashMap<String, u64>,
) -> Vec<Gpu> {
    let real: Vec<_> = controllers
        .iter()
        .filter(|(name, pnp, _)| !name.trim().is_empty() && pnp.to_ascii_uppercase().starts_with("PCI\\"))
        .collect();
    let main = mem
        .iter()
        .filter(|(_, m)| **m >= 1 << 20)
        .max_by_key(|(_, m)| **m)
        .map(|(l, _)| l.clone())
        .or_else(|| util.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(l, _)| l.clone()));
    let one = real.len() == 1;
    real.into_iter()
        .map(|(name, pnp, driver)| Gpu {
            name: name.trim().chars().take(200).collect(),
            vendor: vendor(pnp),
            driver: driver.clone(),
            util_pct: main.as_ref().filter(|_| one).map(|l| util.get(l).map_or(0.0, |u| (u * 10.0).round() / 10.0)),
            mem_used_bytes: main.as_ref().filter(|_| one).and_then(|l| mem.get(l).copied()),
        })
        .collect()
}

#[cfg(windows)]
pub use sys::{latest, wait_ready};

#[cfg(windows)]
mod sys {
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use serde::Deserialize;
    use wmi::WMIConnection;

    use super::{Gpu, Zone, gpu_mem, gpu_util, gpus, zone};

    const EVERY: Duration = Duration::from_secs(2);
    const IDLE: Duration = Duration::from_secs(30);

    /// WMI gives uint64 values as strings.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Num {
        U(u64),
        F(f64),
        S(String),
    }

    impl Num {
        fn get(&self) -> Option<f64> {
            match self {
                Num::U(v) => Some(*v as f64),
                Num::F(v) => Some(*v),
                Num::S(s) => s.trim().parse().ok(),
            }
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct ZoneRow {
        name: String,
        high_precision_temperature: Option<Num>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct EngineRow {
        name: String,
        utilization_percentage: Option<Num>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct MemRow {
        name: String,
        dedicated_usage: Option<Num>,
        shared_usage: Option<Num>,
    }

    #[derive(Deserialize)]
    struct VideoRow {
        #[serde(rename = "Name")]
        name: Option<String>,
        #[serde(rename = "PNPDeviceID")]
        pnp: Option<String>,
        #[serde(rename = "DriverVersion")]
        driver: Option<String>,
    }

    struct Snap {
        zones: Vec<Zone>,
        gpus: Vec<Gpu>,
        /// a first round of queries has finished (or WMI isn't there)
        ready: bool,
        asked: Instant,
    }

    fn shared() -> &'static Arc<Mutex<Snap>> {
        static SNAP: OnceLock<Arc<Mutex<Snap>>> = OnceLock::new();
        SNAP.get_or_init(|| {
            let snap = Arc::new(Mutex::new(Snap { zones: vec![], gpus: vec![], ready: false, asked: Instant::now() }));
            let s = snap.clone();
            let started = std::thread::Builder::new().name("gd-wmi-sensors".into()).spawn(move || run(&s));
            if started.is_err() {
                snap.lock().map(|mut g| g.ready = true).ok();
            }
            snap
        })
    }

    /// The latest thermal zones and GPUs; starts the reader if it isn't
    /// running. Empty until its first round is in.
    pub fn latest() -> (Vec<Zone>, Vec<Gpu>) {
        let Ok(mut g) = shared().lock() else { return (vec![], vec![]) };
        g.asked = Instant::now();
        (g.zones.clone(), g.gpus.clone())
    }

    /// Waits up to `limit` for the first round, then gives `latest()`.
    pub async fn wait_ready(limit: Duration) -> (Vec<Zone>, Vec<Gpu>) {
        let until = Instant::now() + limit;
        loop {
            let ready = shared().lock().map(|g| g.ready).unwrap_or(true);
            if ready || Instant::now() >= until {
                return latest();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn rows<T: for<'de> Deserialize<'de>>(con: &WMIConnection, q: &str) -> Vec<T> {
        con.raw_query(q).unwrap_or_default()
    }

    fn run(snap: &Mutex<Snap>) {
        let Ok(con) = WMIConnection::new() else {
            snap.lock().map(|mut g| g.ready = true).ok();
            return;
        };
        let mut controllers: Vec<(String, String, Option<String>)> = vec![];
        let mut listed: Option<Instant> = None;
        loop {
            if snap.lock().map(|g| g.ready && g.asked.elapsed() > IDLE).unwrap_or(false) {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            let zones: Vec<Zone> = rows::<ZoneRow>(
                &con,
                "SELECT Name, HighPrecisionTemperature FROM Win32_PerfFormattedData_Counters_ThermalZoneInformation",
            )
            .into_iter()
            .filter_map(|r| zone(&r.name, r.high_precision_temperature.and_then(|n| n.get())?))
            .collect();
            let engines: Vec<(String, f64)> = rows::<EngineRow>(
                &con,
                "SELECT Name, UtilizationPercentage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine",
            )
            .into_iter()
            .filter_map(|r| Some((r.name, r.utilization_percentage.and_then(|n| n.get())?)))
            .collect();
            let mem: Vec<(String, f64)> = rows::<MemRow>(
                &con,
                "SELECT Name, DedicatedUsage, SharedUsage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory",
            )
            .into_iter()
            .map(|r| {
                let v = r.dedicated_usage.and_then(|n| n.get()).unwrap_or(0.0) + r.shared_usage.and_then(|n| n.get()).unwrap_or(0.0);
                (r.name, v)
            })
            .collect();
            // the controllers rarely change: list them once a minute
            if listed.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
                controllers =
                    rows::<VideoRow>(&con, "SELECT Name, PNPDeviceID, DriverVersion FROM Win32_VideoController")
                        .into_iter()
                        .filter_map(|r| Some((r.name?, r.pnp.unwrap_or_default(), r.driver)))
                        .collect();
                listed = Some(Instant::now());
            }
            let found = gpus(&controllers, &gpu_util(&engines), &gpu_mem(&mem));
            if let Ok(mut g) = snap.lock() {
                g.zones = zones;
                g.gpus = found;
                g.ready = true;
            }
            std::thread::sleep(EVERY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luids_from_instances() {
        assert_eq!(
            luid_of("pid_35972_luid_0x00000000_0x00010BA5_phys_0_eng_0_engtype_3D").as_deref(),
            Some("0x00000000_0x00010ba5")
        );
        assert_eq!(luid_of("luid_0x00000000_0x00010BA5_phys_0").as_deref(), Some("0x00000000_0x00010ba5"));
        assert_eq!(luid_of("_Total"), None);
        assert_eq!(luid_of("luid_0x0_0x1_phys_0"), None);
    }

    #[test]
    fn gpu_use_is_the_busiest_engine_summed_over_processes() {
        let l = "luid_0x00000000_0x00010ba5";
        let s = |pid: u32, eng: u32, ty: &str, v: f64| (format!("pid_{pid}_{l}_phys_0_eng_{eng}_engtype_{ty}"), v);
        // as the EliteBook gave them, with an engine that has no type
        let u = gpu_util(&[
            s(35972, 0, "3D", 22.0),
            s(34172, 0, "3D", 10.0),
            s(35972, 1, "VideoDecode", 30.0),
            s(35972, 12, "", 1.0),
            s(13, 0, "3D", f64::NAN),
        ]);
        assert_eq!(u.get("0x00000000_0x00010ba5"), Some(&32.0));
        let full = gpu_util(&[s(1, 0, "3D", 80.0), s(2, 0, "3D", 70.0)]);
        assert_eq!(full.get("0x00000000_0x00010ba5"), Some(&100.0));
    }

    #[test]
    fn thermal_zones() {
        // the EliteBook's zones: CPU 71.05 °C, an empty graphics zone at 0 °C
        assert_eq!(zone(r"\_TZ.CPUZ", 3442.0), Some(("acpi:cpuz".into(), "CPU".into(), 71.1)));
        assert_eq!(zone(r"\_TZ.BATZ", 3022.0), Some(("acpi:batz".into(), "Battery".into(), 29.1)));
        assert_eq!(zone(r"\_TZ.GFXZ", 2732.0), None);
        assert_eq!(zone(r"\_TZ.PCHZ", 2732.0), None);
        assert_eq!(zone(r"\_TZ.TZ01", 3132.0).map(|z| z.1), Some("Zone TZ01".into()));
        assert_eq!(zone("x", 99999.0), None);
        let zs: Vec<_> =
            [(r"\_TZ.BATZ", 3022.0), (r"\_TZ.CPUZ", 3442.0)].iter().filter_map(|(i, v)| zone(i, *v)).collect();
        assert_eq!(cpu_zone(&zs), Some(71.1));
        assert_eq!(cpu_zone(&zs[..1]), None);
    }

    #[test]
    fn vendors() {
        assert_eq!(vendor(r"PCI\VEN_8086&DEV_5916&SUBSYS_827D103C&REV_02\3&11583659&0&10"), "intel");
        assert_eq!(vendor(r"pci\ven_10de&dev_2684"), "nvidia");
        assert_eq!(vendor(r"PCI\VEN_1002&DEV_73BF"), "amd");
        assert_eq!(vendor(r"ROOT\BasicDisplay\0000"), "other");
    }

    #[test]
    fn one_gpu_gets_the_busy_luid() {
        // the EliteBook: the Intel GPU and Microsoft's 8 KB software adapter
        let ctl = vec![(
            "Intel(R) HD Graphics 620".to_string(),
            r"PCI\VEN_8086&DEV_5916&SUBSYS_827D103C&REV_02\3&11583659&0&10".to_string(),
            Some("31.0.101.2130".to_string()),
        )];
        let mem = gpu_mem(&[
            ("luid_0x00000000_0x00012535_phys_0".into(), 8192.0),
            ("luid_0x00000000_0x00010BA5_phys_0".into(), 577_691_648.0),
        ]);
        let util = gpu_util(&[("pid_1_luid_0x00000000_0x00010BA5_phys_0_eng_0_engtype_3D".into(), 32.0)]);
        let g = gpus(&ctl, &util, &mem);
        assert_eq!(
            g,
            vec![Gpu {
                name: "Intel(R) HD Graphics 620".into(),
                vendor: "intel",
                driver: Some("31.0.101.2130".into()),
                util_pct: Some(32.0),
                mem_used_bytes: Some(577_691_648),
            }]
        );
        // idle: no engine row is busy, so use is 0, not unknown
        assert_eq!(gpus(&ctl, &HashMap::new(), &mem)[0].util_pct, Some(0.0));
    }

    #[test]
    fn two_gpus_get_names_but_no_guessed_readings() {
        let ctl = vec![
            ("Intel(R) UHD Graphics".to_string(), r"PCI\VEN_8086&DEV_9A49".to_string(), None),
            ("NVIDIA GeForce RTX 3050".to_string(), r"PCI\VEN_10DE&DEV_25A2".to_string(), None),
            ("Microsoft Basic Display Adapter".to_string(), r"ROOT\BasicDisplay\0000".to_string(), None),
        ];
        let mem = gpu_mem(&[("luid_0x00000000_0x00010ba5_phys_0".into(), 5e8)]);
        let g = gpus(&ctl, &HashMap::new(), &mem);
        assert_eq!(g.iter().map(|x| x.vendor).collect::<Vec<_>>(), vec!["intel", "nvidia"]);
        assert!(g.iter().all(|x| x.util_pct.is_none() && x.mem_used_bytes.is_none()));
        assert!(gpus(&[], &HashMap::new(), &mem).is_empty());
    }
}
