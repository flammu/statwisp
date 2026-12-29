mod gpu;

use std::{
    fs, io,
    path::{Path, PathBuf},
    str::FromStr,
    time::{Duration, Instant},
};

use crate::{Baseline, DiskId, Snapshot, Sources};
pub(super) use gpu::GpuAdapter;
use statwisp_core::{Counters, Measurement, Unavailable};

const REDISCOVER: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Hardware {
    scanned: Option<Instant>,
    disk_scan: Option<Instant>,
    drives: Vec<(DiskId, PathBuf)>,
    power: Option<PathBuf>,
    energy: Option<PathBuf>,
    temperatures: Vec<PathBuf>,
    fans: Vec<PathBuf>,
}

fn reason(error: io::Error) -> Unavailable {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Unavailable::PermissionDenied,
        io::ErrorKind::NotFound => Unavailable::Unsupported,
        _ => Unavailable::TemporarilyUnavailable,
    }
}

fn read<T: FromStr>(path: &Path) -> Measurement<T> {
    fs::read_to_string(path)
        .map_err(reason)?
        .trim()
        .parse()
        .map_err(|_| Unavailable::TemporarilyUnavailable)
}

fn entries(dir: impl AsRef<Path>) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

fn power_input(dir: &Path) -> Option<PathBuf> {
    ["power1_average", "power1_input"]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

fn highest(paths: &[PathBuf], range: std::ops::RangeInclusive<i64>) -> Measurement<i64> {
    let mut failure = Unavailable::Unsupported;
    paths
        .iter()
        .filter_map(|path| match read::<i64>(path) {
            Ok(n) if range.contains(&n) => Some(n),
            Err(reason) => {
                if failure != Unavailable::PermissionDenied {
                    failure = reason;
                }
                None
            }
            _ => {
                failure = Unavailable::TemporarilyUnavailable;
                None
            }
        })
        .max()
        .ok_or(failure)
}

fn channel(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .and_then(|suffix| suffix.strip_suffix("_input"))
        .is_some_and(|n| n.parse::<u32>().is_ok())
}

fn disk_stat(stats: &str) -> Option<(Counters, Duration)> {
    let mut fields = stats.split_ascii_whitespace();
    // Block statistics count sectors in 512-byte units regardless of physical sector size.
    let input = fields.nth(2)?.parse::<u64>().ok()?.checked_mul(512)?;
    let output = fields.nth(3)?.parse::<u64>().ok()?.checked_mul(512)?;
    let busy = fields.nth(2)?.parse().ok()?;
    Some((Counters { input, output }, Duration::from_millis(busy)))
}

impl Hardware {
    fn scan_disks(&mut self, root: &Path) {
        self.drives = entries(root)
            .filter(|disk| {
                disk.join("device").exists()
                    && !disk.join("partition").exists()
                    && entries(disk.join("slaves")).next().is_none()
            })
            .filter_map(|disk| {
                let sequence = read(&disk.join("diskseq")).ok();
                let id = DiskId::Physical(disk.file_name()?.to_owned(), sequence);
                Some((id, disk.canonicalize().ok()?.join("stat")))
            })
            .collect();
        self.disk_scan = Some(Instant::now());
    }

    pub fn disks(&mut self, sources: Sources, baseline: &mut Baseline) {
        if self
            .disk_scan
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(10))
        {
            self.scan_disks(Path::new("/sys/block"));
        }
        for (id, path) in &self.drives {
            let stats = match fs::read_to_string(path) {
                Ok(stats) => stats,
                Err(error) => {
                    if error.kind() == io::ErrorKind::NotFound {
                        self.disk_scan = None;
                    }
                    continue;
                }
            };
            let Some((counters, busy)) = disk_stat(&stats) else {
                continue;
            };
            if sources.activity {
                baseline.disk_times.insert(id.clone(), busy);
            }
            if sources.disk {
                baseline.disk.insert(id.clone(), counters);
            }
        }
    }

    fn scan(&mut self, hwmon: &Path) {
        self.power = None;
        self.temperatures.clear();
        self.fans.clear();
        self.energy = entries("/sys/class/powercap")
            .find(|p| fs::read_to_string(p.join("name")).is_ok_and(|s| s.trim() == "package-0"))
            .map(|p| p.join("energy_uj"));
        for dir in entries(hwmon).filter_map(|dir| dir.canonicalize().ok()) {
            let is_cpu = fs::read_to_string(dir.join("name")).is_ok_and(|name| {
                matches!(
                    name.trim(),
                    "coretemp"
                        | "k10temp"
                        | "zenpower"
                        | "cpu_thermal"
                        | "x86_pkg_temp"
                        | "amdgpu_cpu"
                        | "k8temp"
                )
            });
            if is_cpu && self.power.is_none() {
                self.power = power_input(&dir);
            }
            for path in entries(dir) {
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if is_cpu && channel(name, "temp") {
                    self.temperatures.push(path);
                } else if channel(name, "fan") {
                    self.fans.push(path);
                }
            }
        }
        self.scanned = Some(Instant::now());
    }
}

impl crate::HardwareSensors for Hardware {
    fn collect(&mut self, sources: Sources, baseline: &mut Baseline, snapshot: &mut Snapshot) {
        if !(sources.cpu_power || sources.cpu_temp || sources.fan) {
            return;
        }
        if self.scanned.is_none_or(|at| at.elapsed() >= REDISCOVER) {
            self.scan(Path::new("/sys/class/hwmon"));
        }
        if sources.cpu_temp {
            snapshot.cpu_sensors.temperature_c =
                highest(&self.temperatures, -100_000..=150_000).map(|n| n as f32 / 1000.);
        }
        if sources.fan {
            snapshot.fan_rpm = highest(&self.fans, 0..=100_000).map(|n| n as f32);
        }
        if sources.cpu_power {
            let energy = self
                .energy
                .as_deref()
                .ok_or(Unavailable::Unsupported)
                .and_then(read::<u64>);
            match energy {
                Ok(uj) => baseline.package_joules = Some(uj as f64 / 1e6),
                Err(failure) => {
                    snapshot.cpu_sensors.power_w = self
                        .power
                        .as_deref()
                        .ok_or(failure)
                        .and_then(read::<u64>)
                        .map(|n| n as f32 / 1e6);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HardwareSensors, Metric};

    #[test]
    fn whole_drive_counters_exclude_virtual_layers_and_track_provider_changes() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        for (name, extra) in [
            ("sda", "device"),
            ("sda1", "partition"),
            ("loop0", "loop"),
            ("md0", "slaves/sda"),
            ("dm-0", "slaves/md0"),
        ] {
            let disk = fixture.path().join(name);
            fs::create_dir_all(disk.join(extra))?;
            if name != "loop0" {
                fs::create_dir_all(disk.join("device"))?;
            }
            fs::write(disk.join("stat"), "101 2 3 4 5 6 7 8 9 10 11")?;
        }
        let mut hardware = Hardware::default();
        hardware.scan_disks(fixture.path());
        let mut baseline = Baseline::default();
        hardware.disks(
            Sources::for_metrics(&[Metric::Read, Metric::DiskActivity], false),
            &mut baseline,
        );
        assert_eq!(baseline.disk.len(), 1);
        let (id, counters) = baseline.disk.iter().next().expect("one whole drive");
        assert_eq!((counters.input, counters.output), (1536, 3584));
        assert_eq!(baseline.disk_times[id], Duration::from_millis(10));
        let mut fallback = Baseline::default();
        fallback.disk.insert(
            DiskId::Source("sda".into()),
            Counters {
                input: 0,
                output: 0,
            },
        );
        assert!(
            statwisp_core::rates(&fallback.disk, &baseline.disk, Duration::from_secs(1)).is_none()
        );
        Ok(())
    }

    #[test]
    fn optional_sensors_report_valid_peaks_and_distinguish_idle_from_absence() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        for (sensor, value) in [
            ("cpu/name", "coretemp"),
            ("cpu/temp1_input", "43250"),
            ("cpu/temp2_input", "47000"),
            ("cpu/temp3_input", "malformed"),
            ("board/name", "board"),
            ("board/temp1_input", "81000"),
            ("board/fan1_input", "0"),
        ] {
            let file = fixture.path().join(sensor);
            fs::create_dir_all(file.parent().expect("fixture directory"))?;
            fs::write(file, value)?;
        }
        let mut hardware = Hardware::default();
        hardware.scan(fixture.path());
        let mut sample = |metrics: &[Metric]| {
            let sources = Sources::for_metrics(metrics, false);
            let mut snapshot = sources.snapshot(Instant::now());
            hardware.collect(sources, &mut Baseline::default(), &mut snapshot);
            snapshot
        };
        let data = sample(&[Metric::CpuTemp, Metric::Fan]);
        assert_eq!(data.cpu_sensors.temperature_c, Ok(47.));
        assert_eq!(data.fan_rpm, Ok(0.));
        assert_eq!(
            sample(&[Metric::CpuTemp]).fan_rpm,
            Err(Unavailable::Disabled)
        );
        fs::remove_file(fixture.path().join("board/fan1_input"))?;
        assert_eq!(
            sample(&[Metric::Fan]).fan_rpm,
            Err(Unavailable::Unsupported)
        );
        Ok(())
    }
}
