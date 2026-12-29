#[cfg(any(target_os = "windows", test))]
pub(crate) mod engines;

use crate::{Sources, connection::Connection, platform, settings::Sampling};
#[cfg(target_os = "windows")]
use nvml_wrapper::{
    Nvml,
    enum_wrappers::device::{Clock, TemperatureSensor},
    error::NvmlError,
};
#[cfg(target_os = "linux")]
use singe_nvml::{
    error::Error as NvmlError,
    library::Library as Nvml,
    types::{ClockType as Clock, InitFlags, TemperatureSensor},
};
use statwisp_core::{Measurement, Snapshot, Unavailable, VideoMemory};

#[derive(Default)]
pub(super) struct Collector {
    selected: Option<u32>,
    provider: Connection<Provider>,
}

enum Provider {
    Nvml(Box<Nvml>, u32),
    #[cfg(target_os = "windows")]
    Nvapi(windows::Adapter, Connection<Box<Nvml>>),
    Native(Box<platform::GpuAdapter>),
}

impl Collector {
    pub fn sample(
        &mut self,
        sources: Sources,
        sampling: &Sampling,
        hardware: &mut platform::Hardware,
        snapshot: &mut Snapshot,
    ) {
        if !sources.graphics() {
            self.provider = Connection::default();
            return;
        }
        if self.selected != sampling.gpu_index {
            self.selected = sampling.gpu_index;
            self.provider = Connection::default();
        }
        if let Err(reason) = self.provider.read(
            || Provider::discover(self.selected),
            |provider| provider.sample(sources, sampling, hardware, snapshot),
        ) {
            unavailable(snapshot, reason);
        }
    }
}

fn unavailable(snapshot: &mut Snapshot, reason: Unavailable) {
    for field in [
        &mut snapshot.gpu_percent,
        &mut snapshot.gpu_sensors.frequency_mhz,
        &mut snapshot.gpu_sensors.power_w,
        &mut snapshot.gpu_sensors.temperature_c,
    ] {
        if *field == Err(Unavailable::Unsupported) {
            *field = Err(reason);
        }
    }
    if matches!(snapshot.vram, Err(Unavailable::Unsupported)) {
        snapshot.vram = Err(reason);
    }
}

impl Provider {
    fn discover(selected: Option<u32>) -> Measurement<Self> {
        #[cfg(target_os = "windows")]
        if selected.unwrap_or(0) == 0
            && let Ok(system) = winsafe::GetSystemDirectory()
            && let Some(adapter) = windows::Adapter::open(&system)
        {
            return Ok(Self::Nvapi(adapter, Connection::default()));
        }
        let mut count = 0;
        let mut last_error = None;
        match load_nvml().and_then(|library| {
            let count = library.device_count().map_err(nvml_error)?;
            Ok((library, count))
        }) {
            Ok((library, devices)) => {
                count = devices;
                let indices = match selected {
                    Some(i) if i < count => i..i + 1,
                    Some(_) => 0..0,
                    None => 0..count,
                };
                for index in indices {
                    #[cfg(target_os = "linux")]
                    let available = library.device(index).map(drop);
                    #[cfg(target_os = "windows")]
                    let available = library.device_by_index(index).map(drop);
                    match available {
                        Ok(()) => return Ok(Self::Nvml(library, index)),
                        Err(error) if selected.is_some() => return Err(nvml_error(error)),
                        Err(error) => last_error = Some(nvml_error(error)),
                    }
                }
            }
            Err(Unavailable::PermissionDenied) => last_error = Some(Unavailable::PermissionDenied),
            Err(_) => {}
        }
        // NVIDIA devices retain their native indices. Other adapters follow in platform order.
        let native = selected.and_then(|index| index.checked_sub(count));
        platform::GpuAdapter::discover(native, count == 0)
            .map(Box::new)
            .map(Self::Native)
            .map_err(|reason| last_error.unwrap_or(reason))
    }

    fn sample(
        &mut self,
        sources: Sources,
        sampling: &Sampling,
        hardware: &mut platform::Hardware,
        snapshot: &mut Snapshot,
    ) -> Measurement<()> {
        match self {
            Self::Native(adapter) => adapter.sample(sources, sampling, hardware, snapshot),
            Self::Nvml(library, index) => sample_nvml(library, *index, sources, snapshot),
            #[cfg(target_os = "windows")]
            Self::Nvapi(adapter, sensors) => {
                if sources.gpu
                    && let Some(percent) = adapter.usage()
                {
                    snapshot.gpu_percent = Ok(percent);
                }
                if sources.vram
                    && let Some(memory) = adapter.memory()
                {
                    snapshot.vram = Ok(memory);
                }
                if !sources.gpu_sensors()
                    && (!sources.gpu || snapshot.gpu_percent.is_ok())
                    && (!sources.vram || snapshot.vram.is_ok())
                {
                    return Ok(());
                }
                if let Err(reason) = sensors.read(
                    || adapter.sensors(),
                    |library| sample_nvml(library, 0, sources, snapshot),
                ) {
                    if (sources.gpu || sources.vram)
                        && snapshot.gpu_percent.is_err()
                        && snapshot.vram.is_err()
                    {
                        return Err(reason);
                    }
                    unavailable(snapshot, reason);
                }
                Ok(())
            }
        }
    }
}

fn sample_nvml(
    library: &Nvml,
    index: u32,
    sources: Sources,
    snapshot: &mut Snapshot,
) -> Measurement<()> {
    #[cfg(target_os = "linux")]
    let device = library.device(index).map_err(nvml_error)?;
    #[cfg(target_os = "windows")]
    let device = library.device_by_index(index).map_err(nvml_error)?;

    if sources.gpu_freq {
        #[cfg(target_os = "linux")]
        let clock = device.clock(Clock::Graphics);
        #[cfg(target_os = "windows")]
        let clock = device.clock_info(Clock::Graphics);
        snapshot.gpu_sensors.frequency_mhz = clock.map(|n| n as f32).map_err(nvml_error);
    }
    if sources.gpu_temp {
        #[cfg(target_os = "linux")]
        let temperature = device
            .temperature_reading(TemperatureSensor::Gpu)
            .map_err(nvml_error)
            .or_else(|reason| {
                // Older NVML libraries expose thermal settings but lack the versioned temperature query.
                if !matches!(
                    reason,
                    Unavailable::DriverUnavailable | Unavailable::Unsupported
                ) {
                    return Err(reason);
                }
                device
                    .thermal_settings(0)
                    .map_err(nvml_error)?
                    .sensors
                    .iter()
                    .find(|s| s.target == singe_nvml::types::ThermalTarget::Gpu)
                    .and_then(|s| u32::try_from(s.current_temp).ok())
                    .ok_or(Unavailable::Unsupported)
            });
        #[cfg(target_os = "windows")]
        let temperature = device
            .temperature(TemperatureSensor::Gpu)
            .map_err(nvml_error);
        snapshot.gpu_sensors.temperature_c = temperature.and_then(|n| {
            (n <= 150)
                .then_some(n as f32)
                .ok_or(Unavailable::TemporarilyUnavailable)
        });
    }
    if sources.gpu_power {
        snapshot.gpu_sensors.power_w = device
            .power_usage()
            .map(|mw| mw as f32 / 1000.)
            .or_else(|error| sampled_power(&device).ok_or_else(|| nvml_error(error)));
    }
    if sources.gpu && snapshot.gpu_percent.is_err() {
        #[cfg(target_os = "linux")]
        let usage = device.utilization();
        #[cfg(target_os = "windows")]
        let usage = device.utilization_rates();
        snapshot.gpu_percent = usage.map_err(nvml_error).and_then(|u| {
            (u.gpu <= 100)
                .then_some(u.gpu as f32)
                .ok_or(Unavailable::TemporarilyUnavailable)
        });
    }
    if sources.vram && snapshot.vram.is_err() {
        snapshot.vram = device
            .memory_info()
            .map_err(nvml_error)
            .and_then(|m| VideoMemory::from_bytes(m.used, m.total));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn load_nvml() -> Measurement<Box<Nvml>> {
    Nvml::create(InitFlags::empty())
        .map(Box::new)
        .map_err(nvml_error)
}

#[cfg(target_os = "windows")]
fn load_nvml() -> Measurement<Box<Nvml>> {
    let system = winsafe::GetSystemDirectory().map_err(|_| Unavailable::DriverUnavailable)?;
    let library = std::path::PathBuf::from(system).join("nvml.dll");
    Nvml::builder()
        .lib_path(library.as_os_str())
        .init()
        .map(Box::new)
        .map_err(nvml_error)
}

#[cfg(target_os = "linux")]
fn nvml_error(error: NvmlError) -> Unavailable {
    use singe_nvml::error::Status;
    match error {
        NvmlError::Nvml {
            code: Status::NoPermission,
        } => Unavailable::PermissionDenied,
        NvmlError::Nvml {
            code: Status::NotSupported | Status::FunctionNotFound,
        } => Unavailable::Unsupported,
        NvmlError::Load(_)
        | NvmlError::Nvml {
            code: Status::LibraryNotFound | Status::DriverNotLoaded | Status::LibRmVersionMismatch,
        } => Unavailable::DriverUnavailable,
        _ => Unavailable::TemporarilyUnavailable,
    }
}

#[cfg(target_os = "windows")]
fn nvml_error(error: NvmlError) -> Unavailable {
    match error {
        NvmlError::NoPermission => Unavailable::PermissionDenied,
        NvmlError::NotSupported | NvmlError::FunctionNotFound => Unavailable::Unsupported,
        NvmlError::DriverNotLoaded
        | NvmlError::LibloadingError(_)
        | NvmlError::LibraryNotFound
        | NvmlError::LibRmVersionMismatch => Unavailable::DriverUnavailable,
        _ => Unavailable::TemporarilyUnavailable,
    }
}

// Some drivers expose total power samples even when the direct query is unsupported.
fn sampled_power(
    #[cfg(target_os = "windows")] device: &nvml_wrapper::Device<'_>,
    #[cfg(target_os = "linux")] device: &singe_nvml::device::Device,
) -> Option<f32> {
    use std::time::SystemTime;

    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_micros() as u64;
    let since = now.saturating_sub(3_000_000);
    #[cfg(target_os = "windows")]
    let samples = device
        .samples(nvml_wrapper::enum_wrappers::device::Sampling::Power, since)
        .ok()?;
    #[cfg(target_os = "linux")]
    let samples = device
        .samples(singe_nvml::types::SamplingType::TotalPower, since)
        .ok()?
        .samples;
    // The driver may publish samples in batches. Anchor the average to its newest sample.
    let latest = samples.iter().map(|s| s.timestamp).max()?;
    if latest < since || latest > now.saturating_add(1_000_000) {
        return None;
    }
    let mut total = 0_u64;
    let mut count = 0_u32;
    for sample in samples {
        if latest - sample.timestamp >= 1_000_000 {
            continue;
        }
        let mw = match sample.value {
            #[cfg(target_os = "windows")]
            nvml_wrapper::enums::device::SampleValue::U32(mw) => mw,
            #[cfg(target_os = "linux")]
            singe_nvml::types::FieldValue::UnsignedInt(mw) => mw,
            _ => continue,
        };
        total += u64::from(mw);
        count += 1;
    }
    (count > 0).then(|| total as f32 / count as f32 / 1000.)
}

#[cfg(target_os = "windows")]
mod windows {
    use super::{Measurement, Nvml, Unavailable, load_nvml, nvml_error};
    use nvapi::{PhysicalGpu, UtilizationDomain};
    use statwisp_core::VideoMemory;

    struct Session;

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = nvapi::unload();
        }
    }

    pub(crate) struct Adapter {
        device: PhysicalGpu,
        _session: Session,
    }

    impl Adapter {
        pub(super) fn open(system: &str) -> Option<Self> {
            let dll = if cfg!(target_pointer_width = "64") {
                "nvapi64.dll"
            } else {
                "nvapi.dll"
            };
            // Preload the system copy before the bindings look it up by name.
            let _library = winsafe::HINSTANCE::LoadLibrary(&format!(r"{system}\{dll}")).ok()?;
            nvapi::initialize().ok()?;
            let session = Session;
            // Keep NVML's device ordering on multi-GPU systems.
            let [device] = PhysicalGpu::enumerate().ok()?.try_into().ok()?;
            let adapter = Self {
                device,
                _session: session,
            };
            adapter.usage()?;
            adapter.memory()?;
            Some(adapter)
        }

        pub(super) fn usage(&self) -> Option<f32> {
            let domains = self.device.dynamic_pstates_info().ok()?;
            let value = domains.get(&UtilizationDomain::Graphics)?.0;
            (value <= 100).then_some(value as f32)
        }

        pub(super) fn sensors(&self) -> Measurement<Box<Nvml>> {
            let library = load_nvml()?;
            if library.device_count().map_err(nvml_error)? != 1 {
                return Err(Unavailable::Unsupported);
            }
            let pci = self
                .device
                .pci_identifiers()
                .map_err(|_| Unavailable::Unsupported)?;
            let info = library
                .device_by_index(0)
                .and_then(|device| device.pci_info())
                .map_err(nvml_error)?;
            if info.pci_device_id != pci.device_id
                || info.pci_sub_system_id != Some(pci.subsystem_id)
            {
                return Err(Unavailable::Unsupported);
            }
            Ok(library)
        }

        pub(super) fn memory(&self) -> Option<VideoMemory> {
            let m = self.device.memory_info().ok()?;
            // Exclude memory reserved by the driver from the usage count.
            let used = m
                .dedicated_available
                .0
                .checked_sub(m.dedicated_available_current.0)?;
            let total = m.dedicated.0;
            VideoMemory::from_bytes(u64::from(used) << 10, u64::from(total) << 10).ok()
        }
    }
}
