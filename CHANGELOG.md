# Changelog

## [0.1.1](https://github.com/flammu/statwisp/releases/tag/v0.1.1) — 2026-12-30

### macOS

- Left-clicking menu bar readings now leaves the overlay unchanged.
- Right-click the overlay to switch **Overlay** and **Menu bar widget** on or off independently, as on Windows. Both choices persist across restarts. Turning off the widget keeps a compact CPU icon for access to the menu.
- Returning from Settings now respects the saved overlay visibility.

### Linux

- Updated the D-Bus dependencies to `zbus` 5.19.2 and `zvariant` 5.15.2 for [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740) and [RUSTSEC-2026-0741](https://rustsec.org/advisories/RUSTSEC-2026-0741).

## [0.1.0](https://github.com/flammu/statwisp/releases/tag/v0.1.0) — 2026-12-29

### Monitoring

- Choose from 16 metrics, including CPU and GPU temperatures and fan speed. The seven default readings are unchanged.
- Select a GPU automatically or by index on Windows and Linux. Added WDDM and DXGI on Windows and AMD and Intel counters on Linux.
- See why a reading is missing in [Metrics](docs/usage.md#read-the-meters) or the command-line probe. The probe retries once when a counter needs a fresh baseline.
- Linux now reads disk activity and transfer rates together and resets the baseline when switching providers.

### Desktop

- Added keyboard navigation, screen reader actions, scrolling and wrapping for long metric lists.
- Windows supports click-through with tray recovery and pairs taskbar readings when space is tight. X11 checks input shape and compositor support.
- Added incremental redraws and [resource profiling](docs/verification.md#reproduce-the-resource-profile).
- Removed theme switching. Schema 1 files still load. The next save removes the old color preference and keeps the other settings.

### Distribution

- Reduced executable and package sizes. Added optional local Windows signing, macOS Developer ID signing and notarization.
- Local builds skip update checks by default. Configured builds verify the update source and package before installation.
- Added installation conflict checks and startup recovery for portable, Windows installer and macOS updates. PackageKit handles Debian upgrades.
- Added `--check-updates` and `--update-public-key`. The desktop distinguishes an empty stable channel from a failed check.
- Added signing and package recovery rehearsals. Upgrades check that the installed app retains its update source and public key.
