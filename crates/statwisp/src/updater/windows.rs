use super::{Download, command, download, probe, run};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WOW64_64KEY},
};

pub(super) fn system(name: &str) -> io::Result<PathBuf> {
    Ok(PathBuf::from(winsafe::GetSystemDirectory().map_err(io::Error::other)?).join(name))
}

pub(super) fn suffix(exe: &Path) -> Option<&'static str> {
    if !cfg!(target_arch = "x86_64") || !exe.ends_with("statwisp.exe") {
        return None;
    }
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StatWisp_is1",
        KEY_READ | KEY_WOW64_64KEY,
    );
    let registered = match &key {
        Ok(key) => Some(PathBuf::from(
            key.get_value::<String, _>("InstallLocation").ok()?,
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    let inno = key
        .as_ref()
        .ok()
        .and_then(|key| key.get_value::<String, _>("Inno Setup: App Path").ok())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let suffix = package_for(exe, registered.as_deref(), inno.as_deref())?;
    if suffix == SETUP {
        let key = key.ok()?;
        if key.get_value::<String, _>("DisplayName").ok()? != "StatWisp"
            || key.get_value::<String, _>("DisplayVersion").ok()? != super::CURRENT
        {
            return None;
        }
    }
    Some(suffix)
}

const SETUP: &str = "windows-x86_64-setup.exe";
const PORTABLE: &str = "windows-x86_64.zip";

fn package_for(exe: &Path, registered: Option<&Path>, inno: Option<&Path>) -> Option<&'static str> {
    let dir = exe.parent()?;
    let marker = dir.join("statwisp.portable");
    let nsis_uninstaller = dir.join("Uninstall StatWisp.exe");
    let inno_uninstaller = dir.join("unins000.exe");
    if let Some(path) = registered {
        if !path.is_absolute() {
            return None;
        }
        if path.join("statwisp.exe").canonicalize().ok()? == exe.canonicalize().ok()? {
            let confirmed = if let Some(inno) = inno
                && inno_uninstaller.is_file()
            {
                inno.is_absolute() && inno.canonicalize().ok()? == path.canonicalize().ok()?
            } else {
                nsis_uninstaller.is_file()
            };
            return (confirmed && !marker.try_exists().ok()?).then_some(SETUP);
        }
    }
    if nsis_uninstaller.try_exists().ok()?
        || inno_uninstaller.try_exists().ok()?
        || !marker.is_file()
    {
        return None;
    }
    Some(PORTABLE)
}

pub struct Restart;

pub(super) fn install(download: Download, exe: &Path) -> io::Result<Restart> {
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("Missing installation directory"))?;
    if exe.metadata()?.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Read-only executable",
        ));
    }
    tempfile::NamedTempFile::new_in(dir)?.close()?;
    let package = download.dir.path().join(&download.package.file);
    let portable = download.package.file.ends_with(PORTABLE);
    let (payload, digest) = if portable {
        let new = download.dir.path().join("new.exe");
        run(command(system("tar.exe")?)
            .args(["-xOf"])
            .arg(&package)
            .arg("statwisp.exe")
            .stdout(fs::File::create_new(&new)?))?;
        let mut hash = String::with_capacity(64);
        for byte in download::digest(&new)?.1 {
            use std::fmt::Write;
            write!(hash, "{byte:02x}").expect("string");
        }
        probe(&new, &download.version)?;
        (new, hash)
    } else {
        (package, download.package.sha256)
    };
    let mut helper = command(system(r"WindowsPowerShell\v1.0\powershell.exe")?);
    helper
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("install.ps1"),
        ])
        .env("SW_PARENT", std::process::id().to_string())
        .env("SW_TARGET", exe)
        .env("SW_PAYLOAD", payload)
        .env("SW_PAYLOAD_SHA256", digest)
        .env("SW_REPOSITORY", super::repository()?)
        .env("SW_PUBLIC_KEY", super::PUBLIC_KEY.unwrap_or("disabled"))
        .env("SW_VERSION", download.version.to_string())
        .env("SW_CURRENT", super::CURRENT)
        .env("SW_PORTABLE", if portable { "1" } else { "0" })
        .env("SW_CONFIG", env::args_os().nth(1).unwrap_or_default());
    helper.spawn()?;
    let _ = download.dir.keep();
    Ok(Restart)
}

impl Restart {
    pub fn launch(self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_install_and_portable_copy_require_distinct_evidence() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let installed = root.path().join("Custom Path");
        let portable = root.path().join("Portable");
        for dir in [&installed, &portable] {
            fs::create_dir(dir)?;
            fs::write(dir.join("statwisp.exe"), [])?;
            fs::write(dir.join("LICENSE"), [])?;
        }
        let exe = installed.join("statwisp.exe");
        let setup = |inno| package_for(&exe, Some(&installed), inno);
        assert_eq!(setup(None), None);
        fs::write(installed.join("unins000.exe"), [])?;
        assert_eq!(setup(None), None);
        assert_eq!(setup(Some(&installed)), Some(SETUP));
        assert_eq!(setup(Some(&portable)), None);
        fs::write(installed.join("Uninstall StatWisp.exe"), [])?;
        assert_eq!(setup(None), Some(SETUP));
        assert_eq!(setup(Some(&portable)), None);
        assert_eq!(package_for(&exe, None, None), None);
        assert_eq!(package_for(&exe, Some(&portable), None), None);
        fs::write(portable.join("statwisp.portable"), [])?;
        let copy = portable.join("statwisp.exe");
        assert_eq!(package_for(&copy, Some(&installed), None), Some(PORTABLE));
        assert_eq!(package_for(&copy, None, None), Some(PORTABLE));
        assert_eq!(package_for(&copy, Some(&portable), None), None);
        fs::write(portable.join("unins000.exe"), [])?;
        assert_eq!(package_for(&copy, None, None), None);
        Ok(())
    }
}
