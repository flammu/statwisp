use super::{Package, command};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

pub(super) fn fetch(
    url: &str,
    path: &Path,
    limit: u64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u8),
) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Transfer cancelled",
        ));
    }
    #[cfg(unix)]
    let curl = "/usr/bin/curl";
    #[cfg(target_os = "windows")]
    let curl = super::platform::system("curl.exe")?;
    let mut child = command(curl)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--write-out",
            "%{http_code}",
            "--location",
            "--max-redirs",
            if url.starts_with("https://api.github.com/") {
                "0"
            } else {
                "5"
            },
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "10",
            "--max-time",
            if limit > 1024 * 1024 { "300" } else { "30" },
            "--user-agent",
            "StatWisp",
            "--max-filesize",
            &limit.to_string(),
            "--output",
        ])
        .arg(path)
        .arg(url)
        .stdout(Stdio::piped())
        .spawn()?;
    let mut previous = 0;
    loop {
        let size = fs::metadata(path).map_or(0, |m| m.len());
        if cancel.load(Ordering::Acquire) || size > limit {
            super::stop(&mut child);
            return Err(io::Error::other("Transfer cancelled or too large"));
        }
        if let Some(status) = super::poll(&mut child)? {
            let response = child.wait_with_output()?.stdout;
            if status.code() == Some(22) && response == b"404" {
                return Err(io::Error::new(io::ErrorKind::NotFound, "HTTP 404"));
            }
            if !status.success() || response != b"200" || fs::metadata(path)?.len() > limit {
                return Err(io::Error::other(format!(
                    "Transfer failed: {status}, HTTP {}",
                    String::from_utf8_lossy(&response)
                )));
            }
            return Ok(());
        }
        let percent = (size * 100 / limit) as u8;
        if percent > previous {
            progress(percent);
            previous = percent;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub(super) fn digest(path: &Path) -> io::Result<(u64, [u8; 32])> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 32768];
    let mut total = 0;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hash.update(&buffer[..n]);
    }
    Ok((total, hash.finalize().into()))
}

pub(super) fn verify(path: &Path, package: &Package) -> io::Result<()> {
    if digest(path)? != (package.size, super::decode_hex(&package.sha256)?) {
        return Err(io::Error::other("Package integrity check failed"));
    }
    Ok(())
}
