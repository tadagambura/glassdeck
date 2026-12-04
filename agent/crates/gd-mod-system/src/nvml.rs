//! NVIDIA GPUs through NVML (libnvidia-ml, loaded at run time). A call takes
//! about a millisecond, where `nvidia-smi -q -x` takes ~140 ms and a process
//! each second. Without the library (no NVIDIA driver) `init` gives None and
//! the module falls back to nvidia-smi.

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

use crate::parse::Gpu;

pub struct NvmlGpus(Nvml);

impl NvmlGpus {
    /// Loads the library. Blocking (dlopen): call it off the async threads.
    pub fn init() -> Option<Self> {
        Nvml::init().ok().map(Self)
    }

    /// Every GPU's readings; a reading the card doesn't support is None.
    pub fn read(&self) -> Vec<Gpu> {
        let n = self.0.device_count().unwrap_or(0);
        let driver = self.0.sys_driver_version().ok();
        (0..n)
            .filter_map(|i| self.0.device_by_index(i).ok())
            .map(|d| {
                let mem = d.memory_info().ok();
                Gpu {
                    name: d.name().unwrap_or_else(|_| "NVIDIA GPU".into()),
                    driver: driver.clone(),
                    util_pct: d.utilization_rates().ok().map(|u| f64::from(u.gpu)),
                    temp_c: d.temperature(TemperatureSensor::Gpu).ok().map(f64::from),
                    fan_pct: d.fan_speed(0).ok().map(f64::from),
                    power_w: d.power_usage().ok().map(|mw| (f64::from(mw) / 100.0).round() / 10.0),
                    mem_used_bytes: mem.as_ref().map(|m| m.used),
                    mem_total_bytes: mem.as_ref().map(|m| m.total),
                }
            })
            .collect()
    }
}
