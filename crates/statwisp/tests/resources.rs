#![cfg(all(target_os = "linux", feature = "x11"))]

mod support;

use std::{
    collections::HashMap,
    env, fs,
    process::Child,
    thread,
    time::{Duration, Instant},
};
use support::*;
use zbus::Proxy;

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Process {
    fn cpu(&self) -> Result<HashMap<std::ffi::OsString, u64>> {
        let mut threads = HashMap::new();
        for entry in fs::read_dir(format!("/proc/{}/task", self.0.id()))? {
            let entry = entry?;
            let stat = match fs::read_to_string(entry.path().join("schedstat")) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                other => other?,
            };
            threads.insert(
                entry.file_name(),
                stat.split_whitespace()
                    .next()
                    .ok_or("Missing CPU time")?
                    .parse()?,
            );
        }
        Ok(threads)
    }

    fn rss_mib(&self) -> Result<f64> {
        let data = fs::read_to_string(format!("/proc/{}/smaps_rollup", self.0.id()))?;
        let kib = data
            .lines()
            .find_map(|line| line.strip_prefix("Rss:"))
            .and_then(|s| s.split_whitespace().next())
            .ok_or("Missing resident memory")?;
        Ok(kib.parse::<f64>()? / 1024.)
    }

    fn observe(&self, mode: &str, warmup: u64, seconds: usize) -> Result<()> {
        thread::sleep(Duration::from_secs(warmup));
        let mut cpu = Vec::with_capacity(seconds);
        let mut memory = Vec::with_capacity(seconds);
        let mut before = self.cpu()?;
        let mut at = Instant::now();
        for _ in 0..seconds {
            thread::sleep(Duration::from_secs(1));
            let current = self.cpu()?;
            let elapsed = at.elapsed().as_secs_f64();
            at = Instant::now();
            // Per-thread schedstat avoids losing sub-percent loads to clock-tick rounding.
            let delta: u64 = current
                .iter()
                .map(|(key, now)| now.saturating_sub(*before.get(key).unwrap_or(&0)))
                .sum();
            cpu.push(delta as f64 / 1e7 / elapsed);
            memory.push(self.rss_mib()?);
            before = current;
        }
        let first = memory[0];
        let last = memory[seconds - 1];
        cpu.sort_by(f64::total_cmp);
        memory.sort_by(f64::total_cmp);
        let median = |v: &[f64]| (v[(seconds - 1) / 2] + v[seconds / 2]) / 2.;
        println!(
            "{mode}: {seconds} s after {warmup} s, CPU median {:.3}%, p95 {:.3}%, RSS median {:.2} MiB, first {:.2} MiB, last {:.2} MiB",
            median(&cpu),
            cpu[(seconds * 95).div_ceil(100) - 1],
            median(&memory),
            first,
            last
        );
        Ok(())
    }

    async fn quit(&mut self, menu: &Proxy<'_>) -> Result<Duration> {
        let event = click_event(item(menu, "Quit").await?);
        let start = Instant::now();
        menu.call_noreply("Event", &event).await?;
        while self.0.try_wait()?.is_none() {
            if start.elapsed() > TIMEOUT {
                return Err("Quit timed out".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        if !self.0.wait()?.success() {
            return Err("StatWisp exited unsuccessfully".into());
        }
        Ok(start.elapsed())
    }
}

#[test]
#[ignore = "18-minute Xvfb resource profile, requires Linux procfs and a private D-Bus session"]
fn resource_profile() -> Result<()> {
    if !isolated("resource_profile")? {
        return Ok(());
    }
    let seconds = env::var("STATWISP_PROFILE_SECONDS").map_or(Ok(300), |v| v.parse::<usize>())?;
    let warmup = env::var("STATWISP_PROFILE_WARMUP").map_or(Ok(60), |v| v.parse::<u64>())?;
    if !(1..=86400).contains(&seconds) || warmup > 3600 {
        return Err("Invalid sampling duration or warm-up".into());
    }
    futures::executor::block_on(async {
        let (bus, registrations) = watcher().await?;
        let config = tempfile::tempdir()?;
        let path = config.path().join("monitor.toml");
        let source = include_str!("../../../config/statwisp.example.toml")
            .replace("visible = true", "visible = false");
        for mode in ["tray", "overlay", "paused", "cycles", "long interval"] {
            let settings = if mode == "long interval" {
                source.replace("interval_ms = 1000", "interval_ms = 10000")
            } else {
                source.clone()
            };
            fs::write(&path, &settings)?;
            let mut app = Process(
                app_command()
                    .arg(&path)
                    .env("STATWISP_DIAGNOSTICS", "1")
                    .spawn()?,
            );
            let name = registrations.recv_timeout(TIMEOUT)?;
            let menu = Proxy::new(&bus, name, "/MenuBar", "com.canonical.dbusmenu").await?;
            item(&menu, "Show overlay").await?;
            if mode == "overlay" {
                click(&menu, "Show overlay").await?;
                wait_for_overlay(false)?;
            } else if mode == "paused" {
                click(&menu, "Pause sampling").await?;
                item(&menu, "Paused").await?;
            }
            match mode {
                "long interval" => thread::sleep(Duration::from_millis(250)),
                "cycles" => {
                    for i in 0..100 {
                        click(&menu, "Show overlay").await?;
                        wait_for_overlay(false)?;
                        click(&menu, "Hide overlay").await?;
                        item(&menu, "Show overlay").await?;
                        if matches!(i, 0 | 24 | 49 | 74 | 99) {
                            println!(
                                "After {} show/hide cycles: {:.2} MiB RSS",
                                i + 1,
                                app.rss_mib()?
                            );
                        }
                    }
                }
                _ => app.observe(mode, warmup, seconds)?,
            }
            let elapsed = app.quit(&menu).await?;
            println!("{mode} quit: {elapsed:.1?}");
            if mode == "long interval" && elapsed >= Duration::from_secs(1) {
                return Err("Quit was blocked by the sampling interval".into());
            }
            assert_eq!(fs::read_to_string(&path)?, settings);
        }
        Ok(())
    })
}
