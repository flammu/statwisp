use super::{Hardware, REDISCOVER, entries, power_input, read, reason};
use crate::{Sources, settings::Sampling};
use statwisp_core::{Measurement, Snapshot, Unavailable, VideoMemory};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const AMD: u16 = 0x1002;
const INTEL: u16 = 0x8086;
const NVIDIA: u16 = 0x10de;

pub(crate) struct GpuAdapter {
    card: PathBuf,
    device: PathBuf,
    intel: bool,
    hwmon: Option<PathBuf>,
    scanned: Option<Instant>,
    energy: Option<(Instant, u64)>,
}

impl GpuAdapter {
    pub fn discover(index: Option<u32>, include_nvidia: bool) -> Measurement<Self> {
        Self::in_dir(Path::new("/sys/class/drm"), index, include_nvidia)
    }

    fn in_dir(root: &Path, index: Option<u32>, include_nvidia: bool) -> Measurement<Self> {
        let mut cards = Vec::new();
        for entry in fs::read_dir(root).map_err(reason)? {
            let entry = entry.map_err(reason)?;
            let Some(number) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix("card"))
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            let card = entry.path().canonicalize().map_err(reason)?;
            let device = match card.join("device").canonicalize().map_err(reason) {
                Ok(path) => path,
                Err(Unavailable::Unsupported) => continue,
                Err(error) => return Err(error),
            };
            let value = match fs::read_to_string(device.join("vendor")).map_err(reason) {
                Ok(value) => value,
                Err(Unavailable::Unsupported) => continue,
                Err(error) => return Err(error),
            };
            let Ok(vendor) = u16::from_str_radix(value.trim().trim_start_matches("0x"), 16) else {
                continue;
            };
            if matches!(vendor, AMD | INTEL) || (include_nvidia && vendor == NVIDIA) {
                cards.push((number, card, device, vendor));
            }
        }
        cards.sort_by_key(|c| (c.3 != NVIDIA, c.0));
        let selected = match index {
            Some(i) => cards.into_iter().nth(i as usize),
            None => cards.into_iter().min_by_key(|(_, _, device, vendor)| {
                (*vendor == NVIDIA, !device.join("gpu_busy_percent").exists())
            }),
        };
        let (_, card, device, vendor) = selected.ok_or(Unavailable::Unsupported)?;
        if vendor == NVIDIA {
            return Err(Unavailable::DriverUnavailable);
        }
        Ok(Self {
            card,
            device,
            intel: vendor == INTEL,
            hwmon: None,
            scanned: None,
            energy: None,
        })
    }

    fn frequency(&self) -> Measurement<f32> {
        if self.intel {
            for path in [
                self.device.join("tile0/gt0/freq0/act_freq"),
                self.card.join("gt/gt0/rps_act_freq_mhz"),
                self.card.join("gt_act_freq_mhz"),
            ] {
                match read::<u64>(&path) {
                    Err(Unavailable::Unsupported) => continue,
                    other => return other.map(|mhz| mhz as f32),
                }
            }
        }
        let dir = self.hwmon.as_ref().ok_or(Unavailable::Unsupported)?;
        read::<u64>(&dir.join("freq1_input")).map(|hz| hz as f32 / 1e6)
    }

    fn power(&mut self, sampling: &Sampling) -> Measurement<f32> {
        let before = self.energy.take();
        let dir = self.hwmon.as_ref().ok_or(Unavailable::Unsupported)?;
        if let Some(file) = power_input(dir) {
            return read::<u64>(&file).map(|uw| uw as f32 / 1e6);
        }
        let uj = read::<u64>(&dir.join("energy1_input"))?;
        let now = Instant::now();
        self.energy = Some((now, uj));
        let (at, previous) = before.ok_or(Unavailable::Initializing)?;
        let elapsed = now.duration_since(at);
        if elapsed > Duration::from_millis(sampling.interval_ms * 3) {
            return Err(Unavailable::BaselineExpired);
        }
        if elapsed.is_zero() {
            return Err(Unavailable::TemporarilyUnavailable);
        }
        let delta = uj
            .checked_sub(previous)
            .ok_or(Unavailable::TemporarilyUnavailable)?;
        Ok((delta as f64 / 1e6 / elapsed.as_secs_f64()) as f32)
    }

    pub fn sample(
        &mut self,
        sources: Sources,
        sampling: &Sampling,
        _: &mut Hardware,
        snapshot: &mut Snapshot,
    ) -> Measurement<()> {
        if !self.card.is_dir() || !self.device.is_dir() {
            return Err(Unavailable::TemporarilyUnavailable);
        }
        if sources.gpu {
            snapshot.gpu_percent =
                read::<u32>(&self.device.join("gpu_busy_percent")).and_then(|n| {
                    (n <= 100)
                        .then_some(n as f32)
                        .ok_or(Unavailable::TemporarilyUnavailable)
                });
        }
        if sources.vram {
            snapshot.vram =
                read::<u64>(&self.device.join("mem_info_vram_total")).and_then(|total| {
                    VideoMemory::from_bytes(read(&self.device.join("mem_info_vram_used"))?, total)
                });
        }
        if sources.gpu_sensors() && self.scanned.is_none_or(|t| t.elapsed() >= REDISCOVER) {
            let hwmon = entries(self.device.join("hwmon")).find(|entry| {
                fs::read_to_string(entry.join("name"))
                    .is_ok_and(|name| matches!(name.trim(), "amdgpu" | "radeon" | "i915" | "xe"))
            });
            if self.hwmon != hwmon {
                self.hwmon = hwmon;
                self.energy = None;
            }
            self.scanned = Some(Instant::now());
        }
        if sources.gpu_freq {
            snapshot.gpu_sensors.frequency_mhz = self.frequency();
        }
        if sources.gpu_power {
            snapshot.gpu_sensors.power_w = self.power(sampling);
        } else {
            self.energy = None;
        }
        if sources.gpu_temp
            && let Some(dir) = &self.hwmon
        {
            snapshot.gpu_sensors.temperature_c =
                read::<i64>(&dir.join("temp1_input")).and_then(|n| {
                    (-100_000..=150_000)
                        .contains(&n)
                        .then_some(n as f32 / 1000.)
                        .ok_or(Unavailable::TemporarilyUnavailable)
                });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metric, Settings};

    #[test]
    fn card_selection_and_units_stay_independent_of_missing_sensors()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = tempfile::tempdir()?;
        let drm = fixture.path();
        let amd = drm.join("card11/device");
        let intel = drm.join("card2/device");
        fs::create_dir_all(amd.join("hwmon/hwmon0"))?;
        fs::create_dir_all(intel.join("tile0/gt0/freq0"))?;
        fs::write(intel.join("vendor"), "0x8086\n")?;
        fs::write(intel.join("tile0/gt0/freq0/act_freq"), "1300\n")?;
        for (name, value) in [
            ("vendor", "0x1002"),
            ("gpu_busy_percent", "37"),
            ("mem_info_vram_total", "8192"),
            ("mem_info_vram_used", "3072"),
            ("hwmon/hwmon0/name", "amdgpu"),
            ("hwmon/hwmon0/temp1_input", "48000"),
            ("hwmon/hwmon0/freq1_input", "1500000000"),
            ("hwmon/hwmon0/power1_average", "41250000"),
        ] {
            fs::write(amd.join(name), value)?;
        }
        let sources = Sources::for_metrics(&Metric::ALL, false);
        let settings = Settings::defaults()?;
        let sample = |index| {
            let mut snapshot = sources.snapshot(Instant::now());
            let mut adapter = GpuAdapter::in_dir(drm, index, true).expect("valid selection");
            adapter
                .sample(
                    sources,
                    &settings.draft().sampling,
                    &mut Hardware::default(),
                    &mut snapshot,
                )
                .expect("valid device");
            snapshot
        };
        let device = sample(None);
        assert_eq!(device.gpu_percent, Ok(37.));
        assert_eq!(device.vram.expect("dedicated memory").percent(), 37.5);
        assert_eq!(device.gpu_sensors.frequency_mhz, Ok(1500.));
        assert_eq!(device.gpu_sensors.temperature_c, Ok(48.));
        assert_eq!(device.gpu_sensors.power_w, Ok(41.25));
        let device = sample(Some(0));
        assert_eq!(device.gpu_sensors.frequency_mhz, Ok(1300.));
        assert_eq!(device.gpu_percent, Err(Unavailable::Unsupported));
        assert_eq!(
            device.gpu_sensors.temperature_c,
            Err(Unavailable::Unsupported)
        );
        fs::write(amd.join("mem_info_vram_used"), "8193")?;
        assert!(sample(Some(1)).vram.is_err());
        assert!(GpuAdapter::in_dir(drm, Some(2), true).is_err());
        fs::create_dir_all(drm.join("card12/device"))?;
        fs::write(drm.join("card12/device/vendor"), "0x10de")?;
        assert!(matches!(
            GpuAdapter::in_dir(drm, Some(0), true),
            Err(Unavailable::DriverUnavailable)
        ));
        assert_eq!(sample(Some(1)).gpu_sensors.frequency_mhz, Ok(1300.));
        Ok(())
    }
}
