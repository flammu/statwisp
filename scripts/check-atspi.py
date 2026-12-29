#!/usr/bin/env python3
"""Run with Python 3.11+, dbus-python, AT-SPI, dbus-run-session and xvfb-run.

    cargo build -p statwisp
    python3 scripts/check-atspi.py [path/to/statwisp]
"""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tomllib

import dbus
from dbus.bus import BusConnection

ROOT = Path(__file__).resolve().parents[1]
REGISTRY = "org.a11y.atspi.Registry"
ACCESSIBLE = "org.a11y.atspi.Accessible"
ACTION = "org.a11y.atspi.Action"
PROPERTIES = "org.freedesktop.DBus.Properties"


def isolated():
    with tempfile.TemporaryDirectory(prefix="statwisp-atspi-") as home:
        env = os.environ.copy()
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "AT_SPI_BUS_ADDRESS",
                    "DBUS_SESSION_BUS_ADDRESS", "NO_AT_BRIDGE", "XAUTHORITY"):
            env.pop(key, None)
        env.update(HOME=home, XDG_RUNTIME_DIR=home, XDG_CONFIG_HOME=home, XDG_CACHE_HOME=home,
                   XDG_STATE_HOME=home, GSETTINGS_BACKEND="memory", WINIT_X11_SCALE_FACTOR="1.25")
        command = ["xvfb-run", "-a", "-s", "-nolisten tcp -screen 0 1280x960x24",
                   "dbus-run-session", "--", sys.executable, __file__, "--inside", *sys.argv[1:]]
        return subprocess.run(command, env=env, check=False).returncode


def wait_for(description, query):
    deadline = time.monotonic() + 10
    error = None
    while time.monotonic() < deadline:
        try:
            if result := query():
                return result
        except dbus.DBusException as exc:
            error = exc  # A window can close while the registry is being traversed.
        time.sleep(0.05)
    raise TimeoutError(description) from error


class Node:
    def __init__(self, bus, reference):
        self.bus = bus
        self.reference = reference
        self.obj = bus.get_object(*reference, introspect=False)
        self.access = dbus.Interface(self.obj, ACCESSIBLE)
        self.component = dbus.Interface(self.obj, "org.a11y.atspi.Component")

    def get(self, key):
        return dbus.Interface(self.obj, PROPERTIES).Get(ACCESSIBLE, key)

    def children(self):
        return [Node(self.bus, ref) for ref in self.access.GetChildren()]

    def child(self, name):
        return wait_for(name, lambda: next(
            (n for n in self.children() if n.get("Name") == name), None))

    def clickable(self):
        return ACTION in self.access.GetInterfaces()

    def click(self):
        assert self.clickable() and dbus.Interface(self.obj, ACTION).DoAction(0), self.reference

    def bounds(self):
        return tuple(map(int, self.component.GetExtents(dbus.UInt32(0))))


def check(binary):
    home = Path.home()
    if not home.name.startswith("statwisp-atspi-") or os.environ["XDG_RUNTIME_DIR"] != str(home):
        raise RuntimeError("Run this check in its private Xvfb session.")
    config = home / "statwisp.toml"
    config.write_bytes((ROOT / "config/statwisp.example.toml").read_bytes())
    launcher = dbus.SessionBus().get_object("org.a11y.Bus", "/org/a11y/bus")
    status = dbus.Interface(launcher, PROPERTIES)
    bus = BusConnection(dbus.Interface(launcher, "org.a11y.Bus").GetAddress())
    registry = Node(bus, (REGISTRY, "/org/a11y/atspi/accessible/root"))
    controller = bus.get_object(REGISTRY, "/org/a11y/atspi/registry/deviceeventcontroller")
    pointer = dbus.Interface(controller, "org.a11y.atspi.DeviceEventController")

    def settings():
        return tomllib.loads(config.read_text())

    def windows():
        return [n for app in registry.children() for n in app.children()]

    def window(name):
        return wait_for(name, lambda: next((n for n in windows() if n.get("Name") == name), None))

    def menu():
        monitor = window("StatWisp")
        wait_for("all readings", lambda: len(monitor.children()) == len(settings()["metrics"]))
        order = [n.get("Name").partition(" ")[0].lower() for n in monitor.children()[:2]]
        assert order == settings()["metrics"][:2], order
        x, y, w, h = monitor.bounds()
        assert x > 0 and y > 0
        pointer.GenerateMouseEvent(x + w // 2, y + h // 2, "b3c")
        return window("StatWisp Menu")

    status.Set("org.a11y.Status", "IsEnabled", True)
    app = subprocess.Popen([binary, config])
    try:
        item = menu().child("Settings…")
        assert item.component.GrabFocus()
        item.click()
        prefs = window("Settings")
        plus = prefs.child("Increase Sampling interval")
        assert not prefs.child("Decrease GPU selection").clickable()
        x, y, w, h = prefs.bounds()
        a, b, c, d = plus.bounds()
        assert 0 < x <= a < a + c <= x + w and 0 < y <= b < b + d <= y + h
        assert plus.get("Description") == "1000 ms"
        plus.click()
        wait_for("draft interval", lambda: plus.get("Description") == "1500 ms")
        prefs.child("Displayed metrics · Edit…").click()
        metrics = window("Displayed metrics")
        up = metrics.child("Move up Download")
        down = metrics.child("Move down Download")
        assert not up.clickable()
        top = down.bounds()[1]
        down.click()
        wait_for("metric reorder", lambda: up.clickable() and down.bounds()[1] > top)
        assert metrics.child("Move down Download").reference == down.reference
        assert settings()["metrics"][:2] == ["upload", "download"]
        assert settings()["sampling"]["interval_ms"] == 1000
        metrics.child("Done").click()
        wait_for("metrics closed", lambda: len(windows()) == 1)
        prefs.child("Save").click()
        wait_for("saved interval", lambda: settings()["sampling"]["interval_ms"] == 1500)
        window("Settings").child("Back").click()
        window("StatWisp")
        status.Set("org.a11y.Status", "IsEnabled", False)
        wait_for("deactivation", lambda: not windows())
        status.Set("org.a11y.Status", "IsEnabled", True)
        menu().child("Quit").click()
        assert app.wait(timeout=10) == 0
        print("AT-SPI interaction and reactivation checks passed.")
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == "__main__":
    if not __debug__:
        sys.exit("This check requires Python assertions.")
    if sys.argv[1:2] != ["--inside"]:
        sys.exit(isolated())
    check(sys.argv[2] if len(sys.argv) > 2 else ROOT / "target/debug/statwisp")
