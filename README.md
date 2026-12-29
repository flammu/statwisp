# StatWisp

StatWisp is a lightweight system monitor written in Rust for Windows, macOS and Linux. Its floating overlay shows network speeds, CPU, RAM, GPU, graphics memory and disk activity.

**[Download StatWisp](https://github.com/flammu/statwisp/releases/latest)** · [Installation](docs/releases.md#packages) · [User guide](docs/usage.md) · [Run from source](#run-from-source)

## Low resource use

In our [Linux benchmark](docs/verification.md#resource-measurements), StatWisp used **1.3 ms of CPU time per second** with the default overlay and tray active.

<img align="right" src="docs/images/linux-overlay-medium.png" width="253" alt="StatWisp on Linux showing two network rates above five meters">

| Mode | CPU | Memory |
| --- | ---: | ---: |
| Overlay + tray | **0.130%** | **32.78 MiB** |
| Tray only | 0.089% | 26.45 MiB |
| Tray only, paused | 0.004% | 26.26 MiB |

These are five-minute medians for the StatWisp process on a virtual Linux desktop. CPU is relative to one logical core. Memory is resident set size (RSS), including shared pages. [Reproduce the test](docs/verification.md#reproduce-the-resource-profile).

One sampler updates the seven default readings every second. All views share the latest sample and [redraw on demand](docs/architecture.md#runtime-and-rendering). StatWisp keeps no reading history.

The [packaged executables](docs/verification.md#package-sizes) measured **1.46 MiB** on Windows x64 and **3.96 MiB** on Linux x86-64.

## Desktop controls

Drag the header to move the overlay. Right-click anywhere on it to open the menu, or press **Shift+F10** when the overlay has focus.

- Open [**Metrics…**](docs/usage.md#choose-and-order-metrics) to choose and reorder up to 16 readings or see why a value shows `--`.
- For fewer sensor reads, increase **Sampling interval** in [**Settings…**](docs/usage.md#settings) to a maximum of 10 seconds.
- Adjust size, opacity, GPU and network interfaces in Settings or the [TOML file](docs/usage.md#configuration-file).
- Hide the overlay to monitor from the tray, or choose **Pause sampling** to stop periodic sensor reads.
- Launch StatWisp again to [restore a hidden or click-through overlay](docs/usage.md#restore-the-overlay).

Show readings on the [Windows taskbar](docs/usage.md#windows-taskbar) or in the [macOS menu bar](docs/usage.md#macos-controls). On [Linux](docs/usage.md#linux-desktops), the overlay works on X11 and Wayland. The tray menu needs a StatusNotifier host.

## Run from source

Install [rustup](https://rustup.rs/) and the [platform dependencies](#prerequisites), then run the optimized build from the project root in a desktop session.

```sh
cargo run --locked --release
```

For Wayland only, append `--no-default-features`. Local builds skip [update checks](docs/usage.md#update-statwisp) by default.

### Prerequisites

The [toolchain file](rust-toolchain.toml) selects the Rust version.

- **Windows** requires the MSVC build tools and Windows SDK.
- **macOS** requires Xcode with Swift.
- **Linux** uses Pango and Cairo. On Ubuntu, install these packages.

```sh
sudo apt install build-essential pkg-config libcairo2-dev libpango1.0-dev \
  libx11-dev libx11-xcb-dev libxcursor-dev libxi-dev libxrandr-dev \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
```

### Check readings without a desktop

The probe prints readings and explains missing values without saving settings. Use the [defaults](config/statwisp.example.toml) or pass a TOML file.

```sh
cargo run --locked --example probe
cargo run --locked --example probe -- config/statwisp.example.toml
```

### Build a local macOS app

```sh
./packaging/macos.sh
open target/dist/StatWisp.app
```

The script also writes a DMG and checksum to `target/dist/`. It uses ad hoc signing by default.

## Project

[Contributing](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [Verification](docs/verification.md) · [Changelog](CHANGELOG.md) · [MIT license](LICENSE)
