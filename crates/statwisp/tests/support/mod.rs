use std::{
    collections::HashMap,
    env,
    error::Error,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use x11rb::{
    connection::Connection,
    protocol::{
        shape::{ConnectionExt as _, SK},
        xproto::{AtomEnum, ConnectionExt as _, MapState},
    },
};
use zbus::{
    Proxy,
    zvariant::{OwnedValue, Value},
};

pub const WATCHER: &str = "org.kde.StatusNotifierWatcher";
pub const TIMEOUT: Duration = Duration::from_secs(8);
pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Host(mpsc::Sender<String>);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Host {
    fn register_status_notifier_item(&self, service: String) {
        let _ = self.0.send(service);
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

pub async fn item(menu: &Proxy<'_>, prefix: &str) -> Result<i32> {
    let start = Instant::now();
    loop {
        let items: Vec<(i32, HashMap<String, OwnedValue>)> = menu
            .call("GetGroupProperties", &(Vec::<i32>::new(), vec!["label"]))
            .await?;
        let labels: Vec<_> = items
            .into_iter()
            .filter_map(|(id, mut fields)| {
                Some((id, String::try_from(fields.remove("label")?).ok()?))
            })
            .collect();
        if let Some((id, _)) = labels
            .iter()
            .find(|(_, text)| text.starts_with(prefix) && !text.contains("--"))
        {
            return Ok(*id);
        }
        if start.elapsed() >= TIMEOUT {
            return Err(format!("Menu is missing {prefix:?}: {labels:?}").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn click_event(id: i32) -> (i32, &'static str, Value<'static>, u32) {
    (id, "clicked", Value::from(0), 0)
}

pub async fn click(menu: &Proxy<'_>, label: &str) -> Result<()> {
    let event = click_event(item(menu, label).await?);
    menu.call::<_, _, ()>("Event", &event).await?;
    Ok(())
}

pub fn wait_for_overlay(click_through: bool) -> Result<()> {
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let title = x.intern_atom(false, b"_NET_WM_NAME")?.reply()?.atom;
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        for window in x.query_tree(root)?.reply()?.children {
            let Ok(name) = x
                .get_property(false, window, title, AtomEnum::ANY, 0, 32)?
                .reply()
            else {
                continue;
            };
            if name.value == b"StatWisp"
                && let Ok(attrs) = x.get_window_attributes(window)?.reply()
                && attrs.map_state == MapState::VIEWABLE
                && let Ok(shape) = x.shape_get_rectangles(window, SK::INPUT)?.reply()
                && shape.rectangles.is_empty() == click_through
            {
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(format!("Overlay did not reach click_through={click_through}").into())
}

pub fn app_command() -> Command {
    Command::new(
        env::var_os("STATWISP_TEST_BINARY")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_statwisp").into()),
    )
}

pub fn isolated(test: &str) -> Result<bool> {
    if let Some(marker) = env::var_os("STATWISP_PRIVATE_SESSION")
        && env::var_os("XDG_RUNTIME_DIR") == Some(marker)
    {
        return Ok(true);
    }
    let private = tempfile::tempdir()?;
    let status = Command::new("xvfb-run")
        .args([
            "-a",
            "-s",
            "-nolisten tcp -screen 0 1280x960x24",
            "dbus-run-session",
            "--",
        ])
        .arg(env::current_exe()?)
        .args(["--ignored", "--exact", test, "--nocapture"])
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("AT_SPI_BUS_ADDRESS")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("XAUTHORITY")
        .env("HOME", private.path())
        .env("XDG_CACHE_HOME", private.path())
        .env("XDG_DATA_HOME", private.path())
        .env("XDG_STATE_HOME", private.path())
        .env("XDG_CONFIG_HOME", private.path())
        .env("XDG_RUNTIME_DIR", private.path())
        .env("WINIT_X11_SCALE_FACTOR", "1")
        .env("STATWISP_PRIVATE_SESSION", private.path())
        .status()?;
    if !status.success() {
        return Err(format!("Private desktop check failed with {status}").into());
    }
    Ok(false)
}

pub async fn watcher() -> Result<(zbus::Connection, mpsc::Receiver<String>)> {
    let (sender, registrations) = mpsc::channel();
    let bus = zbus::connection::Builder::session()?
        .name(WATCHER)?
        .serve_at("/StatusNotifierWatcher", Host(sender))?
        .build()
        .await?;
    Ok((bus, registrations))
}
