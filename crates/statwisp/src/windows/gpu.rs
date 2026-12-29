use super::{Hardware, connect, wmi_error};
use crate::{
    Sources,
    gpu::engines::{Engine, Engines},
    settings::Sampling,
};
use statwisp_core::{Measurement, Snapshot, Unavailable, VideoMemory};
use winsafe::{
    co::DXGI_ADAPTER_FLAG,
    prelude::{dxgi_IDXGIAdapter1, dxgi_IDXGIFactory1},
};

const NVIDIA: u32 = 0x10de;
const AMD: u32 = 0x1002;
const INTEL: u32 = 0x8086;

pub(super) fn matches_vendor(vendor: u32, parent: &str) -> bool {
    match vendor {
        AMD => parent.starts_with("/gpu-amd/") || parent.starts_with("/atigpu/"),
        INTEL => {
            parent.starts_with("/gpu-intel/")
                || parent.starts_with("/gpu-intel-integrated/")
                || parent.starts_with("/intelgpu/")
        }
        NVIDIA => parent.starts_with("/gpu-nvidia/") || parent.starts_with("/nvidiagpu/"),
        _ => false,
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Memory {
    dedicated_usage: u64,
}

pub(crate) struct GpuAdapter {
    factory: winsafe::IDXGIFactory1,
    instance: String,
    engine_query: String,
    memory_query: String,
    engines: Engines,
    total: u64,
    monitor_vendor: Option<u32>,
}

impl GpuAdapter {
    pub fn discover(index: Option<u32>, include_nvidia: bool) -> Measurement<Self> {
        let factory = winsafe::CreateDXGIFactory1().map_err(|_| Unavailable::DriverUnavailable)?;
        let mut adapters = Vec::new();
        for adapter in factory.EnumAdapters1() {
            let desc = adapter
                .and_then(|adapter| adapter.GetDesc1())
                .map_err(|_| Unavailable::TemporarilyUnavailable)?;
            if !desc
                .flags
                .has(DXGI_ADAPTER_FLAG::SOFTWARE | DXGI_ADAPTER_FLAG::REMOTE)
                && (desc.VendorId != NVIDIA || include_nvidia)
            {
                adapters.push(desc);
            }
        }
        if include_nvidia {
            adapters.sort_by_key(|desc| desc.VendorId != NVIDIA);
        }
        let adapter = adapters
            .get(index.unwrap_or(0) as usize)
            .ok_or(Unavailable::Unsupported)?;
        let luid = adapter.AdapterLuid;
        let instance = format!(
            "luid_0x{:08x}_0x{:08x}_phys_0",
            luid.high_part(),
            luid.low_part()
        );
        let engine_query = format!(
            "SELECT Name, RunningTime, Timestamp_Sys100NS FROM Win32_PerfRawData_GPUPerformanceCounters_GPUEngine WHERE Name LIKE '%{instance}_eng_%'"
        );
        let memory_query = format!(
            "SELECT DedicatedUsage FROM Win32_PerfRawData_GPUPerformanceCounters_GPUAdapterMemory WHERE Name = '{instance}'"
        );
        // Hardware-monitor namespaces do not expose the adapter LUID.
        let unique = adapters
            .iter()
            .filter(|other| other.VendorId == adapter.VendorId)
            .count()
            == 1;
        Ok(Self {
            factory,
            instance,
            engine_query,
            memory_query,
            engines: Engines::default(),
            total: adapter.DedicatedVideoMemory as u64,
            monitor_vendor: unique.then_some(adapter.VendorId),
        })
    }

    pub fn sample(
        &mut self,
        sources: Sources,
        sampling: &Sampling,
        hardware: &mut Hardware,
        snapshot: &mut Snapshot,
    ) -> Measurement<()> {
        if !self.factory.IsCurrent() {
            return Err(Unavailable::TemporarilyUnavailable);
        }
        if sources.gpu_sensors() {
            hardware.monitor_gpu = self.monitor_vendor;
        }
        if !sources.gpu {
            self.engines = Engines::default();
            if !sources.vram {
                return Ok(());
            }
        }
        let wmi = hardware.system.get(connect)?;
        let mut reconnect = false;
        if sources.gpu {
            snapshot.gpu_percent = match wmi.raw_query::<Engine>(&self.engine_query) {
                Ok(rows) => self
                    .engines
                    .sample(rows, &self.instance, sampling.interval_ms),
                Err(error) => {
                    self.engines = Engines::default();
                    let reason = wmi_error(error);
                    reconnect = reason == Unavailable::TemporarilyUnavailable;
                    Err(reason)
                }
            };
        }
        if sources.vram && self.total != 0 {
            snapshot.vram = wmi
                .raw_query::<Memory>(&self.memory_query)
                .map_err(wmi_error)
                .inspect_err(|reason| reconnect |= *reason == Unavailable::TemporarilyUnavailable)
                .and_then(|rows| {
                    rows.first()
                        .ok_or(Unavailable::TemporarilyUnavailable)
                        .and_then(|row| VideoMemory::from_bytes(row.dedicated_usage, self.total))
                });
        }
        if reconnect {
            hardware.system = Default::default();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metric, Settings};
    use std::{thread, time::Instant};

    #[test]
    #[ignore = "requires a Windows desktop with WDDM engine counters"]
    fn read_native_adapter_without_vendor_libraries() {
        let mut adapter = GpuAdapter::discover(None, true).expect("desktop adapter");
        let settings = Settings::defaults().expect("settings");
        let mut hardware = Hardware::default();
        let sources = Sources::for_metrics(&[Metric::Gpu, Metric::Vram], false);
        let mut sample = || {
            let mut snapshot = sources.snapshot(Instant::now());
            adapter
                .sample(
                    sources,
                    &settings.draft().sampling,
                    &mut hardware,
                    &mut snapshot,
                )
                .expect("WMI connection");
            snapshot
        };
        let first = sample();
        thread::sleep(settings.interval());
        let second = sample();
        println!(
            "WDDM GPU {:?}, dedicated memory {:?}",
            second.gpu_percent, second.vram
        );
        assert_eq!(first.gpu_percent, Err(Unavailable::Initializing));
        assert!(
            second
                .gpu_percent
                .is_ok_and(|value| (0.0..=100.0).contains(&value))
        );
        if adapter.total > 0 {
            assert!(
                second
                    .vram
                    .is_ok_and(|m| m.total == adapter.total && m.used <= m.total)
            );
        }
    }
}
