# Using StatWisp

[Start StatWisp](../README.md#run-from-source) and drag the header to move the overlay. Right-click anywhere on it to open the menu. **Pause sampling** stops measurements. Hiding the overlay keeps the tray readings live.

[Metrics](#choose-and-order-metrics) · [Settings](#settings) · [Configuration file](#configuration-file) · [Restore the overlay](#restore-the-overlay) · [Updates](#update-statwisp)

## Choose and order metrics

Open **Metrics…** from the menu or choose **Settings → Displayed metrics → Edit…**.

1. Select **+ Add** or **Remove**. Keep at least one reading.
2. Use **↑** and **↓** to reorder the list. The overlay, Windows taskbar and macOS menu bar share this order.
3. Select **Done** to close the editor. **Reset defaults** restores the seven original readings.

Changes in the [metrics editor](images/linux-metrics.png) save immediately. Other unsaved settings stay pending. With four or more readings, network rates at the start of the list appear in the header. Long lists wrap to fit the screen.

![All 16 metrics on Linux with two rows of meters and network rates in the header](images/linux-overlay-wrapped.png)

## Read the meters

CPU, disk activity and transfer rates need two samples. Allow one interval after startup or resume. A zero is a reading. A `--` means no value is available. Open **Metrics…** to see whether the source is starting, paused, disabled, unsupported, inaccessible or missing a driver.

| Meter | Compact label | Meaning |
| --- | --- | --- |
| Download, Upload | ↓, ↑ | Total traffic across selected interfaces. Choose a physical interface to avoid counting the same traffic through a VPN or bridge. |
| CPU, RAM, GPU | C, M, G | CPU usage, memory in use and selected GPU utilization, each as a percentage. |
| VRAM, Shared | V, S | Used and total dedicated GPU memory on Windows and Linux. On Apple silicon, **Shared** shows GiB already counted in RAM. |
| Disk | D | Time spent handling I/O during the last interval. Windows averages physical disks. Linux and macOS show the busiest disk. |
| Read, Write | R, W | Disk transfer rates. The first segment covers up to 4 KiB/s. Each additional segment quadruples the range. |
| C.Freq, G.Freq | CF, GF | CPU and GPU clock speeds. The bars fill at 6 GHz and 3 GHz respectively. |
| C.Pwr, G.Pwr | CP, GP | CPU and GPU power. The bars fill at 250 W and 500 W respectively. |
| C.Temp, G.Temp | CT, GT | CPU and GPU temperatures. Both bars fill at 100 °C. |
| Fan | F | Highest fan speed reported. The bar fills at 6,000 RPM. |

Numbers can exceed the bar scales. In compact views, `K`, `M` and `G` on transfer rates mean KiB/s, MiB/s and GiB/s.

### Choose a GPU

On Windows and Linux, open **Settings → GPU selection**. Use **+** to step from **Auto** to GPU 0, GPU 1 and so on. Step back past GPU 0 for **Auto**, then save. NVIDIA devices come first. [Other adapters](architecture.md#gpu-selection-and-optional-sensors) follow driver order. If GPU readings disappear after hardware or driver changes, check the index.

Apple silicon uses the built-in GPU. Intel Macs lack GPU readings. Sensor support varies by driver and device. Use the [probe](../README.md#check-readings-without-a-desktop) to check every field.

## Settings

Open **Settings…** to see the active file and [available controls](images/linux-settings.png). Choose **Save** to apply changes, then **Back** to return. **Discard** drops unsaved changes. **Reload file** replaces the draft and active settings only if the file is valid. If another program changed the settings, review the file and reload before saving again.

- **Sampling interval** changes in 500 ms steps. Select one or more **Network interfaces** or choose **All** to clear the filter. Windows can take about ten seconds plus a sample to detect a changed adapter.
- **Language** offers English, Simplified Chinese and Traditional Chinese for menus and controls. Metric labels and units stay in English. On Ubuntu, install `fonts-noto-cjk` if Chinese characters appear as boxes.
- **Overlay size** changes the text and meters. With the defaults, [Small](images/linux-overlay-small.png) is 233 × 100, [Medium](images/linux-overlay-medium.png) is 253 × 116 and [Large](images/linux-overlay-large.png) is 297 × 136 logical pixels. Width varies with the selected readings.
- **Opacity** changes in steps of five percentage points. **Always on top** depends on desktop support.
- **Show overlay at startup** sets initial visibility on macOS and Linux. Windows uses the **Overlay** menu switch.

### Windows taskbar

Right-click the overlay, taskbar readings or tray icon to toggle **Overlay** and **Taskbar widget** independently. Both switches save immediately and control startup visibility. If both are off, right-click the tray icon to restore either one. Left-click the tray icon for detailed readings and **Restore interaction**. Left-clicking the taskbar readings leaves visibility unchanged.

The widget uses free space beside the notification area on the primary horizontal taskbar. It pairs readings when space is tight and hides when neither layout fits, a full-screen app covers the display or the layout cannot be verified. Vertical and auto-hide taskbars are unsupported.

### macOS controls

Left-clicking the menu bar readings leaves the overlay unchanged. Hover for details or right-click for the menu. A crowded menu bar can switch to two readings per column.

Right-click the overlay to toggle **Overlay** and **Menu bar widget** independently. Both switches save immediately and control startup visibility. Turning off the widget leaves a compact CPU icon. Click the icon or right-click the readings to show the overlay again or change **Compact menu bar**.

Use **⌘,** for Settings and **⌘Q** to quit. **Show on all Spaces** applies to the monitor. Full-screen apps can still cover it.

### Linux desktops

The tray needs a StatusNotifier host. Without one, the overlay stays interactive and closing it offers **Quit** or **Cancel**. On X11, opacity needs a compositor and click-through needs Shape 1.1. On Wayland the compositor controls placement and stacking. The overlay stays opaque and interactive.

## Restore the overlay

Launch StatWisp again in the same desktop session. The existing process opens an interactive window and keeps its configuration path, pause state and settings draft.

**Click-through** sends clicks to the window underneath. It requires a working status item on Windows, macOS or supported X11 desktops. Choose **Restore interaction** from the tray or menu bar for temporary access. On macOS you can also activate StatWisp from the Dock and choose **StatWisp → Restore Interaction**.

Saving, reloading or showing a hidden overlay can reapply the saved preference. To keep input enabled, turn off **Click-through** and save.

## Keyboard and accessibility

With the overlay focused, press **Shift+F10** or the **Menu** key. Use **↑** or **↓** to select an item, **Enter** to activate it and **Escape** to dismiss the menu.

| In Settings or Metrics | Keys |
| --- | --- |
| Move between enabled controls | Tab, Shift+Tab or arrow keys |
| Activate a control | Enter or Space |
| Scroll | Page Up, Page Down, Home or End |
| Save Settings | Ctrl+S or ⌘S |
| Close Metrics or discard a Settings draft | Escape |

Screen readers can access control names, states, actions and readings. The list scrolls to keep keyboard focus visible.

## Configuration file

StatWisp uses the [embedded defaults](../config/statwisp.example.toml) until you save settings or supply a file. **Settings** shows the active path.

| Platform | Default file |
| --- | --- |
| Windows | `%APPDATA%\StatWisp\statwisp.toml` |
| macOS | `~/Library/Application Support/StatWisp/statwisp.toml` |
| Linux | `$XDG_CONFIG_HOME/statwisp/statwisp.toml`, normally `~/.config/statwisp/statwisp.toml` |

To try a separate configuration, quit the running instance and copy the example to `config/statwisp.local.toml`. Git ignores this copy. Start StatWisp with the copy so edits save there.

```sh
cargo run --locked -- config/statwisp.local.toml
```

Use schema 1 and keep the top-level keys above the first table. Unknown keys and out-of-range values fail validation.

| Key | Default | Accepted values |
| --- | --- | --- |
| `schema_version` | `1` | `1` |
| `language` | `"en"` | `"en"`, `"zh-CN"`, `"zh-TW"` |
| `metrics` | Seven readings | A nonempty array of unique names in display order |
| `sampling.interval_ms` | `1000` | Integer from 500 to 10000 |
| `sampling.interfaces` | `[]` | Exact, nonblank interface names. An empty array selects all. |
| `sampling.gpu_index` | Omitted | Integer from 0 to 255. Omit for Auto. Ignored on macOS. |
| `overlay.size` | `"medium"` | `"small"`, `"medium"`, `"large"` |
| `overlay.opacity_percent` | `80` | Integer from 20 to 100 |
| `overlay.visible`, `overlay.always_on_top`, `taskbar.visible` | `true` | Boolean |
| `overlay.click_through`, `macos.all_spaces`, `macos.compact_menu_bar`, `updates.auto_check` | `false` | Boolean |

The default metric order is `download`, `upload`, `cpu`, `ram`, `gpu`, `vram`, `disk_activity`. Use `vram` for **Shared** on Apple silicon. Other choices are `read`, `write`, `cpu_freq`, `cpu_power`, `cpu_temp`, `gpu_freq`, `gpu_power`, `gpu_temp` and `fan`.

Older files with `overlay.skin` set to `"classic"` or `"graphite"` open in Classic. The next save removes that field.

## Update StatWisp

Run `statwisp --version` to check the installed version. Use `statwisp --update-source` and `statwisp --update-public-key` to inspect the embedded GitHub repository and verification key. The default local build prints `disabled` for both and skips manual and automatic checks.

Run `statwisp --check-updates` to check once without opening the desktop, downloading an installer or changing your update history. A reachable repository with no stable release yet gets a separate message. A missing source, a failed request or an invalid signature returns a nonzero exit code.

1. On a [configured build](releases.md#choose-the-update-source), select **Settings → Check for updates…**. Only newer stable releases are offered.
2. Use **View release** to review the changes. Save or discard pending settings before choosing **Update and restart**. You can cancel until installation begins.
3. If installation is unavailable or fails, use **Retry** or [install a verified package manually](releases.md#packages). Builds without a trusted signing key offer manual downloads only.

**Check GitHub for updates daily** is off by default. **Later** dismisses the prompt. **Skip version** silences automatic prompts for that version. Manual checks still show it. Downloads require approval.

- **Windows** needs the registered install directory and uninstaller, or a writable portable folder with `statwisp.portable` beside `statwisp.exe`. Keep system curl, PowerShell and tar available for ZIP updates.
- **macOS** needs an Apple silicon app in a writable location outside the DMG.
- **Linux** uses system curl. In-app DEB upgrades require `packagekit` and `shared-mime-info`. Without the PackageKit service or MIME database, the app offers a manual download. For portable updates, keep the extracted `usr` tree together in a writable directory.

See [recovery](releases.md#recovery) if the new version fails to start.
