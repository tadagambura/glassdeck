//! Temperatures and GPU readings on Windows, from the performance counters
//! any user may read (PDH) and the adapter list (DXGI). No admin, no driver.
//!
//! - `\Thermal Zone Information(*)\High Precision Temperature`: the ACPI
//!   thermal zones (CPU, battery, charger, ...), in tenths of a kelvin. A zone
//!   with no sensor behind it reads 0 °C and is left out.
//! - `\GPU Engine(*)\Utilization Percentage`: one instance per process and
//!   engine. As in Task Manager, an engine's use is the sum over processes and
//!   a GPU's use is its busiest engine.
//! - `\GPU Adapter Memory(*)\Dedicated Usage` and `Shared Usage`: memory in
//!   use per GPU; the totals come from DXGI.
//!
//! The parsing below is plain Rust so the Linux tests cover it.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;

/// A thermal zone: stable id, label, °C.
pub type Zone = (String, String, f64);
/// A GPU reading: the adapter, its use in %, its memory in use.
pub type GpuReading = (Adapter, Option<f64>, Option<u64>);

/// A GPU's adapter LUID as the counter instances spell it:
/// `0x00000000_0x0000d1a3` (high part, low part), lower case.
pub fn luid_key(high: i32, low: u32) -> String {
    format!("0x{:08x}_0x{:08x}", high as u32, low)
}

/// The LUID in a GPU counter instance such as
/// `pid_1234_luid_0x00000000_0x0000D1A3_phys_0_eng_0_engtype_3D`.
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

/// Each GPU's use in percent, from `\GPU Engine(*)\Utilization Percentage`
/// samples: the busiest engine, its processes added up, at most 100.
pub fn gpu_util(samples: &[(String, f64)]) -> HashMap<String, f64> {
    let mut engines: HashMap<(String, String), f64> = HashMap::new();
    for (inst, v) in samples {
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

/// Memory in use per GPU from `\GPU Adapter Memory(*)\...Usage` samples
/// (instances such as `luid_0x00000000_0x0000D1A3_phys_0`).
pub fn gpu_mem(samples: &[(String, f64)]) -> HashMap<String, u64> {
    let mut out: HashMap<String, u64> = HashMap::new();
    for (inst, v) in samples {
        if let Some(luid) = luid_of(inst).filter(|_| v.is_finite() && *v >= 0.0) {
            *out.entry(luid).or_default() += *v as u64;
        }
    }
    out
}

/// A thermal zone reading: stable id, label and °C. `tenths_k` is the High
/// Precision Temperature (tenths of a kelvin). None for a zone with no sensor
/// (0 °C or below) or a reading no PC part gives.
pub fn zone(instance: &str, tenths_k: f64) -> Option<Zone> {
    let c = tenths_k / 10.0 - 273.15;
    if !c.is_finite() || c <= 0.5 || c > 150.0 {
        return None;
    }
    let name = instance.rsplit('.').next().unwrap_or(instance).trim_start_matches('\\').to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    // the names HP, Dell and Lenovo firmware use for their zones
    let label = match name.as_str() {
        "CPUZ" | "CPU" | "CPUT" => "CPU".to_string(),
        "GFXZ" | "GFX" => "Graphics".to_string(),
        "BATZ" | "BAT" => "Battery".to_string(),
        "CHGZ" => "Charger".to_string(),
        "PCHZ" | "PCH" => "Chipset".to_string(),
        "EXTZ" => "Case".to_string(),
        "LOCZ" => "Board".to_string(),
        "SKNZ" | "SKIN" => "Skin".to_string(),
        _ => format!("Zone {name}"),
    };
    Some((format!("acpi:{}", name.to_ascii_lowercase()), label, (c * 10.0).round() / 10.0))
}

/// The CPU's temperature among zone readings, if a zone is the CPU's.
pub fn cpu_zone(zones: &[Zone]) -> Option<f64> {
    zones.iter().find(|(_, label, _)| label == "CPU").map(|z| z.2)
}

/// "nvidia", "amd", "intel" or "other" from a PCI vendor id.
pub fn vendor(id: u32) -> &'static str {
    match id {
        0x10de => "nvidia",
        0x1002 | 0x1022 => "amd",
        0x8086 => "intel",
        _ => "other",
    }
}

/// One GPU as DXGI lists it.
#[derive(Debug, Clone)]
pub struct Adapter {
    pub luid: String,
    pub name: String,
    pub vendor: &'static str,
    pub mem_total_bytes: u64,
}

#[cfg(windows)]
pub use sys::Counters;

#[cfg(windows)]
mod sys {
    use super::{Adapter, GpuReading, Zone, gpu_mem, gpu_util, luid_key, vendor, zone};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    use windows::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
        PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };
    use windows::core::{HSTRING, PCWSTR};

    /// Microsoft's own adapters: the Basic Render Driver and remote displays.
    const MICROSOFT: u32 = 0x1414;

    /// An open PDH query with the counters this module reads.
    pub struct Counters {
        query: PDH_HQUERY,
        zones: Option<PDH_HCOUNTER>,
        engines: Option<PDH_HCOUNTER>,
        dedicated: Option<PDH_HCOUNTER>,
        shared: Option<PDH_HCOUNTER>,
        adapters: Vec<Adapter>,
    }

    // The handles are only used by whoever owns the Counters (behind the
    // module's mutex or inside one subscriber's stream), one call at a time.
    unsafe impl Send for Counters {}

    impl Drop for Counters {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    fn add(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
        let mut c = PDH_HCOUNTER::default();
        let path = HSTRING::from(path);
        (unsafe { PdhAddEnglishCounterW(query, &path, 0, &mut c) } == 0).then_some(c)
    }

    /// Every instance's value; instances without a valid reading are left out.
    fn read(counter: Option<PDH_HCOUNTER>) -> Vec<(String, f64)> {
        let Some(c) = counter else { return vec![] };
        let (mut bytes, mut count) = (0u32, 0u32);
        let r = unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut count, None) };
        if r != PDH_MORE_DATA || bytes == 0 {
            return vec![];
        }
        // u64 storage keeps the items (pointer + f64) aligned
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items)) } != 0 {
            return vec![];
        }
        let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
        items
            .iter()
            // 0: valid, 1: new data
            .filter(|it| it.FmtValue.CStatus <= 1)
            .map(|it| {
                (unsafe { it.szName.to_string() }.unwrap_or_default(), unsafe { it.FmtValue.Anonymous.doubleValue })
            })
            .collect()
    }

    fn adapters() -> Vec<Adapter> {
        let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return vec![] };
        let mut out = vec![];
        for i in 0.. {
            let Ok(a) = (unsafe { f.EnumAdapters1(i) }) else { break };
            let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == MICROSOFT {
                continue;
            }
            let len = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
            let name = String::from_utf16_lossy(&d.Description[..len]).trim().to_string();
            out.push(Adapter {
                luid: luid_key(d.AdapterLuid.HighPart, d.AdapterLuid.LowPart),
                name: if name.is_empty() { "GPU".into() } else { name },
                vendor: vendor(d.VendorId),
                mem_total_bytes: (d.DedicatedVideoMemory + d.SharedSystemMemory) as u64,
            });
        }
        out
    }

    impl Counters {
        /// Opens the query and takes a first sample (rates need two).
        pub fn new() -> Option<Self> {
            let mut query = PDH_HQUERY::default();
            if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
                return None;
            }
            let zones = add(query, r"\Thermal Zone Information(*)\High Precision Temperature");
            let engines = add(query, r"\GPU Engine(*)\Utilization Percentage");
            let dedicated = add(query, r"\GPU Adapter Memory(*)\Dedicated Usage");
            let shared = add(query, r"\GPU Adapter Memory(*)\Shared Usage");
            let c = Self { query, zones, engines, dedicated, shared, adapters: adapters() };
            c.collect();
            Some(c)
        }

        fn collect(&self) {
            unsafe { PdhCollectQueryData(self.query) };
        }

        /// The GPUs DXGI lists (not Microsoft's software ones).
        pub fn adapters(&self) -> &[Adapter] {
            &self.adapters
        }

        /// Takes a new sample: thermal zones as (id, label, °C), and each GPU
        /// as (adapter, use %, memory in use).
        pub fn sample(&mut self) -> (Vec<Zone>, Vec<GpuReading>) {
            self.collect();
            let zones: Vec<_> = read(self.zones).iter().filter_map(|(i, v)| zone(i, *v)).collect();
            let util = gpu_util(&read(self.engines));
            let mut mem = gpu_mem(&read(self.dedicated));
            for (luid, v) in gpu_mem(&read(self.shared)) {
                *mem.entry(luid).or_default() += v;
            }
            // a driver restart gives a GPU a new LUID: list the adapters again
            if util.keys().any(|l| !self.adapters.iter().any(|a| &a.luid == l)) {
                self.adapters = adapters();
            }
            let gpus = self
                .adapters
                .iter()
                .map(|a| (a.clone(), util.get(&a.luid).map(|u| (u * 10.0).round() / 10.0), mem.get(&a.luid).copied()))
                .collect();
            (zones, gpus)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luids_from_instances() {
        assert_eq!(
            luid_of("pid_1234_luid_0x00000000_0x0000D1A3_phys_0_eng_0_engtype_3D").as_deref(),
            Some("0x00000000_0x0000d1a3")
        );
        assert_eq!(luid_of("luid_0x00000000_0x0000D1A3_phys_0").as_deref(), Some("0x00000000_0x0000d1a3"));
        assert_eq!(luid_of("_Total"), None);
        assert_eq!(luid_of("luid_0x0_0x1_phys_0"), None);
        assert_eq!(luid_key(0, 0xD1A3), "0x00000000_0x0000d1a3");
        assert_eq!(luid_key(-1, 1), "0xffffffff_0x00000001");
    }

    #[test]
    fn gpu_use_is_the_busiest_engine_summed_over_processes() {
        let l = "luid_0x00000000_0x0000d1a3";
        let s = |pid: u32, eng: u32, ty: &str, v: f64| (format!("pid_{pid}_{l}_phys_0_eng_{eng}_engtype_{ty}"), v);
        let u = gpu_util(&[
            s(10, 0, "3D", 20.0),
            s(11, 0, "3D", 15.5),
            s(10, 1, "VideoDecode", 30.0),
            s(12, 2, "Copy", 1.0),
            s(13, 0, "3D", f64::NAN),
        ]);
        assert_eq!(u.get("0x00000000_0x0000d1a3"), Some(&35.5));
        let full = gpu_util(&[s(1, 0, "3D", 80.0), s(2, 0, "3D", 70.0)]);
        assert_eq!(full.get("0x00000000_0x0000d1a3"), Some(&100.0));
    }

    #[test]
    fn gpu_memory_adds_up_per_adapter() {
        let m = gpu_mem(&[
            ("luid_0x00000000_0x0000d1a3_phys_0".into(), 1000.0),
            ("luid_0x00000000_0x0000d1a3_phys_1".into(), 24.0),
            ("luid_0x00000000_0x0000beef_phys_0".into(), 5.0),
        ]);
        assert_eq!(m.get("0x00000000_0x0000d1a3"), Some(&1024));
        assert_eq!(m.get("0x00000000_0x0000beef"), Some(&5));
    }

    #[test]
    fn thermal_zones() {
        // the EliteBook's zones: CPU 64.05 °C, an empty graphics zone at 0 °C
        assert_eq!(zone(r"\_TZ.CPUZ", 3372.0), Some(("acpi:cpuz".into(), "CPU".into(), 64.1)));
        assert_eq!(zone(r"\_TZ.BATZ", 3022.0), Some(("acpi:batz".into(), "Battery".into(), 29.1)));
        assert_eq!(zone(r"\_TZ.GFXZ", 2732.0), None);
        assert_eq!(zone(r"\_TZ.TZ01", 3132.0).map(|z| z.1), Some("Zone TZ01".into()));
        assert_eq!(zone("x", 99999.0), None);
        let zs: Vec<_> =
            [(r"\_TZ.BATZ", 3022.0), (r"\_TZ.CPUZ", 3372.0)].iter().filter_map(|(i, v)| zone(i, *v)).collect();
        assert_eq!(cpu_zone(&zs), Some(64.1));
        assert_eq!(cpu_zone(&zs[..1]), None);
    }

    #[test]
    fn vendors() {
        assert_eq!(vendor(0x8086), "intel");
        assert_eq!(vendor(0x10de), "nvidia");
        assert_eq!(vendor(0x1002), "amd");
        assert_eq!(vendor(0x5143), "other");
    }
}
