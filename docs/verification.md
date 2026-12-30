# Verification

[0.1.0 results](#results-by-environment) · [Desktop checks](#reproduce-the-desktop-checks) · [Native checklist](#native-desktop-checklist) · [Resource profile](#reproduce-the-resource-profile)

## Results by environment

These checks cover StatWisp 0.1.0, including a [three-platform packaging rehearsal](https://github.com/flammu/statwisp/actions/runs/52483873708). The rehearsal produced five packages and an unsigned update manifest without creating a draft.

| Environment | Verified | Still to check |
| --- | --- | --- |
| Linux x86-64 | 19 tests passed in each of the default, Wayland-only and optimized default builds. Cairo incremental and full repaints matched at 100%, 125% and 150%. | Real GNOME and KDE sessions, mixed displays, suspend and resume |
| X11 and AT-SPI | Xvfb with a simulated tray covered host loss and return, click-through, relaunch, pause, keyboard navigation, accessible actions and reconnection. Layout checks covered 100–200% scaling and all three languages. | Live screen reader, window manager placement and compositor changes |
| Wayland | Headless Weston showed the interactive fallback and accepted relaunch without changing preferences in both builds. | Real shell policies, input devices and dragging |
| Windows x64 | 16 native tests passed, including GDI, WDDM and custom install paths. A same-version GNU upgrade retained the installation and taskbar. The MSVC installer, portable ZIP, upgrade helper and uninstall passed on GitHub Actions. | Explorer restart, mixed DPI, click-through and a screen reader |
| macOS arm64 | Native build, ad hoc code signature, DMG mounting and bundle checks on GitHub Actions | AppKit, VoiceOver, Spaces, sensors, Developer ID signing and notarization |

### Sensors and settings

- GPU utilization matched a nearby `nvidia-smi` sample, and memory readings differed by 1 MiB. Windows also returned WDDM usage and memory. Selecting an absent GPU left other readings live.
- Linux fixtures covered AMD and Intel discovery, sensor units, disk selection and provider changes. Physical AMD and Intel devices, multiple GPUs, fan RPM and Apple hardware need direct comparison.
- A Windows first-sample timeout during concurrent builds did not recur in isolation. Scheduling tests now isolate CPU, RAM and network. In-flight driver calls can still delay sampling or shutdown.
- Under Xvfb, all 16 metrics fit a 704 × 624 display at 200% scale. Reordering metrics preserved an unsaved interval. Opening legacy settings left the file intact. Saving removed the old color preference and retained other values.

### Distribution and updates

The Linux DEB and tar.gz contained identical executables, as did the Windows installer and ZIP. The packaged binaries contained no build account or home directory paths. The tar.gz used numeric ownership. The Windows ZIP included its portable marker. An in-place Windows upgrade preserved the custom directory, shortcut, uninstaller, settings, placement and update history.

An isolated Linux desktop ran two test builds labeled `0.0.0` and `0.1.0` against a local HTTPS server with a disposable update key. The test covered [no stable release](images/linux-no-stable-release.png), [an available update](images/linux-update-available.png), skipping and manually checking again, cancellation, invalid signatures and a corrupt archive. The portable installation upgraded and restarted with its original settings and single-instance behavior. No test version was published.

An Ubuntu 24.04 container tested the same upgrade with PackageKit and the APT backend. The previous version remained usable without authorization. An authorized transaction installed the DEB and restarted StatWisp. On the minimal image, PackageKit required `shared-mime-info` to recognize the package.

The [release rehearsal](releases.md#prepare-a-candidate) also checks the DEB identity and exercises portable Linux and macOS installation and rollback in temporary directories. Verify a live signed upgrade on all five installation layouts before relying on a new release channel.

Formatting, Clippy, Actionlint, ShellCheck and the locked advisory check passed. The advisory check warned about four unmaintained transitive dependencies at the time of the run (`chrono`, `zbus_names`, `zvariant` and `zvariant_derive`).

### Package sizes

These builds used Rust 1.100.1, default features and a disabled update source. The Windows build used the GNU target and NSIS 3.09. Sizes are in bytes. The [Linux packager](../packaging/linux.sh) enabled packed relative relocations, so a plain Cargo release build can be larger. Signing, toolchains and update configuration can also affect size.

| Target | Executable | Installer or DEB | ZIP or tar.gz |
| --- | ---: | ---: | ---: |
| Windows x64 | 1,531,392 | 704,017 | 705,661 |
| Linux x86-64 | 4,154,024 | 1,427,680 | 1,824,284 |

## Reproduce the desktop checks

Run the [common checks](../CONTRIBUTING.md#verify-a-change) and [probe](../README.md#check-readings-without-a-desktop) from the workspace root. For optimized tests, run `cargo test --release --locked --workspace --lib --bins`.

### Linux

On Ubuntu 24.04, add the following packages to the [build prerequisites](../README.md#prerequisites). The desktop tests use private displays, D-Bus sessions and temporary settings.

```sh
sudo apt install xvfb xauth dbus-daemon fonts-dejavu-core at-spi2-core python3-dbus weston
cargo clippy --locked --workspace --all-targets --no-default-features -- -D warnings
cargo test --locked --workspace --no-default-features
cargo build --locked --bin statwisp
cargo test --locked -p statwisp --test status_host -- --ignored --nocapture
/usr/bin/python3 scripts/check-atspi.py
/usr/bin/python3 scripts/check-wayland.py
```

To test a package, set `STATWISP_TEST_BINARY` to the executable's absolute path for the [tray test](../crates/statwisp/tests/status_host.rs). Pass the path as the first argument to the [AT-SPI](../scripts/check-atspi.py) and [Wayland](../scripts/check-wayland.py) scripts.

### Windows

Run the hidden-window test in a desktop session. The second test requires a WDDM adapter with performance counters.

```powershell
cargo test --locked -p statwisp --bin statwisp -- --ignored --exact desktop::gdi::tests::hidden_overlay_hit_testing
cargo test --locked -p statwisp --lib -- --ignored --exact windows::gpu::tests::read_native_adapter_without_vendor_libraries --nocapture
```

## Native desktop checklist

Record the build, OS, display backend, scale, sampling interval and tray availability. Mark each case as passed, fallback, failed or untested. Cross-target compilation alone leaves native behavior untested.

1. Compare idle and loaded readings with the OS monitor. Try automatic, explicit and missing GPUs. Check rate recovery after device changes and resume.
2. Exercise keyboard focus, scrolling, disabled controls and screen reader reconnection at 100%, 125%, 150% and 200%. Move the overlay between monitors and disconnect a display.
3. Pause with the overlay hidden. Restore input through the tray and by relaunching. Remove the tray host and verify an interactive overlay returns without starting another sampler.
4. Use a [disposable configuration](usage.md#configuration-file). Change the interval, interfaces and opacity. Reorder metrics before saving. Verify only the metric order saves immediately. Check restart, external conflicts, malformed files and reload while paused.

| Desktop | Additional checks |
| --- | --- |
| Windows | Restart Explorer in a test session. Try overflow, centered and left-aligned buttons, full-screen apps and mixed DPI. Fill and free the taskbar gap. Check clicks on readings, gaps, edges and adjacent shell controls while live and paused. |
| macOS | Build the [local app](../README.md#build-a-local-macos-app). Left-click the menu bar readings with the overlay visible and hidden. Verify visibility stays unchanged. Toggle both switches in the overlay menu, restart and recover through the compact icon. Test appearance, full-screen transitions, Spaces, menu bar crowding, Dock recovery and VoiceOver. |
| Linux | Test KDE with a host, GNOME without one and X11 with a compositor. Restart the tray host. Check Wayland dragging and unavailable controls. |

## Reproduce the resource profile

The [Linux harness](../crates/statwisp/tests/resources.rs) needs the [Linux test dependencies](#linux) and readable procfs scheduling and memory counters. Allow about 18 minutes.

```sh
cargo build --release --locked --bin statwisp
STATWISP_TEST_BINARY="$PWD/target/release/statwisp" \
  cargo test --locked -p statwisp --test resources -- --ignored --nocapture
```

To profile a [Linux package](releases.md#packages), set `STATWISP_TEST_BINARY` to the absolute path of the extracted `usr/bin/statwisp`. Each mode starts a fresh process, warms up for 60 seconds and records 300 one-second intervals. `STATWISP_PROFILE_WARMUP` and `STATWISP_PROFILE_SECONDS` shorten diagnostic runs.

CPU comes from per-thread scheduling time, with one busy logical core at 100%. RSS includes shared pages mapped into the process. Both measures exclude the display server and other processes. `STATWISP_DIAGNOSTICS=1` reports samples, redraws and delivery time from snapshot completion to UI consumption.

Compare against a matching baseline on the same hardware and power mode. Use these thresholds to investigate regressions.

| Measure | Review target |
| --- | --- |
| Median CPU | Below 0.5% for tray only and 1% with a stationary overlay |
| Resident memory | Up to 40 MiB for tray only and 100 MiB with an overlay. Check growth over 100 show/hide cycles. |
| Delivery time | 95th percentile below 250 ms |
| Idle and exit | No periodic sampling while paused or continuous redraws while hidden. Quit within one second during a ten-second sampling wait. |

### Resource measurements

The [README figures](../README.md#low-resource-use) come from the 0.1.0 Linux x86-64 package. The DEB and tar.gz contained the same executable, built with Rust 1.100.1 and `opt-level = "z"`.

The benchmark used Ubuntu 24.04 under WSL2, Xvfb at 1280 × 960 and 100% scale, and a simulated tray. It sampled the seven default readings once per second.

| Mode | Median CPU | CPU p95 | Median RSS |
| --- | ---: | ---: | ---: |
| Stationary overlay and tray | 0.130% | 0.174% | 32.78 MiB |
| Tray only | 0.089% | 0.167% | 26.45 MiB |
| Paused with overlay hidden | 0.004% | 0.006% | 26.26 MiB |

Both active runs delivered all 361 samples including warm-up, with p95 delivery at most 1 ms. The tray-only run recorded zero overlay redraws. The paused run published only the startup sample.

In a separate show/hide test, RSS measured 32.22 MiB after the first cycle and 32.46 MiB after 100 cycles. Quit during a ten-second sampling wait took 10.3 ms. Results vary with hardware, drivers and desktop environment.

<details>
<summary>Earlier build before size optimizations</summary>

This earlier 0.1.0 build used `opt-level = "s"` on the same machine with the seven default readings. Host load varied between runs.

| Mode | Median CPU | CPU p95 | Median RSS |
| --- | ---: | ---: | ---: |
| Tray only | 0.076% | 0.104% | 27.18 MiB |
| Stationary overlay and tray | 0.115% | 0.153% | 33.35 MiB |
| Paused with overlay hidden | 0.004% | 0.005% | 26.82 MiB |

Both active runs delivered all 361 samples including warm-up, with p95 delivery at most 1 ms. RSS rose from 32.98 to 33.27 MiB across 100 show/hide cycles. Quit during a ten-second sampling wait took 10.4 ms.

</details>
