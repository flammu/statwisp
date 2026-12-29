use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub struct Restart {
    pub(super) executable: PathBuf,
    pub(super) backup: Option<Backup>,
}

pub(super) struct Backup {
    dir: TempDir,
    target: PathBuf,
    candidate: (u64, u64),
}

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

impl Backup {
    fn check_target(&self) -> io::Result<()> {
        if identity(&self.target)? != self.candidate {
            return Err(io::Error::other("Installation changed during update"));
        }
        Ok(())
    }

    fn restore(self) -> io::Result<()> {
        let target = self.check_target();
        let dir = self.dir.keep();
        let previous = dir.join("previous");
        let failure =
            |error| io::Error::other(format!("Restore {} manually: {error}", previous.display()));
        match target {
            Ok(()) => {
                #[cfg(target_os = "macos")]
                fs::rename(&self.target, dir.join("failed")).map_err(failure)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(failure(error)),
        }
        fs::rename(&previous, &self.target).map_err(failure)?;
        if let Err(error) = fs::remove_dir_all(&dir) {
            eprintln!("Cannot remove {}: {error}", dir.display());
        }
        Ok(())
    }
}

pub(super) fn stage(target: &Path) -> io::Result<TempDir> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix(".statwisp-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(
            target
                .parent()
                .ok_or_else(|| io::Error::other("Missing install directory"))?,
        )
}

pub(super) fn swap(dir: TempDir, target: &Path, new: &Path, exe: &Path) -> io::Result<Restart> {
    let backup = Backup {
        dir,
        target: target.into(),
        candidate: identity(new)?,
    };
    let previous = backup.dir.path().join("previous");
    #[cfg(target_os = "linux")]
    {
        fs::hard_link(target, previous)?;
        fs::rename(new, target)?;
    }
    #[cfg(target_os = "macos")]
    {
        fs::rename(target, previous)?;
        if let Err(error) = fs::rename(new, target) {
            backup.restore()?;
            return Err(error);
        }
    }
    Ok(Restart {
        executable: exe.into(),
        backup: Some(backup),
    })
}

impl Restart {
    pub fn launch(mut self) -> io::Result<()> {
        let start = || {
            Command::new(&self.executable)
                .args(env::args_os().skip(1))
                .spawn()
        };
        let Some(backup) = self.backup.take() else {
            return start().map(drop);
        };
        let failure = match backup.check_target().and_then(|()| start()) {
            Err(error) => error,
            Ok(mut child) => {
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) if status.success() => return Ok(()),
                        Ok(Some(status)) => {
                            break io::Error::other(format!("Updated app exited with {status}"));
                        }
                        Ok(None) if Instant::now() >= deadline => return Ok(()),
                        Ok(None) => thread::sleep(Duration::from_millis(100)),
                        Err(error) => {
                            let path = backup.dir.keep().join("previous");
                            return Err(io::Error::other(format!(
                                "Cannot confirm startup, previous app retained at {}: {error}",
                                path.display()
                            )));
                        }
                    }
                }
            }
        };
        backup.restore()?;
        start()?;
        Err(io::Error::other(format!(
            "Restored previous app: {failure}"
        )))
    }
}

impl Drop for Restart {
    fn drop(&mut self) {
        // The desktop may close before the installer can deliver the restart event.
        if let Some(backup) = self.backup.take()
            && let Err(error) = backup.restore()
        {
            eprintln!("Update rollback failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn keep_clean_exit_and_restore_failed_or_interrupted_restarts() -> io::Result<()> {
        for exit in [None, Some(1), Some(0)] {
            let root = tempfile::tempdir()?;
            let target = root.path().join("statwisp");
            fs::copy("/usr/bin/true", &target)?;
            let old = fs::read(&target)?;
            let dir = stage(&target)?;
            let new = dir.path().join("candidate");
            let script = format!("#!/bin/sh\nexit {}\n", exit.unwrap_or_default());
            fs::write(&new, &script)?;
            fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
            let restart = swap(dir, &target, &new, &target)?;
            if let Some(status) = exit {
                assert_eq!(restart.launch().is_ok(), status == 0);
            } else {
                drop(restart);
            }
            assert_eq!(
                fs::read(&target)?,
                if exit == Some(0) {
                    script.into_bytes()
                } else {
                    old
                }
            );
        }
        Ok(())
    }
}
