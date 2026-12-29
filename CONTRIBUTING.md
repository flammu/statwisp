# Contributing to StatWisp

## Report a bug

Include steps to reproduce, expected and actual behavior, the StatWisp revision, OS version and display scale. On Linux, include the desktop environment and display protocol. For tray issues, say whether the icon appeared. For missing readings, include the [probe output](README.md#check-readings-without-a-desktop).

Before posting logs, probe output or configuration, remove usernames, personal paths, network addresses, interface names and credentials. Crop screenshots to the relevant controls and check any visible paths.

## Verify a change

Read the [project rules](AGENTS.md) and [code map](docs/architecture.md#code-map). Install the [build prerequisites](README.md#prerequisites), then run these checks from the workspace root.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

| When changing | Also check |
| --- | --- |
| Desktop behavior or rendering | [Desktop tests](docs/verification.md#reproduce-the-desktop-checks) and [native controls](docs/verification.md#native-desktop-checklist) on affected platforms |
| Sampling, rendering or shutdown | [Resource profile](docs/verification.md#reproduce-the-resource-profile) |
| Configuration | Load an older file, save a [local copy](docs/usage.md#configuration-file) and update the field reference |
| Packaging or updates | [Release rehearsal](docs/releases.md#prepare-a-candidate) |

## Submit a change

Branch from the latest `main` and open a focused pull request against it. Describe the user-visible effect, checks run and untested platforms. Include a cropped screenshot for visual changes.

[CI](.github/workflows/ci.yml) skips native builds for documentation-only pull requests. Pushes to `main`, tags and manual runs use all three platforms. Before merging, review the applicable checks and resolve review threads under the repository's branch rules.
