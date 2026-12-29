use crate::{runtime::Reading, settings::Metric};
use smol_str::{SmolStr, format_smolstr};
use statwisp_core::{Measurement, Unavailable, VideoMemory};

pub const SEGMENTS: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    Disabled,
    Initializing,
    Unsupported,
    PermissionDenied,
    DriverUnavailable,
    TemporarilyUnavailable,
    Paused,
}

impl From<Unavailable> for Availability {
    fn from(reason: Unavailable) -> Self {
        match reason {
            Unavailable::Disabled => Self::Disabled,
            Unavailable::Initializing => Self::Initializing,
            Unavailable::Unsupported => Self::Unsupported,
            Unavailable::PermissionDenied => Self::PermissionDenied,
            Unavailable::DriverUnavailable => Self::DriverUnavailable,
            Unavailable::BaselineExpired | Unavailable::TemporarilyUnavailable => {
                Self::TemporarilyUnavailable
            }
            Unavailable::Paused => Self::Paused,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meter {
    pub value: SmolStr,
    pub unit: SmolStr,
    pub lit: u8,
    availability: Availability,
}

impl Meter {
    fn missing(reason: Unavailable) -> Self {
        Self {
            value: "--".into(),
            unit: SmolStr::default(),
            lit: 0,
            availability: reason.into(),
        }
    }
}

impl std::fmt::Display for Meter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let separator = if self.unit.is_empty() || self.unit == "%" {
            ""
        } else {
            " "
        };
        write!(f, "{}{separator}{}", self.value, self.unit)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub cpu: Meter,
    pub memory: Meter,
    pub gpu: Meter,
    pub vram: Meter,
    pub disk_activity: Meter,
    pub cpu_freq: Meter,
    pub cpu_power: Meter,
    pub cpu_temp: Meter,
    pub gpu_freq: Meter,
    pub gpu_power: Meter,
    pub gpu_temp: Meter,
    pub fan: Meter,
    pub read: Meter,
    pub write: Meter,
    pub down: Meter,
    pub up: Meter,
    pub level: Option<u8>,
    pub status: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Full,
    Compact,
}

impl View {
    pub fn from_reading(reading: &Reading) -> Self {
        Self::formatted(reading, Format::Full)
    }

    pub fn for_taskbar(reading: &Reading) -> Self {
        Self::formatted(reading, Format::Compact)
    }

    fn formatted(reading: &Reading, format: Format) -> Self {
        let (status, sample) = match reading {
            Reading::Waiting => (Some("Starting"), Err(Unavailable::Initializing)),
            Reading::Live(snapshot) => (None, Ok(snapshot)),
            Reading::Stale => (Some("Stale"), Err(Unavailable::TemporarilyUnavailable)),
            Reading::Paused => (Some("Paused"), Err(Unavailable::Paused)),
            Reading::Unavailable(_) => (
                Some("Unavailable"),
                Err(Unavailable::TemporarilyUnavailable),
            ),
        };
        let cpu = sample.and_then(|s| s.cpu_percent);
        let disk = sample.and_then(|s| s.disk);
        let network = sample.and_then(|s| s.network);
        Self {
            cpu: percent(cpu),
            memory: percent(sample.and_then(|s| s.memory_percent)),
            gpu: percent(sample.and_then(|s| s.gpu_percent)),
            vram: video_memory(sample.and_then(|s| s.vram), format),
            disk_activity: percent(sample.and_then(|s| s.disk_activity)),
            cpu_freq: sensor(
                sample.and_then(|s| s.cpu_sensors.frequency_mhz),
                "GHz",
                6000.,
                format,
            ),
            cpu_temp: sensor(
                sample.and_then(|s| s.cpu_sensors.temperature_c),
                "°C",
                100.,
                format,
            ),
            cpu_power: sensor(
                sample.and_then(|s| s.cpu_sensors.power_w),
                "W",
                250.,
                format,
            ),
            gpu_freq: sensor(
                sample.and_then(|s| s.gpu_sensors.frequency_mhz),
                "GHz",
                3000.,
                format,
            ),
            gpu_temp: sensor(
                sample.and_then(|s| s.gpu_sensors.temperature_c),
                "°C",
                100.,
                format,
            ),
            gpu_power: sensor(
                sample.and_then(|s| s.gpu_sensors.power_w),
                "W",
                500.,
                format,
            ),
            fan: sensor(sample.and_then(|s| s.fan_rpm), "RPM", 6000., format),
            read: rate(disk.map(|d| d.input_bytes_per_sec), format),
            write: rate(disk.map(|d| d.output_bytes_per_sec), format),
            down: rate(network.map(|n| n.input_bytes_per_sec), format),
            up: rate(network.map(|n| n.output_bytes_per_sec), format),
            level: cpu.ok().map(|n| (n / 20.0).ceil() as u8),
            status,
        }
    }

    pub fn taskbar_status(&self, width: f32) -> Option<String> {
        let status = self.status?;
        Some(if width >= 120. {
            format!("StatWisp · {status}")
        } else if width >= 65. {
            status.into()
        } else {
            match status {
                "Paused" => "Ⅱ",
                "Starting" => "…",
                _ => "--",
            }
            .into()
        })
    }

    pub fn state(&self) -> &'static str {
        self.status.unwrap_or("Live")
    }

    pub fn matches_metrics(&self, next: &Self, metrics: &[Metric]) -> bool {
        self.status == next.status
            && metrics
                .iter()
                .all(|&metric| self.meter(metric) == next.meter(metric))
    }

    pub fn availability(&self, metric: Metric) -> Availability {
        self.meter(metric).availability
    }

    pub fn availability_changed(&self, next: &Self) -> bool {
        Metric::ALL
            .iter()
            .any(|&metric| self.availability(metric) != next.availability(metric))
    }

    pub fn meter(&self, metric: Metric) -> &Meter {
        match metric {
            Metric::Cpu => &self.cpu,
            Metric::Ram => &self.memory,
            Metric::Gpu => &self.gpu,
            Metric::Vram => &self.vram,
            Metric::DiskActivity => &self.disk_activity,
            Metric::CpuFreq => &self.cpu_freq,
            Metric::CpuPower => &self.cpu_power,
            Metric::CpuTemp => &self.cpu_temp,
            Metric::GpuFreq => &self.gpu_freq,
            Metric::GpuPower => &self.gpu_power,
            Metric::GpuTemp => &self.gpu_temp,
            Metric::Fan => &self.fan,
            Metric::Read => &self.read,
            Metric::Write => &self.write,
            Metric::Download => &self.down,
            Metric::Upload => &self.up,
        }
    }

    pub fn summary(&self) -> String {
        let cpu = details(
            "CPU",
            &self.cpu,
            [&self.cpu_freq, &self.cpu_power, &self.cpu_temp],
        );
        if self.fan.unit.is_empty() {
            format!("{cpu}    RAM {}", self.memory)
        } else {
            format!("{cpu}    RAM {}    Fan {}", self.memory, self.fan)
        }
    }

    pub fn graphics(&self) -> String {
        let gpu = details(
            "GPU",
            &self.gpu,
            [&self.gpu_freq, &self.gpu_power, &self.gpu_temp],
        );
        format!("{gpu}    {} {}", Metric::Vram.label(), self.vram)
    }

    pub fn disk(&self) -> String {
        format!(
            "Disk {}    Read {}    Write {}",
            self.disk_activity, self.read, self.write
        )
    }

    pub fn traffic(&self) -> String {
        format!("Down {}    Up {}", self.down, self.up)
    }
}

fn details(name: &str, usage: &Meter, sensors: [&Meter; 3]) -> String {
    use std::fmt::Write;
    let mut output = format!("{name} {usage}");
    for meter in sensors {
        if !meter.unit.is_empty() {
            let _ = write!(output, "  {meter}");
        }
    }
    output
}

fn percentage_segments(percent: f32) -> u8 {
    (percent.clamp(0., 100.) * f32::from(SEGMENTS) / 100.).ceil() as u8
}

fn sensor(value: Measurement<f32>, unit: &'static str, scale: f32, format: Format) -> Meter {
    let n = match value {
        Ok(n) if n.is_finite() && (n >= 0. || unit == "°C") => n,
        Ok(_) => return Meter::missing(Unavailable::TemporarilyUnavailable),
        Err(reason) => return Meter::missing(reason),
    };
    let value = match unit {
        "GHz" => format_smolstr!("{:.2}", n / 1000.),
        "W" if n < 10. => format_smolstr!("{n:.1}"),
        _ => format_smolstr!("{n:.0}"),
    };
    let (value, unit) = if format == Format::Compact {
        let suffix = match unit {
            "GHz" => "G",
            "RPM" => "",
            "°C" => "°",
            _ => unit,
        };
        (format_smolstr!("{value}{suffix}"), "")
    } else {
        (value, unit)
    };
    Meter {
        value,
        unit: unit.into(),
        availability: Availability::Available,
        lit: percentage_segments(100. * n / scale),
    }
}

fn percent(value: Measurement<f32>) -> Meter {
    let n = match value {
        Ok(n) => n,
        Err(reason) => return Meter::missing(reason),
    };
    Meter {
        value: format_smolstr!("{n:.0}"),
        unit: "%".into(),
        availability: Availability::Available,
        lit: percentage_segments(n.round()),
    }
}

fn video_memory(memory: Measurement<VideoMemory>, format: Format) -> Meter {
    let memory = match memory {
        Ok(memory) => memory,
        Err(reason) => return Meter::missing(reason),
    };
    let gib = 1024_f64.powi(3);
    let used = memory.used as f64 / gib;
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Meter {
            value: match format {
                Format::Full => format_smolstr!("{used:.1}"),
                Format::Compact => format_smolstr!("{used:.1}G"),
            },
            unit: if format == Format::Full {
                "GiB".into()
            } else {
                SmolStr::default()
            },
            availability: Availability::Available,
            lit: percentage_segments(memory.percent()),
        };
    }
    let total = memory.total as f64 / gib;
    let (value, unit) = match format {
        Format::Full => {
            let total = format_smolstr!("{total:.1}");
            (
                format_smolstr!("{used:.1}"),
                format_smolstr!("/ {} GiB", total.trim_end_matches(".0")),
            )
        }
        Format::Compact => {
            let short = |n: f64| SmolStr::new(format_smolstr!("{n:.1}").trim_end_matches(".0"));
            let value = format_smolstr!("{}/{}G", short(used), short(total));
            if value.len() <= 7 {
                (value, SmolStr::default())
            } else {
                (format_smolstr!("{used:.0}/{total:.0}G"), SmolStr::default())
            }
        }
    };
    Meter {
        value,
        unit,
        availability: Availability::Available,
        lit: percentage_segments(memory.percent()),
    }
}

fn rate(value: Measurement<f64>, format: Format) -> Meter {
    let n = match value {
        Ok(n) => n,
        Err(reason) => return Meter::missing(reason),
    };
    // Each segment above 4 KiB/s spans a fourfold increase in throughput.
    let lit = if n > 0. {
        (n / 1024.).log(4.).ceil().clamp(1., f64::from(SEGMENTS)) as u8
    } else {
        0
    };
    let (value, unit) = rate_parts(n, format);
    Meter {
        value,
        unit: unit.into(),
        availability: Availability::Available,
        lit,
    }
}

fn rate_parts(mut n: f64, format: Format) -> (SmolStr, &'static str) {
    let mut unit = "B/s";
    for next in ["KiB/s", "MiB/s", "GiB/s", "TiB/s", "PiB/s", "EiB/s"] {
        if n < 1024.0 {
            break;
        }
        unit = next;
        n /= 1024.0;
    }
    if format == Format::Compact {
        let value = if n >= 100. || unit == "B/s" {
            format_smolstr!("{n:.0}")
        } else {
            SmolStr::new(format_smolstr!("{n:.1}").trim_end_matches(".0"))
        };
        return (format_smolstr!("{value}{}", &unit[..1]), "");
    }
    let value = if unit == "B/s" {
        format_smolstr!("{n:.0}")
    } else {
        format_smolstr!("{n:.1}")
    };
    (value, unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_missing_idle_and_binary_rates_distinctly() {
        assert_eq!(rate(Ok(128.8 * 1024.), Format::Compact).to_string(), "129K");
        assert_eq!(rate(Ok(1536.), Format::Compact).to_string(), "1.5K");
        let rate = |n| rate(n, Format::Full);
        assert_eq!(
            rate(Err(Unavailable::Initializing)),
            Meter::missing(Unavailable::Initializing)
        );
        assert_eq!(rate(Ok(0.)).lit, 0);
        assert_eq!(rate(Ok(1.)).lit, 1);
        assert_eq!(rate(Ok(1024_f64.powi(2))).lit, 5);
        assert_eq!(rate(Ok(1024_f64.powi(3))).lit, SEGMENTS);
        assert_eq!(rate(Ok(0.0)).to_string(), "0 B/s");
        assert_eq!(rate(Ok(1536.0)).to_string(), "1.5 KiB/s");
        assert_eq!(rate(Ok(1024.0 * 1024.0)).to_string(), "1.0 MiB/s");
    }
}
