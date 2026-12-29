mod gpu;

use crate::connection::Connection;
pub(super) use gpu::GpuAdapter;
use statwisp_core::{Measurement, Unavailable};
use std::time::{Duration, Instant};

use sysinfo::{DiskRefreshKind, Disks};

#[derive(Default)]
pub(super) struct CpuTimes {
    previous: Option<(u64, u64)>,
}

impl CpuTimes {
    pub fn new() -> Option<Self> {
        // GetSystemTimes is scoped to one processor group on large machines.
        let count = std::thread::available_parallelism().ok()?;
        (count.get() < 64).then(Self::default)
    }

    pub fn sample(&mut self) -> Option<f32> {
        let previous = self.previous.take();
        let (idle, kernel, user) = winsafe::GetSystemTimes().ok()?;
        let idle = u64::from(idle);
        let total = u64::from(kernel).checked_add(user.into())?;
        self.previous = Some((idle, total));
        let (old_idle, old_total) = previous?;
        let elapsed = total.checked_sub(old_total)?;
        let busy = elapsed.checked_sub(idle.checked_sub(old_idle)?)?;
        (elapsed > 0).then(|| 100.0 * busy as f32 / elapsed as f32)
    }
}

#[derive(Default)]
pub(super) struct VolumeList {
    drives: u32,
    scanned: Option<Instant>,
}

impl VolumeList {
    pub fn refresh(&mut self, disks: &mut Disks, refresh: DiskRefreshKind) {
        let drives = winsafe::GetLogicalDrives();
        // Folder-mounted volumes can change without changing the drive-letter mask.
        if drives == 0
            || drives != self.drives
            || self
                .scanned
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(10))
        {
            disks.refresh_specifics(true, refresh);
            self.drives = drives;
            self.scanned = Some(Instant::now());
        } else {
            for disk in disks.iter_mut() {
                disk.refresh_specifics(refresh);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Hardware {
    system: Connection<wmi::WMIConnection>,
    frequency: Option<Processor>,
    monitor: Connection<wmi::WMIConnection>,
    monitor_gpu: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct DiskTotal {
    percent_idle_time: u64,
    #[serde(rename = "Timestamp_Sys100NS")]
    timestamp: u64,
}

impl DiskTotal {
    pub fn activity(&self, previous: &Self) -> Option<f32> {
        let elapsed = self.timestamp.checked_sub(previous.timestamp)?;
        let idle = self
            .percent_idle_time
            .checked_sub(previous.percent_idle_time)?;
        let busy = elapsed.saturating_sub(idle);
        (elapsed > 0).then(|| 100.0 * busy as f32 / elapsed as f32)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EnergyMeter {
    energy: u64,
    time: u64,
}

#[derive(serde::Deserialize)]
struct Processor {
    #[serde(rename = "ProcessorFrequency")]
    base_mhz: u32,
    #[serde(rename = "PercentProcessorPerformance")]
    performance: u64,
    #[serde(rename = "PercentProcessorPerformance_Base")]
    ticks: u32,
}

impl Processor {
    fn frequency(&self, previous: &Self) -> Option<f32> {
        let ticks = self.ticks.wrapping_sub(previous.ticks);
        let performance = self.performance.checked_sub(previous.performance)?;
        let mhz = self.base_mhz as f64 * performance as f64 / (100. * f64::from(ticks));
        (mhz > 0. && mhz < 15000.).then_some(mhz as f32)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Sensor {
    parent: String,
    sensor_type: String,
    name: String,
    value: Option<f32>,
}

fn wmi_error(error: wmi::WMIError) -> Unavailable {
    if let wmi::WMIError::HResultError { hres } = error {
        return match hres as u32 {
            0x8004_1003 | 0x8007_0005 => Unavailable::PermissionDenied,
            0x8004_100e | 0x8004_1010 => Unavailable::Unsupported,
            _ => Unavailable::TemporarilyUnavailable,
        };
    }
    Unavailable::TemporarilyUnavailable
}

fn connect() -> Measurement<wmi::WMIConnection> {
    wmi::WMIConnection::new().map_err(wmi_error)
}

impl crate::HardwareSensors for Hardware {
    fn collect(
        &mut self,
        sources: crate::Sources,
        baseline: &mut crate::Baseline,
        snapshot: &mut crate::Snapshot,
    ) {
        let previous = self.frequency.take();
        if (sources.activity || sources.cpu_power || sources.cpu_freq)
            && let Ok(wmi) = self.system.get(connect)
        {
            if sources.activity {
                let query = "SELECT PercentIdleTime, Timestamp_Sys100NS \
                    FROM Win32_PerfRawData_PerfDisk_PhysicalDisk WHERE Name = '_Total'";
                baseline.disk_total = wmi
                    .raw_query::<DiskTotal>(query)
                    .ok()
                    .and_then(|mut rows| rows.pop());
            }
            if sources.cpu_freq {
                let query = "SELECT ProcessorFrequency, PercentProcessorPerformance, PercentProcessorPerformance_Base \
                    FROM Win32_PerfRawData_Counters_ProcessorInformation WHERE Name = '_Total'";
                self.frequency = wmi
                    .raw_query::<Processor>(query)
                    .ok()
                    .and_then(|mut rows| rows.pop());
                if let (Some(before), Some(now)) = (previous, &self.frequency) {
                    snapshot.cpu_sensors.frequency_mhz = now
                        .frequency(&before)
                        .ok_or(Unavailable::TemporarilyUnavailable);
                }
            }
            if sources.cpu_power {
                let query = "SELECT Energy, Time FROM Win32_PerfRawData_PowerMeterCounter_EnergyMeter \
                    WHERE Name = 'RAPL_Package0_PKG'";
                if let Ok(rows) = wmi.raw_query::<EnergyMeter>(query)
                    && let Some(row) = rows.first()
                {
                    // Windows EMI reports accumulated energy in picowatt-hours.
                    baseline.package_joules = Some(row.energy as f64 * 3.6e-9);
                    baseline.energy_clock = Some(Duration::from_millis(row.time));
                }
            }
        }
        let gpu = self.monitor_gpu.take();
        let cpu_power = sources.cpu_power && baseline.package_joules.is_none();
        if !(cpu_power || sources.cpu_temp || sources.fan || gpu.is_some()) {
            return;
        }
        let mut kinds = Vec::new();
        if cpu_power || (gpu.is_some() && sources.gpu_power) {
            kinds.push("SensorType = 'Power'");
        }
        if sources.cpu_temp || (gpu.is_some() && sources.gpu_temp) {
            kinds.push("SensorType = 'Temperature'");
        }
        if sources.fan {
            kinds.push("SensorType = 'Fan'");
        }
        if gpu.is_some() && sources.gpu_freq {
            kinds.push("SensorType = 'Clock'");
        }
        let sensors = self.sensors(&kinds);
        let get = |kind: &str, accept: &dyn Fn(&Sensor) -> bool| {
            sensors
                .as_ref()
                .map_err(|&reason| reason)?
                .iter()
                .filter(|s| s.sensor_type == kind && accept(s))
                .filter_map(|s| s.value)
                .filter(|n| {
                    n.is_finite()
                        && match kind {
                            "Temperature" => (-100.0..=150.0).contains(n),
                            "Fan" => (0.0..=100_000.0).contains(n),
                            _ => *n >= 0.0,
                        }
                })
                .reduce(f32::max)
                .ok_or(Unavailable::Unsupported)
        };
        if cpu_power {
            snapshot.cpu_sensors.power_w = get("Power", &|s| {
                s.parent.contains("cpu") && s.name.contains("Package")
            });
        }
        if sources.cpu_temp {
            snapshot.cpu_sensors.temperature_c = get("Temperature", &|s| s.parent.contains("cpu"));
        }
        if sources.fan {
            snapshot.fan_rpm = get("Fan", &|_| true);
        }
        if let Some(vendor) = gpu {
            let matches = |s: &Sensor| gpu::matches_vendor(vendor, &s.parent);
            if let Ok(rows) = &sensors {
                let mut parents = rows.iter().filter(|s| matches(s)).map(|s| &s.parent);
                if let Some(first) = parents.next()
                    && parents.any(|parent| parent != first)
                {
                    return;
                }
            }
            let core = |s: &Sensor| matches(s) && matches!(s.name.as_str(), "GPU Core" | "GPU");
            if sources.gpu_freq {
                snapshot.gpu_sensors.frequency_mhz = get("Clock", &core);
            }
            if sources.gpu_temp {
                snapshot.gpu_sensors.temperature_c = get("Temperature", &core);
            }
            if sources.gpu_power {
                snapshot.gpu_sensors.power_w = get("Power", &|s| {
                    matches(s)
                        && matches!(
                            s.name.as_str(),
                            "GPU Total" | "GPU Package" | "GPU Board" | "GPU Power" | "GPU Core"
                        )
                });
            }
        }
    }
}

impl Hardware {
    fn sensors(&mut self, kinds: &[&str]) -> Measurement<Vec<Sensor>> {
        self.monitor.read(connect_monitor, |monitor| {
            let query = format!(
                "SELECT Parent, SensorType, Name, Value FROM Sensor WHERE {}",
                kinds.join(" OR ")
            );
            monitor.raw_query::<Sensor>(&query).map_err(wmi_error)
        })
    }
}

fn connect_monitor() -> Measurement<wmi::WMIConnection> {
    let mut failure = Unavailable::Unsupported;
    for namespace in [r"ROOT\LibreHardwareMonitor", r"ROOT\OpenHardwareMonitor"] {
        match wmi::WMIConnection::with_namespace_path(namespace) {
            Ok(monitor) => return Ok(monitor),
            Err(error) if failure != Unavailable::PermissionDenied => failure = wmi_error(error),
            Err(_) => {}
        }
    }
    Err(failure)
}
