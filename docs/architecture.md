# StatWisp architecture

One desktop process runs per user session. A worker reads local counters. The main thread uses the latest snapshot for the overlay, tray, Windows taskbar and macOS menu bar.

```mermaid
flowchart LR
    OS[OS counters] --> Sampler[Sampler worker]
    Sampler -->|Snapshot| Slot[Latest sample]
    Slot -->|SampleReady| UI[Desktop event loop]
    UI -->|Start, pause, stop| Sampler
    UI --> View[Formatted readings]
    View --> Overlay[Overlay]
    View --> Status[Tray, taskbar or menu bar]
    Settings[Validated settings] --> UI
```

## Code map

The [Rust workspace](../Cargo.toml) forbids unsafe code. The desktop crate depends on the standard-library-only core. The separate [archive tool](../packaging/archive/src/main.rs) keeps compression dependencies out of the desktop binary.

| Entry point | Responsibility |
| --- | --- |
| [statwisp-core](../crates/statwisp-core/src/lib.rs) | Typed readings, unavailable values, counter deltas and rates |
| [Sampler](../crates/statwisp/src/lib.rs) | Source selection, provider connections, device identities and baselines |
| [Runtime](../crates/statwisp/src/runtime.rs) | Worker lifecycle, sample delivery and expiry |
| [View](../crates/statwisp/src/view.rs) | Units, bar levels, status text and compact formatting |
| [Desktop](../crates/statwisp/src/desktop/mod.rs) | Native events, windows, commands and the [status item](../crates/statwisp/src/desktop/tray.rs) |
| [Panel](../crates/statwisp/src/desktop/panel.rs) | Layout, controls, [input](../crates/statwisp/src/desktop/window.rs) and [rendering](../crates/statwisp/src/desktop/render.rs) |
| [Settings](../crates/statwisp/src/settings.rs) | TOML validation, [drafts](../crates/statwisp/src/desktop/preferences.rs) and atomic saves |
| [Updater](../crates/statwisp/src/updater/mod.rs) | Release discovery, package verification, installation and recovery |

## Measurement contract

A `Snapshot` records its monotonic completion time. Each `Measurement<T>` holds a value or an `Unavailable` reason. A missing sensor affects only its field. The [view](usage.md#read-the-meters) preserves measured zeroes and displays unavailable values as `--`.

Without a tray, the worker requests only sources needed by the selected metrics. A tray also needs the seven defaults and disk transfer rates. Download and upload share one source. The [probe](../crates/statwisp/examples/probe.rs) requests all fields, takes two samples one interval apart and retries once if a baseline is missing or expired.

- **Timing.** CPU and transfer rates use actual elapsed time. Reject invalid deltas, intervals below the provider minimum and gaps longer than three configured periods. Resume and sampling changes reset baselines. Display edits preserve shared sources.
- **Network.** Sum byte deltas for the same nonempty set of selected interfaces. A reset or membership change requires a fresh pair. The [network sampler](../crates/statwisp/src/network.rs) reads Linux procfs or the Darwin interface table, falling back to sysinfo on failure. Windows refreshes known counters by interface ID and rediscovers adapters about every ten seconds.
- **Storage.** Count each device once and keep separate baselines for different providers. Device discovery repeats about every ten seconds and responds to device changes. Skip reset counters and bound activity to 0–100%.

| Provider | Disk activity | Transfer rates |
| --- | --- | --- |
| [Windows](../crates/statwisp/src/windows.rs) | Physical disk `_Total` idle time subtracted from elapsed time | Mounted volumes |
| [Linux](../crates/statwisp/src/linux.rs) | Busiest whole device by I/O time | Same block statistics, with a mounted-volume fallback. Exclude partitions and stacked devices. |
| [macOS](../crates/statwisp/src/macos.rs) | Highest combined read and write time across devices | One physical storage driver per IOKit registry ID, including disks shared by APFS volumes |

### GPU selection and optional sensors

The [GPU collector](../crates/statwisp/src/gpu.rs) releases unused connections. On Windows and Linux, automatic selection tries accessible NVIDIA devices before native alternatives. An explicit unavailable index leaves GPU fields unavailable. Utilization and dedicated memory can succeed independently.

- **Windows** uses NVAPI or NVML for NVIDIA. [DXGI](../crates/statwisp/src/windows/gpu.rs) enumerates native adapters. WDDM counters match the selected adapter by LUID and report the busiest engine. Optional LibreHardwareMonitor or OpenHardwareMonitor WMI data can add clocks, power, temperatures and fan speeds.
- **Linux** uses NVML and [DRM cards](../crates/statwisp/src/linux/gpu.rs) in numeric order. AMD and Intel expose different counters. The sampler also reads hwmon and powercap when available.
- **macOS** uses IOAccelerator for Apple silicon utilization and shared memory. The macmon provider supplies optional sensors.

## Runtime and rendering

1. The worker waits for a command or the next monotonic deadline. It skips missed ticks and discards superseded controls. Pause stops periodic sampling.
2. The worker replaces the pending sample under a mutex. Only an empty slot needs a new wakeup. Menu and window commands travel separately.
3. The main thread takes the newest sample, rejects earlier generations and applies the current source selection. A live sample expires after three periods.
4. The winit event loop refreshes changed readings and waits for the next event or deadline. Quit cancels updates, interrupts the sampling wait and joins the worker. A driver query already in progress can delay exit.

[Layout](../crates/statwisp/src/desktop/panel/layout.rs) supplies drawing bounds, hit areas and keyboard order. [AccessKit](../crates/statwisp/src/desktop/panel/accessibility.rs) builds the accessibility tree on demand. Hidden and disabled controls cannot invoke stale actions.

GDI and Cairo repaint changed rectangles and overlapping layers, then present the cached surface. A layout or scale change triggers a full repaint. AppKit caches native text and skips a fully occluded monitor. The [shared strip](../crates/statwisp/src/desktop/strip.rs) groups readings for the [macOS menu bar](../crates/statwisp/src/desktop/tray/menu_bar.rs) and [Windows taskbar](../crates/statwisp/src/desktop/taskbar.rs). A separate [Explorer observer](../crates/statwisp/src/desktop/taskbar/shell.rs) checks the available gap. The transparent strip and its input window move and hide together.

## Configuration and storage

The [configuration reference](usage.md#configuration-file) lists paths, defaults and valid keys. The [example TOML](../config/statwisp.example.toml) supplies the defaults for both the app and probe. A missing explicit file or invalid settings produce a startup error. The desktop opens Settings with defaults and leaves the file untouched.

The editor holds a draft independently of incoming samples. Metric edits and visibility shortcuts save one field and update the same field in the draft. Save validates the draft, checks for external changes, edits the TOML, parses it again and syncs a sibling temporary file before replacement. New files use a no-clobber operation. The conflict check cannot exclude concurrent writers. Failed saves keep the draft and active settings.

The [build script](../crates/statwisp/build.rs) generates typed labels from the [locales](../crates/statwisp/locales). Missing, extra or empty translations fail the build.

## Session and window recovery

The [instance guard](../crates/statwisp/src/desktop/instance.rs) locks a per-user file keyed by desktop session and display. A second launch leaves an empty restore marker. A Windows event or filesystem notification wakes the running instance.

[Capabilities](../crates/statwisp/src/desktop/capabilities.rs) combine the display backend with status item availability. Losing the status item restores an interactive window without changing the saved preference. [Placement](../crates/statwisp/src/desktop/placement.rs) stores the monitor and logical offsets in `statwisp/placement.json` under the user state directory, falling back to local application data. Wayland owns placement.

## Application updates

The [update controller](../crates/statwisp/src/desktop/updates.rs) runs checks, downloads and installation on a separate worker. It stores the last check and skipped version by repository in `updates.json` beside the placement file. The [release guide](releases.md) covers the embedded source, manifest signature, package checks and rollback.
