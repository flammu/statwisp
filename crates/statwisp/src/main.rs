#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod desktop;
mod updater;

use std::{env, path::PathBuf, process::ExitCode};

const USAGE: &str = "Usage: statwisp [CONFIG | --help | --version | --update-source]";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let path = args.next();
    if args.next().is_some() {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    if path.as_deref().is_some_and(|p| p == "--update-source") {
        println!("{}", updater::REPOSITORY.unwrap_or("disabled"));
        return ExitCode::SUCCESS;
    }
    if path
        .as_deref()
        .is_some_and(|p| p == "--version" || p == "-V")
    {
        println!("StatWisp {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if path.as_deref().is_some_and(|p| p == "--help" || p == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match desktop::run(path.map(PathBuf::from)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("StatWisp: {error}");
            ExitCode::FAILURE
        }
    }
}
