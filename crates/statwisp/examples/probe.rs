use std::{env, fs, process::ExitCode, thread};

use statwisp::{
    Sampler,
    settings::{Metric, Settings},
    view::{Availability, View},
};
use statwisp_core::{Snapshot, Unavailable};

fn needs_baseline(snapshot: &Snapshot) -> bool {
    [
        snapshot.cpu_percent.err(),
        snapshot.disk.err(),
        snapshot.disk_activity.err(),
        snapshot.network.err(),
        snapshot.cpu_sensors.power_w.err(),
        snapshot.gpu_percent.err(),
        snapshot.gpu_sensors.power_w.err(),
    ]
    .into_iter()
    .any(|reason| {
        matches!(
            reason,
            Some(Unavailable::Initializing | Unavailable::BaselineExpired)
        )
    })
}

fn run() -> Result<(), String> {
    let settings = match env::args_os().nth(1) {
        Some(path) => {
            Settings::parse(&fs::read_to_string(&path).map_err(|e| format!("{path:?}: {e}"))?)?
        }
        None => Settings::defaults()?,
    };
    let mut sampler = Sampler::new()?;
    sampler.sample(&settings);
    thread::sleep(settings.interval());
    let mut snapshot = sampler.sample(&settings);
    if needs_baseline(&snapshot) {
        thread::sleep(settings.interval());
        snapshot = sampler.sample(&settings);
    }
    let percent =
        |v: statwisp_core::Measurement<f32>| v.map_or_else(|_| "--".into(), |n| format!("{n:.1}%"));
    let network = snapshot.network.map_or_else(
        |_| "down --  up --".into(),
        |r| {
            format!(
                "down {:.0} B/s  up {:.0} B/s",
                r.input_bytes_per_sec, r.output_bytes_per_sec
            )
        },
    );
    let disk = snapshot.disk.map_or_else(
        |_| "read --  write --".into(),
        |r| {
            format!(
                "read {:.0} B/s  write {:.0} B/s",
                r.input_bytes_per_sec, r.output_bytes_per_sec
            )
        },
    );
    let vram = snapshot.vram.map_or_else(
        |_| "--".into(),
        |m| {
            if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                format!("{} MiB", m.used >> 20)
            } else {
                format!("{} / {} MiB", m.used >> 20, m.total >> 20)
            }
        },
    );
    println!(
        "CPU {}  RAM {}  {network}  {disk}  GPU {}  {} {vram}",
        percent(snapshot.cpu_percent),
        percent(snapshot.memory_percent),
        percent(snapshot.gpu_percent),
        Metric::Vram.label(),
    );
    let view = View::from_reading(&statwisp::runtime::Reading::Live(snapshot));
    println!(
        "Disk {}  CPU freq {}  CPU power {}  GPU freq {}  GPU power {}",
        view.disk_activity, view.cpu_freq, view.cpu_power, view.gpu_freq, view.gpu_power
    );
    println!(
        "CPU temperature {}  GPU temperature {}  Fan {}",
        view.cpu_temp, view.gpu_temp, view.fan
    );
    for metric in Metric::ALL {
        let status = view.availability(metric);
        if status != Availability::Available {
            println!("{}: {status:?}", metric.key());
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
