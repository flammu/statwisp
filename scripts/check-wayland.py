#!/usr/bin/env python3
"""Exercise the no-tray fallback and second launch under a private headless Weston."""

from contextlib import contextmanager
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
SOCKET = "statwisp-test"


@contextmanager
def running(command, log, **environment):
    with log.open("w") as output:
        process = subprocess.Popen(command, stdout=output, stderr=output,
                                   env={**os.environ, **environment})
        try:
            yield process
        except Exception:
            print(log.read_text(errors="replace")[-3000:], file=sys.stderr)
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def wait_for(process, ready, description):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline and process.poll() is None:
        if ready():
            return
        time.sleep(0.05)
    raise RuntimeError(f"Failed to observe {description}")


def check(binary):
    home = Path.home()
    if not home.name.startswith("statwisp-wayland-") or os.environ["XDG_RUNTIME_DIR"] != str(home):
        raise RuntimeError("Run this check in its private Wayland session.")
    config = home / "statwisp.toml"
    defaults = (ROOT / "config/statwisp.example.toml").read_text()
    source = defaults.replace("click_through = false", "click_through = true").replace(
        "visible = true", "visible = false")
    config.write_text(source)
    command = ["weston", "--no-config", "--backend=headless-backend.so", "--renderer=pixman",
               "--shell=kiosk-shell.so", "--width=1200", "--height=800", "--idle-time=0",
               f"--socket={SOCKET}"]
    with running(command, home / "weston.log") as weston:
        wait_for(weston, (home / SOCKET).is_socket, "the private Wayland socket")
        log = home / "monitor.log"
        command = [binary, config]
        with running(command, log, WAYLAND_DISPLAY=SOCKET, WAYLAND_DEBUG="client") as app:
            def frames():
                trace = log.read_text(errors="replace")
                return len(re.findall(r"wl_surface[#@]\d+\.attach\(wl_buffer", trace))

            wait_for(app, lambda: frames() >= 2, "the fallback overlay and updated buffers")
            before = frames()
            subprocess.run(command, check=True, timeout=10,
                           env={**os.environ, "WAYLAND_DISPLAY": SOCKET})
            wait_for(app, lambda: frames() > before, "a frame after relaunch")
            assert config.read_text() == source
            assert not (home / "statwisp" / "placement.json").exists()
            trace = log.read_text(errors="replace")
            assert "StatWisp" in trace and "Cannot draw window" not in trace
            print("Wayland fallback, presentation, relaunch and preferences passed")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--inside"]:
        check(Path(sys.argv[2]))
    else:
        binary = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/debug/statwisp"
        with tempfile.TemporaryDirectory(prefix="statwisp-wayland-") as home:
            env = os.environ.copy()
            for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "AT_SPI_BUS_ADDRESS",
                        "DBUS_SESSION_BUS_ADDRESS", "XAUTHORITY"):
                env.pop(key, None)
            env.update(HOME=home, XDG_RUNTIME_DIR=home, XDG_CONFIG_HOME=home,
                       XDG_CACHE_HOME=home, XDG_DATA_HOME=home, XDG_STATE_HOME=home)
            sys.exit(subprocess.run(["dbus-run-session", "--", sys.executable, __file__,
                                     "--inside", binary], env=env, check=False).returncode)
