# Releasing StatWisp

The [Release workflow](../.github/workflows/release.yml) builds five packages from one commit. A maintainer reviews and publishes the draft on GitHub. Merges, tag pushes and pull requests never publish a release.

[Packages](#packages) · [Update signing](#configure-update-signing) · [Rehearsal](#prepare-a-candidate) · [Publishing](#create-and-publish) · [Recovery](#recovery)

## Packages

[Verify downloads](#verify-a-download) before installing. Quit StatWisp before a manual upgrade. Replace the example filenames below with the ones you downloaded.

| Target | Install | Build locally from the project root |
| --- | --- | --- |
| Windows x64 | Run the per-user installer or extract the ZIP and run `statwisp.exe`. Keep the portable marker beside it. | Run [`./packaging/windows.ps1`](../packaging/windows.ps1) in PowerShell 7. |
| macOS Apple silicon | Copy `StatWisp.app` from the DMG to Applications. | [Build the app and DMG](../README.md#build-a-local-macos-app) |
| Ubuntu 24.04 x86-64 | Run `sudo apt install ./StatWisp-0.1.0-linux-x86_64.deb` or extract the tar.gz and run `usr/bin/statwisp`. | Install `desktop-file-utils` and `dpkg-dev` alongside the [build prerequisites](../README.md#prerequisites), then run [`./packaging/linux.sh`](../packaging/linux.sh). |

Use the packaging scripts for distribution. They remap local Rust source paths in the executables and write packages to `target/dist/` unless `STATWISP_DIST_DIR` overrides it. The Linux archive requires the same desktop libraries as the DEB.

The DEB publishes its maintainer field. Set `STATWISP_DEB_MAINTAINER` to a public project contact in `Name <address>` format locally or as a repository variable.

The [Windows installer](../packaging/windows.nsi) reuses the registered directory on upgrade and rejects conflicting files on a fresh install. The packaging script verifies the NSIS download. Use `./packaging/windows.ps1 -TestInstall` under a test account with no existing installation. If checks fail, inspect the retained folder and uninstall any registered test copy before cleanup.

## Verify a download

Download the package and `SHA256SUMS` from the same release. Compare the hash for the exact filename.

- Linux — run `sha256sum --check --ignore-missing SHA256SUMS` and confirm the package passes.
- macOS — run `shasum -a 256 StatWisp-0.1.0-macos-arm64.dmg`.
- Windows — run `Get-FileHash StatWisp-0.1.0-windows-x86_64.zip -Algorithm SHA256` in PowerShell.

To verify build provenance with GitHub CLI, substitute the trusted repository and downloaded file in this example.

```sh
repo=example/StatWisp
file=StatWisp-0.1.0-linux-x86_64.deb
gh attestation verify "$file" --repo "$repo" \
  --signer-workflow "$repo/.github/workflows/release.yml"
```

GitHub-hosted builds produce unsigned Windows packages and an ad hoc signed Mac app without notarization. The OS may block these downloads. Include these limits in the release notes.

## Choose the update source

Ordinary local builds skip update checks. The workflow embeds its own repository. For a local build, replace the example with the trusted public GitHub repository before compiling.

```sh
export STATWISP_UPDATE_REPOSITORY=example/StatWisp
cargo build --locked --release
target/release/statwisp --update-source
target/release/statwisp --update-public-key
target/release/statwisp --check-updates
```

The first two commands print the embedded values or `disabled`. The third checks GitHub's latest stable release without credentials or installation. A build with a source alone offers manual downloads. In-app installation also requires a trusted public key and a [supported installation](usage.md#update-statwisp). Configure the source and public key before building the first distributed version. Users of an earlier unconfigured build need one manual installation.

## Configure update signing

Reuse the original Ed25519 key pair for every release. For a new project without a key, generate one with OpenSSL 3 in a private directory outside the checkout. Keep an encrypted backup. The last command prints the public key.

```sh
umask 077
openssl genpkey -algorithm ED25519 -out statwisp-update.pem
openssl pkey -in statwisp-update.pem -pubout -outform DER | tail -c 32 | xxd -p -c 64
```

| GitHub Actions setting | Value |
| --- | --- |
| Repository variable `STATWISP_UPDATE_PUBLIC_KEY` | 64 lowercase hexadecimal characters. Export the same variable before local builds that need in-app installation. |
| Repository secret `STATWISP_UPDATE_PRIVATE_KEY` | Complete PEM including both boundary lines. Only the key check and draft signing steps on manually dispatched `main` runs receive it. |

Restrict access to the workflow and secret. Changing keys requires a migration for installed clients. The [release script](../packaging/release.sh) signs the exact bytes of `update.json` and verifies `update.json.sig`. The [client](../crates/statwisp/src/updater/mod.rs) checks the signature, repository, version, package name, length and SHA-256. The package limit is 128 MiB. Packaging and installation both check that the new executable reports the expected version, source and public key.

## Sign native packages locally

Use a trusted machine with platform credentials already provisioned. Sign before computing checksums and signing the update manifest. Keep credentials outside the checkout.

- **Windows** needs Windows SDK SignTool on `PATH`. Set `STATWISP_WINDOWS_SIGN_THUMBPRINT` to the current user's 40-digit hexadecimal certificate thumbprint and `STATWISP_WINDOWS_TIMESTAMP_URL` to the issuer's HTTPS RFC 3161 endpoint. The script signs the executable and installer. The generated uninstaller has no separate signature.
- **macOS** uses `STATWISP_MACOS_SIGN_IDENTITY` for the full Developer ID Application identity. Store notarization credentials with `xcrun notarytool store-credentials` and set `STATWISP_MACOS_NOTARY_PROFILE` to that profile. The [packager](../packaging/macos.sh) signs the app and DMG, submits the DMG when configured and validates the stapled ticket. Keep `STATWISP_MACOS_BUNDLE_ID` stable across upgrades. Its default is `org.statwisp.StatWisp`.

## Prepare a candidate

1. Update `workspace.package.version` in [Cargo.toml](../Cargo.toml). Use three numeric components and an optional `-alpha.N`, `-beta.N` or `-rc.N` suffix with N from 1 to 255. Run `cargo check --workspace`, review [Cargo.lock](../Cargo.lock) and commit both files in the candidate PR.
2. Run **Actions → Release → Run workflow** on the candidate branch with draft creation unchecked. PRs matching the workflow's release paths also rehearse automatically. Review the cargo-deny advisory check and warnings.
3. Download the **StatWisp** artifact within 14 days. It contains five packages, `SHA256SUMS` and an unsigned `update.json`. Check clean installation, launch, [native behavior](verification.md#native-desktop-checklist), [resource use](verification.md#reproduce-the-resource-profile), upgrade and removal.
4. Merge and wait for all three [CI](../.github/workflows/ci.yml) platform jobs to pass on the exact `main` push commit.
5. Run **Release** on `main` with **Create a draft release** unchecked to verify readiness. This checks the commit, CI, unused tag and release, and that the numeric version exceeds every published stable version. It signs a fixed test message to confirm the configured keys match. No tag or draft is created.

Every rehearsal tests the installer and portable ZIP on Windows, validates the DEB metadata and exercises replacement and recovery with the Linux archive and macOS disk image. The final job signs a temporary copy of the assembled manifest with a disposable key and verifies the signature. The uploaded rehearsal artifact stays unsigned.

## Create and publish

Run **Release** on `main` with **Create a draft release** checked. The workflow checks the commit, CI results and tag availability before building and again before creating the draft. Leave tag creation to the workflow.

Open the verified draft link in the job summary. Check the target commit, `v<version>` tag, prerelease flag and eight attested files (five packages, checksums, manifest and signature). Review generated notes, known issues and upgrade guidance before selecting **Publish release**. Keep preview versions marked as prereleases.

## Check in-app upgrades

Use disposable installations of the previous version and a newer signed stable release. Exercise all five layouts. Verify version, source, public key, launch arguments, settings, placement and single-instance behavior after restart. Include custom Windows paths, macOS outside the DMG and both accepting and declining PackageKit authorization.

Test cancellation, invalid signatures, a mismatched repository, corrupt packages and read-only destinations. Confirm the previous version remains usable after rejection.

## Recovery

Windows, macOS and portable Linux keep a backup through the first five seconds after relaunch. A startup failure or early nonzero exit triggers a rollback attempt. Windows also tries to restore the registered version. This check misses hangs and later crashes. PackageKit owns DEB transactions. Reinstall a known-good package if verification after installation fails.

- **Before drafting**, rerun failed jobs while artifacts remain available. Start over if `main` advanced.
- **Before publishing**, keep any draft with failed uploads or digest checks unpublished. Inspect the files and tag before discarding an incomplete draft. An existing tag blocks reuse.
- **After publishing**, ship a corrected version with a new tag. Document recovery steps and preserve the original checksums and attestations.
