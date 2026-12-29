mod download;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod platform;
#[cfg(unix)]
mod replace;

use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use std::{
    env, fs, io,
    path::Path,
    process::{Child, Command, ExitStatus},
    sync::atomic::AtomicBool,
};
use tempfile::TempDir;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_SIZE: u64 = 128 * 1024 * 1024;
const KEY: Option<&str> = option_env!("STATWISP_UPDATE_PUBLIC_KEY");
pub const REPOSITORY: Option<&str> = match option_env!("STATWISP_UPDATE_REPOSITORY") {
    Some(name) if !name.is_empty() => {
        assert!(
            valid_repository(name),
            "STATWISP_UPDATE_REPOSITORY must be a GitHub owner/name"
        );
        Some(name)
    }
    _ => None,
};

const fn valid_repository(name: &str) -> bool {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] != b'/' {
        if !(bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' && i > 0 && bytes[i - 1] != b'-')
        {
            return false;
        }
        i += 1;
    }
    if i == 0 || i > 39 || i == bytes.len() || bytes[i - 1] == b'-' {
        return false;
    }
    let (_, repo) = bytes.split_at(i + 1);
    if matches!(repo, [] | b"." | b"..") || repo.len() > 100 {
        return false;
    }
    i = 0;
    while i < repo.len() {
        if !repo[i].is_ascii_alphanumeric() && !matches!(repo[i], b'.' | b'-' | b'_') {
            return false;
        }
        i += 1;
    }
    true
}

pub const fn configured() -> bool {
    REPOSITORY.is_some()
}

pub fn releases() -> io::Result<String> {
    let repo = repository()?;
    Ok(format!("https://github.com/{repo}/releases"))
}

fn repository() -> io::Result<&'static str> {
    REPOSITORY.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "No update repository configured",
        )
    })
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Deserialize)]
struct Manifest {
    repository: String,
    version: String,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    file: String,
    size: u64,
    sha256: String,
}

pub struct Update {
    pub version: Version,
    package: Option<Package>,
}

impl Update {
    pub fn size(&self) -> Option<u64> {
        self.package.as_ref().map(|p| p.size)
    }
}

fn newer(release: Release) -> io::Result<Option<Version>> {
    let version = release
        .tag_name
        .strip_prefix('v')
        .and_then(|v| Version::parse(v).ok())
        .ok_or_else(|| io::Error::other("Invalid release version"))?;
    if release.draft || release.prerelease || !version.pre.is_empty() || !version.build.is_empty() {
        return Err(io::Error::other("Expected a stable release"));
    }
    Ok((version > Version::parse(CURRENT).expect("Cargo version")).then_some(version))
}

fn decode_hex(value: &str) -> io::Result<[u8; 32]> {
    if value.len() != 64 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::Error::other("Invalid 32-byte hex value"));
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).expect("Validated hex pair");
    }
    Ok(bytes)
}

fn verify(
    key: &str,
    repository: &str,
    data: &[u8],
    signature: &[u8],
    version: &Version,
    suffix: &str,
) -> io::Result<Package> {
    let invalid = || io::Error::other("Untrusted update manifest");
    let bytes = decode_hex(key)?;
    let public = VerifyingKey::from_bytes(&bytes).map_err(|_| invalid())?;
    let sig = Signature::from_slice(signature).map_err(|_| invalid())?;
    public.verify_strict(data, &sig).map_err(|_| invalid())?;
    let manifest: Manifest = serde_json::from_slice(data)?;
    if !manifest.repository.eq_ignore_ascii_case(repository)
        || manifest.version != version.to_string()
    {
        return Err(invalid());
    }
    let expected = format!("StatWisp-{version}-{suffix}");
    let mut matches = manifest.packages.into_iter().filter(|p| p.file == expected);
    let package = matches.next().ok_or_else(invalid)?;
    if matches.next().is_some()
        || !(1..=MAX_SIZE).contains(&package.size)
        || decode_hex(&package.sha256).is_err()
    {
        return Err(invalid());
    }
    Ok(package)
}

fn asset(version: &Version, file: &str) -> io::Result<String> {
    Ok(format!("{}/download/v{version}/{file}", releases()?))
}

fn staging() -> io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("statwisp-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir()
}

pub fn check(cancel: &AtomicBool) -> io::Result<Option<Update>> {
    let repo = repository()?;
    let latest = format!("https://api.github.com/repos/{repo}/releases/latest");
    let dir = staging()?;
    let fetch = |name: &str, url: &str, limit| {
        let path = dir.path().join(name);
        download::fetch(url, &path, limit, cancel, |_| {})?;
        fs::read(path)
    };
    let release = serde_json::from_slice(&fetch("release", &latest, 1024 * 1024)?)?;
    let Some(version) = newer(release)? else {
        return Ok(None);
    };
    let package = match (
        KEY.filter(|k| !k.is_empty()),
        platform::suffix(&env::current_exe()?),
    ) {
        (Some(key), Some(suffix)) => {
            let data = fetch("manifest", &asset(&version, "update.json")?, 16384)?;
            let signature = fetch("signature", &asset(&version, "update.json.sig")?, 64)?;
            Some(verify(key, repo, &data, &signature, &version, suffix)?)
        }
        _ => None,
    };
    Ok(Some(Update { version, package }))
}

pub struct Download {
    dir: TempDir,
    version: Version,
    package: Package,
}

pub fn download(
    update: Update,
    cancel: &AtomicBool,
    progress: impl FnMut(u8),
) -> io::Result<Download> {
    let package = update
        .package
        .ok_or_else(|| io::Error::other("No verified package"))?;
    let dir = staging()?;
    let path = dir.path().join(&package.file);
    download::fetch(
        &asset(&update.version, &package.file)?,
        &path,
        package.size,
        cancel,
        progress,
    )?;
    download::verify(&path, &package)?;
    Ok(Download {
        dir,
        version: update.version,
        package,
    })
}

impl Download {
    pub fn install(self) -> io::Result<Restart> {
        let exe = env::current_exe()?;
        let suffix =
            platform::suffix(&exe).ok_or_else(|| io::Error::other("Unsupported installation"))?;
        if self.package.file != format!("StatWisp-{}-{suffix}", self.version) {
            return Err(io::Error::other("Installation changed"));
        }
        platform::install(self, &exe)
    }
}

fn command(path: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(std::process::Stdio::null());
    cmd
}

fn run(cmd: &mut Command) -> io::Result<()> {
    let status = cmd.status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "{:?} failed: {status}",
            cmd.get_program()
        )));
    }
    Ok(())
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn poll(child: &mut Child) -> io::Result<Option<ExitStatus>> {
    child.try_wait().inspect_err(|_| stop(child))
}

fn probe(exe: &Path, version: &Version) -> io::Result<()> {
    use std::{
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };

    let read = |arg: &str| -> io::Result<String> {
        let mut child = command(exe).arg(arg).stdout(Stdio::piped()).spawn()?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while poll(&mut child)?.is_none() {
            if Instant::now() >= deadline {
                stop(&mut child);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("Timed out checking {arg}"),
                ));
            }
            thread::sleep(Duration::from_millis(25));
        }
        let result = child.wait_with_output()?;
        if !result.status.success() {
            return Err(io::Error::other(format!("Installed {arg} check failed")));
        }
        Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
    };
    if read("--version")? != format!("StatWisp {version}")
        || !read("--update-source")?.eq_ignore_ascii_case(repository()?)
    {
        return Err(io::Error::other(
            "Unexpected installed version or update source",
        ));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub use platform::Restart;
#[cfg(unix)]
pub use replace::Restart;

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn stable_release_only_advances_the_current_version() {
        let release = |tag_name: &str| Release {
            tag_name: tag_name.to_owned(),
            draft: false,
            prerelease: false,
        };
        assert!(newer(release("v0.0.0")).expect("stable").is_none());
        assert!(newer(release("v1.0.0-rc.2")).is_err());
        assert!(newer(release("v1.0.0/other")).is_err());
        let current = Version::parse(CURRENT).expect("Cargo version");
        let next = Version::new(current.major + 1, 0, 0);
        assert_eq!(
            newer(release(&format!("v{next}"))).expect("stable"),
            Some(next)
        );
    }

    #[test]
    fn signature_binds_version_target_size_and_file() -> io::Result<()> {
        use std::fmt::Write;
        let signing = SigningKey::from_bytes(&[17; 32]);
        let mut key = String::new();
        for byte in signing.verifying_key().as_bytes() {
            write!(key, "{byte:02x}").expect("string");
        }
        let version = Version::new(1, 2, 3);
        let data = br#"{"repository":"example/statwisp","version":"1.2.3","packages":[{"file":"StatWisp-1.2.3-linux-x86_64.deb","size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}]}"#;
        let signature = signing.sign(data).to_bytes();
        let check = |data: &[u8], version: &Version, suffix: &str| {
            verify(&key, "Example/StatWisp", data, &signature, version, suffix)
        };
        let suffix = "linux-x86_64.deb";
        let package = check(data, &version, suffix)?;
        assert!(verify(&key, "other/statwisp", data, &signature, &version, suffix).is_err());
        assert!(check(data, &Version::new(1, 2, 4), suffix).is_err());
        assert!(check(data, &version, "linux-x86_64.tar.gz").is_err());
        let mut tampered = data.to_vec();
        tampered.push(b' ');
        assert!(check(&tampered, &version, suffix).is_err());
        let dir = staging()?;
        let path = dir.path().join(&package.file);
        fs::write(&path, b"abc")?;
        download::verify(&path, &package)?;
        fs::write(&path, b"abd")?;
        assert!(download::verify(&path, &package).is_err());
        Ok(())
    }

    #[test]
    fn release_source_is_a_fixed_github_path_or_disabled() {
        assert!(valid_repository("Example-1/StatWisp.next_v2"));
        for name in [
            "",
            "owner",
            "owner/",
            "/name",
            "a/.",
            "a/..",
            "a/b/c",
            "a/%2e",
            "a/b?x",
            "https://github.com/project/repo",
        ] {
            assert!(!valid_repository(name), "{name}");
        }
        if let Some(repo) = REPOSITORY {
            assert_eq!(
                releases().expect("release page"),
                format!("https://github.com/{repo}/releases")
            );
        } else {
            assert!(
                matches!(check(&AtomicBool::new(false)), Err(e) if e.kind() == io::ErrorKind::Unsupported)
            );
            assert!(releases().is_err());
        }
    }
}
