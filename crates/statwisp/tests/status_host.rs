#![cfg(all(target_os = "linux", feature = "x11"))]

mod support;

use std::{
    fs, thread,
    time::{Duration, Instant},
};
use support::*;
use zbus::Proxy;

async fn show_click_through(menu: &Proxy<'_>) -> Result<()> {
    click(menu, "Hide overlay").await?;
    click(menu, "Show overlay").await?;
    wait_for_overlay(true)
}

fn relaunch() -> Result<()> {
    let mut second = app_command().spawn()?;
    let start = Instant::now();
    while second.try_wait()?.is_none() {
        if start.elapsed() >= TIMEOUT {
            let _ = second.kill();
            let _ = second.wait();
            return Err("Second launch did not exit".into());
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(second.wait()?.success());
    Ok(())
}

#[test]
#[ignore = "requires Xvfb, xauth and dbus-run-session"]
fn status_host_recovery() -> Result<()> {
    if !isolated("status_host_recovery")? {
        return Ok(());
    }
    futures::executor::block_on(async {
        let (bus, registrations) = watcher().await?;
        let config = tempfile::tempdir()?;
        let path = config.path().join("tray.toml");
        let source = include_str!("../../../config/statwisp.example.toml")
            .replace("visible = true", "visible = false")
            .replace("click_through = false", "click_through = true")
            .replace("interval_ms = 1000", "interval_ms = 500");
        fs::write(&path, &source)?;
        let mut app = app_command().arg(&path).spawn()?;
        let result: Result<()> = async {
            let name = registrations
                .recv_timeout(TIMEOUT)
                .map_err(|e| format!("Initial status registration failed: {e}"))?;
            let menu = Proxy::new(&bus, name, "/MenuBar", "com.canonical.dbusmenu").await?;
            item(&menu, "Show overlay").await?;
            item(&menu, "Check for updates").await?;
            item(&menu, "CPU ").await?;
            item(&menu, "Down ").await?;
            click(&menu, "Pause sampling").await?;
            item(&menu, "Paused").await?;
            relaunch()?;
            item(&menu, "Hide overlay").await?;
            wait_for_overlay(false)?;
            item(&menu, "Paused").await?;
            click(&menu, "Resume sampling").await?;
            item(&menu, "CPU ").await?;
            item(&menu, "Down ").await?;
            show_click_through(&menu).await?;
            click(&menu, "Restore interaction").await?;
            wait_for_overlay(false)?;
            show_click_through(&menu).await?;
            relaunch()?;
            wait_for_overlay(false)?;
            show_click_through(&menu).await?;
            bus.release_name(WATCHER).await?;
            wait_for_overlay(false)?;
            let start = Instant::now();
            while menu
                .call::<_, _, bool>("AboutToShow", &(0i32,))
                .await
                .is_ok()
            {
                if start.elapsed() >= TIMEOUT {
                    return Err("Old status item remained registered".into());
                }
                thread::sleep(Duration::from_millis(50));
            }
            bus.request_name(WATCHER).await?;
            let name = registrations
                .recv_timeout(Duration::from_secs(30))
                .map_err(|e| {
                    format!("Status registration after opening the fallback failed: {e}")
                })?;
            let menu = Proxy::new(&bus, name, "/MenuBar", "com.canonical.dbusmenu").await?;
            click(&menu, "Hide overlay").await?;
            item(&menu, "Show overlay").await?;
            // Quit can close the bus before the reply. Verify the process exit below.
            let quit = click_event(item(&menu, "Quit").await?);
            menu.call_noreply("Event", &quit).await?;
            let start = Instant::now();
            while app.try_wait()?.is_none() {
                if start.elapsed() >= TIMEOUT {
                    return Err("App did not quit".into());
                }
                thread::sleep(Duration::from_millis(25));
            }
            assert!(app.wait()?.success());
            assert_eq!(fs::read_to_string(&path)?, source);
            Ok(())
        }
        .await;
        let _ = app.kill();
        let _ = app.wait();
        result
    })
}
