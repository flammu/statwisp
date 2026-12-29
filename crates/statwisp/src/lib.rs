use std::time::{Duration, Instant};

use statwisp_core::{DeviceCounters, Measurement, Sensors, Snapshot, Unavailable, rates};
#[cfg(not(target_os = "macos"))]
use sysinfo::{DiskRefreshKind, Disks};
use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, MemoryRefreshKind, System};

#[cfg(any(
    target_os = "windows",
    target_os = "linux",
    all(target_os = "macos", target_arch = "aarch64")
))]
mod connection;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod gpu;
pub mod i18n;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;
#[cfg(target_os = "macos")]
mod macos;
mod network;
pub mod runtime;
pub mod settings;
pub mod view;
#[cfg(target_os = "windows")]
mod windows;
use settings::{Metric, Settings};

#[cfg(target_os = "linux")]
#[derive(Clone, Eq, Hash, PartialEq)]
enum DiskId {
    Physical(std::ffi::OsString, Option<u64>),
    Device(u64),
    Source(std::ffi::OsString),
}

#[cfg(target_os = "macos")]
type DiskId = u64;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
type DiskId = std::ffi::OsString;

#[derive(Clone, Copy)]
struct Sources {
    cpu: bool,
    memory: bool,
    network: bool,
    disk: bool,
    gpu: bool,
    vram: bool,
    activity: bool,
    cpu_freq: bool,
    cpu_power: bool,
    cpu_temp: bool,
    gpu_freq: bool,
    gpu_power: bool,
    gpu_temp: bool,
    fan: bool,
}

impl Sources {
    fn gpu_sensors(self) -> bool {
        self.gpu_freq || self.gpu_power || self.gpu_temp
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    fn graphics(self) -> bool {
        self.gpu || self.vram || self.gpu_sensors()
    }

    fn snapshot(self, at: Instant) -> Snapshot {
        self.project(at, None)
    }

    fn selected(self, sample: &Snapshot) -> Snapshot {
        self.project(sample.at, Some(sample))
    }

    fn project(self, at: Instant, sample: Option<&Snapshot>) -> Snapshot {
        fn field<T>(requested: bool, reading: Option<Measurement<T>>) -> Measurement<T> {
            match (requested, reading) {
                (false, _) => Err(Unavailable::Disabled),
                (true, None) => Err(Unavailable::Unsupported),
                (true, Some(Err(Unavailable::Disabled))) => Err(Unavailable::Initializing),
                (true, Some(value)) => value,
            }
        }

        Snapshot {
            at,
            cpu_percent: field(self.cpu, sample.map(|s| s.cpu_percent)),
            memory_percent: field(self.memory, sample.map(|s| s.memory_percent)),
            network: field(self.network, sample.map(|s| s.network)),
            disk: field(self.disk, sample.map(|s| s.disk)),
            disk_activity: field(self.activity, sample.map(|s| s.disk_activity)),
            cpu_sensors: Sensors {
                frequency_mhz: field(self.cpu_freq, sample.map(|s| s.cpu_sensors.frequency_mhz)),
                power_w: field(self.cpu_power, sample.map(|s| s.cpu_sensors.power_w)),
                temperature_c: field(self.cpu_temp, sample.map(|s| s.cpu_sensors.temperature_c)),
            },
            gpu_sensors: Sensors {
                frequency_mhz: field(self.gpu_freq, sample.map(|s| s.gpu_sensors.frequency_mhz)),
                power_w: field(self.gpu_power, sample.map(|s| s.gpu_sensors.power_w)),
                temperature_c: field(self.gpu_temp, sample.map(|s| s.gpu_sensors.temperature_c)),
            },
            gpu_percent: field(self.gpu, sample.map(|s| s.gpu_percent)),
            vram: field(self.vram, sample.map(|s| s.vram)),
            fan_rpm: field(self.fan, sample.map(|s| s.fan_rpm)),
        }
    }

    fn for_metrics(metrics: &[Metric], tray: bool) -> Self {
        Self {
            cpu: tray || metrics.contains(&Metric::Cpu),
            memory: tray || metrics.contains(&Metric::Ram),
            network: tray || metrics.iter().any(|m| m.is_network()),
            disk: tray || metrics.contains(&Metric::Read) || metrics.contains(&Metric::Write),
            activity: tray || metrics.contains(&Metric::DiskActivity),
            cpu_freq: metrics.contains(&Metric::CpuFreq),
            cpu_power: metrics.contains(&Metric::CpuPower),
            cpu_temp: metrics.contains(&Metric::CpuTemp),
            gpu_freq: metrics.contains(&Metric::GpuFreq),
            gpu_power: metrics.contains(&Metric::GpuPower),
            gpu_temp: metrics.contains(&Metric::GpuTemp),
            fan: metrics.contains(&Metric::Fan),
            gpu: tray || metrics.contains(&Metric::Gpu),
            vram: tray || metrics.contains(&Metric::Vram),
        }
    }
}

#[derive(Default)]
struct Baseline {
    at: Option<Instant>,
    cpu: bool,
    activity: bool,
    network: DeviceCounters,
    disk: DeviceCounters<DiskId>,
    #[cfg(not(target_os = "windows"))]
    disk_times: std::collections::HashMap<DiskId, Duration>,
    #[cfg(target_os = "windows")]
    disk_total: Option<windows::DiskTotal>,
    #[cfg(not(target_os = "macos"))]
    energy_clock: Option<Duration>,
    #[cfg(not(target_os = "macos"))]
    package_joules: Option<f64>,
}

#[cfg(not(target_os = "macos"))]
fn counter_interval(
    now: Option<Duration>,
    previous: Option<Duration>,
    elapsed: Duration,
) -> Option<Duration> {
    match (now, previous) {
        (Some(now), Some(previous)) => now.checked_sub(previous).filter(|dt| !dt.is_zero()),
        (None, None) => Some(elapsed),
        _ => None,
    }
}

impl Baseline {
    #[cfg(target_os = "windows")]
    fn activity(&self, before: &Self, _elapsed: Duration) -> Option<f32> {
        self.disk_total
            .as_ref()?
            .activity(before.disk_total.as_ref()?)
    }

    #[cfg(not(target_os = "windows"))]
    fn activity(&self, before: &Self, dt: Duration) -> Option<f32> {
        let busy = self
            .disk_times
            .iter()
            .filter_map(|(disk, now)| now.checked_sub(*before.disk_times.get(disk)?))
            .max()?;
        Some((100. * busy.as_secs_f32() / dt.as_secs_f32()).min(100.))
    }
}

trait HardwareSensors {
    fn collect(&mut self, sources: Sources, baseline: &mut Baseline, snapshot: &mut Snapshot);
}

pub struct Sampler {
    system: Option<System>,
    networks: Option<network::Networks>,
    #[cfg(target_os = "macos")]
    disks: macos::Disks,
    #[cfg(not(target_os = "macos"))]
    disks: Option<Disks>,
    #[cfg(target_os = "windows")]
    volumes: windows::VolumeList,
    #[cfg(target_os = "windows")]
    cpu_times: Option<windows::CpuTimes>,
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    gpu: gpu::Collector,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    gpu: macos::AppleGpu,
    hardware: platform::Hardware,
    previous: Baseline,
    current: Baseline,
}

impl Sampler {
    pub fn new() -> Result<Self, String> {
        let system = System::new();
        let networks = network::Networks::new();
        match (system, networks) {
            (Err(cpu), Err(net)) => Err(format!("System source: {cpu}. Network source: {net}")),
            (system, networks) => Ok(Self {
                system: system.ok(),
                networks: networks.ok(),
                #[cfg(target_os = "macos")]
                disks: macos::Disks::default(),
                #[cfg(not(target_os = "macos"))]
                disks: Disks::new().ok(),
                #[cfg(target_os = "windows")]
                volumes: windows::VolumeList::default(),
                #[cfg(target_os = "windows")]
                cpu_times: windows::CpuTimes::new(),
                #[cfg(any(target_os = "windows", target_os = "linux"))]
                gpu: gpu::Collector::default(),
                #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
                gpu: macos::AppleGpu::default(),
                hardware: platform::Hardware::default(),
                previous: Baseline::default(),
                current: Baseline::default(),
            }),
        }
    }

    pub fn sample(&mut self, settings: &Settings) -> Snapshot {
        self.sample_for(settings, Sources::for_metrics(&Metric::ALL, false))
    }

    fn cpu_usage(&mut self) -> Option<f32> {
        #[cfg(target_os = "windows")]
        if let Some(times) = &mut self.cpu_times {
            return times.sample();
        }
        let system = self.system.as_mut()?;
        system.refresh_cpu_usage();
        let cpu = system.global_cpu_usage();
        (!system.cpus().is_empty() && cpu.is_finite()).then(|| cpu.clamp(0.0, 100.0))
    }

    fn sample_for(&mut self, settings: &Settings, sources: Sources) -> Snapshot {
        let cpu = if sources.cpu { self.cpu_usage() } else { None };
        if let Some(system) = &mut self.system
            && (sources.memory || (cfg!(target_os = "macos") && sources.vram))
        {
            system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        }
        self.current.cpu = sources.cpu;
        self.current.network.clear();
        if sources.network {
            network::collect(
                self.networks.as_mut(),
                settings.interfaces(),
                &mut self.current.network,
            );
        }

        self.current.disk.clear();
        #[cfg(not(target_os = "windows"))]
        self.current.disk_times.clear();
        #[cfg(target_os = "windows")]
        {
            self.current.disk_total = None;
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.current.package_joules = None;
            self.current.energy_clock = None;
        }
        #[cfg(target_os = "linux")]
        if sources.disk || sources.activity {
            self.hardware.disks(sources, &mut self.current);
        }
        if (sources.disk && self.current.disk.is_empty())
            || (cfg!(target_os = "macos") && sources.activity)
        {
            self.disk_counters();
        }
        #[cfg(target_os = "macos")]
        if !sources.disk {
            self.current.disk.clear();
        }
        let at = Instant::now();
        let mut snapshot = sources.snapshot(at);
        let interval = self.previous.at.map(|before| at.duration_since(before));
        let expired = interval.is_some_and(|dt| dt > settings.interval() * 3);
        let elapsed = interval.filter(|dt| *dt >= MINIMUM_CPU_UPDATE_INTERVAL && !expired);
        if let Some(system) = &self.system {
            let total = system.total_memory();
            if sources.memory && total > 0 {
                snapshot.memory_percent = Ok(100.0 * system.used_memory() as f32 / total as f32);
            }
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        self.gpu.sample(
            sources,
            &settings.draft().sampling,
            &mut self.hardware,
            &mut snapshot,
        );
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if sources.gpu || sources.vram {
            self.gpu.sample(
                sources,
                &mut snapshot,
                self.system.as_ref().map_or(0, System::total_memory),
            );
        }
        self.hardware
            .collect(sources, &mut self.current, &mut snapshot);
        if sources.cpu_freq
            && snapshot.cpu_sensors.frequency_mhz.is_err()
            && let Some(system) = &mut self.system
        {
            system.refresh_cpu_frequency();
            let clocks = system
                .cpus()
                .iter()
                .map(|cpu| cpu.frequency())
                .filter(|&mhz| mhz > 0);
            let count = clocks.clone().count();
            if count > 0 {
                snapshot.cpu_sensors.frequency_mhz = Ok(clocks.sum::<u64>() as f32 / count as f32);
            }
        }
        let missing = |first| {
            if first {
                Unavailable::Initializing
            } else if expired {
                Unavailable::BaselineExpired
            } else {
                Unavailable::TemporarilyUnavailable
            }
        };
        if sources.cpu {
            snapshot.cpu_percent = elapsed
                .filter(|_| self.previous.cpu)
                .and(cpu)
                .ok_or_else(|| missing(!self.previous.cpu));
        }
        if sources.activity {
            snapshot.disk_activity = elapsed
                .filter(|_| self.previous.activity)
                .and_then(|dt| self.current.activity(&self.previous, dt))
                .ok_or_else(|| missing(!self.previous.activity));
        }
        if sources.network {
            snapshot.network = elapsed
                .and_then(|dt| rates(&self.previous.network, &self.current.network, dt))
                .ok_or_else(|| {
                    missing(self.previous.network.is_empty() && !self.current.network.is_empty())
                });
        }
        if sources.disk {
            snapshot.disk = elapsed
                .and_then(|dt| rates(&self.previous.disk, &self.current.disk, dt))
                .ok_or_else(|| {
                    missing(self.previous.disk.is_empty() && !self.current.disk.is_empty())
                });
        }
        #[cfg(not(target_os = "macos"))]
        if sources.cpu_power
            && snapshot.cpu_sensors.power_w.is_err()
            && let Some(now) = self.current.package_joules
        {
            snapshot.cpu_sensors.power_w = self
                .previous
                .package_joules
                .filter(|&before| now >= before)
                .zip(elapsed)
                .and_then(|(before, dt)| {
                    let dt = counter_interval(
                        self.current.energy_clock,
                        self.previous.energy_clock,
                        dt,
                    )?;
                    Some(((now - before) / dt.as_secs_f64()) as f32)
                })
                .ok_or_else(|| missing(self.previous.package_joules.is_none()));
        }
        self.current.activity = sources.activity;
        self.current.at = Some(at);
        std::mem::swap(&mut self.previous, &mut self.current);
        snapshot.at = Instant::now();
        snapshot
    }

    #[cfg(target_os = "macos")]
    fn disk_counters(&mut self) {
        self.disks.collect(&mut self.current);
    }

    #[cfg(not(target_os = "macos"))]
    fn disk_counters(&mut self) {
        if let Some(disks) = &mut self.disks {
            let refresh = DiskRefreshKind::nothing().with_io_usage();
            #[cfg(target_os = "windows")]
            self.volumes.refresh(disks, refresh);
            #[cfg(not(target_os = "windows"))]
            disks.refresh_specifics(true, refresh);
            for volume in disks.iter() {
                let usage = volume.usage();
                if usage.total_read_bytes != 0 || usage.total_written_bytes != 0 {
                    #[cfg(target_os = "linux")]
                    let id = volume
                        .id()
                        .map_or_else(|| DiskId::Source(volume.name().to_owned()), DiskId::Device);
                    #[cfg(not(target_os = "linux"))]
                    let id = volume.mount_point().as_os_str().to_owned();
                    self.current.disk.insert(
                        id,
                        statwisp_core::Counters {
                            input: usage.total_read_bytes,
                            output: usage.total_written_bytes,
                        },
                    );
                }
            }
        }
    }
}
