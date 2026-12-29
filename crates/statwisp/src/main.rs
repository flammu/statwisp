#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod desktop;
mod updater;

use std::{env, path::PathBuf, process::ExitCode, sync::atomic::AtomicBool};
use updater::Check;

const USAGE: &str = "Usage: statwisp [CONFIG | --help | --version | --update-source | \
                     --update-public-key | --check-updates]";

fn check_updates() -> Result<(), String> {
    match updater::check(&AtomicBool::new(false))
        .map_err(|e| format!("Update check failed: {e}"))?
    {
        Check::Current => println!("StatWisp is up to date."),
        Check::NoStableRelease => println!("No stable release is available yet."),
        Check::Available(update) => {
            let method = if update.size().is_some() {
                "signed manifest verified"
            } else {
                "manual download"
            };
            println!("StatWisp {} available ({method})", update.version);
        }
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let path = args.next();
    if args.next().is_some() {
        return Err(USAGE.to_owned());
    }
    match path.as_ref().and_then(|p| p.to_str()) {
        Some("--check-updates") => return check_updates(),
        Some("--update-source") => println!("{}", updater::REPOSITORY.unwrap_or("disabled")),
        Some("--update-public-key") => println!("{}", updater::PUBLIC_KEY.unwrap_or("disabled")),
        Some("--version" | "-V") => println!("StatWisp {}", updater::CURRENT),
        Some("--help" | "-h") => println!("{USAGE}"),
        _ => return desktop::run(path.map(PathBuf::from)),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("StatWisp: {error}");
            ExitCode::FAILURE
        }
    }
}
