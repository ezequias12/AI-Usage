#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod desktop;
mod files;
mod instance;
mod model;
mod monitor;
mod pricing;
mod report;
mod scanner;
mod settings;
mod snapshot;
mod startup;
#[cfg(test)]
mod tests;
mod tray;
mod view;
mod worker;

use chrono::Local;
use scanner::Index;
use settings::Settings;
use snapshot::snapshot;
use std::{env, path::PathBuf, process::ExitCode};

fn app_dir() -> std::io::Result<PathBuf> {
    let mut dir = env::current_exe()?;
    dir.pop();
    // Cargo runs in target/{debug,release}. Portable builds keep the config
    // beside the executable, independently of the shortcut working directory.
    if (dir.ends_with("release") || dir.ends_with("debug"))
        && let Some(target) = dir.parent().and_then(|parent| {
            if parent.ends_with("x86_64-pc-windows-gnu")
                || parent.ends_with("x86_64-pc-windows-msvc")
            {
                parent.parent()
            } else {
                Some(parent)
            }
        })
        && target.ends_with("target")
        && let Some(root) = target.parent()
        && root.join("Cargo.toml").is_file()
    {
        return Ok(root.to_owned());
    }
    Ok(dir)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let dir = app_dir()?;
    let config = dir.join("config.json");
    let home = env::home_dir().ok_or("Missing user home directory")?;
    let mut index = Index::new(&home);
    let args: Vec<_> = env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    if args.len() > 1 {
        return Err("Expected a single option. Use --help.".into());
    }
    match mode {
        "--help" | "-h" => println!(
            "ai-usage.exe [--tray | --compact | --once | --build-html]\n  --tray        Start without a dashboard\n  --compact     Open the compact view\n  --once        Print the 14-day JSON report\n  --build-html  Write usage-snapshot.html beside the app"
        ),
        "--once" | "--build-html" => {
            let export = mode == "--build-html";
            let range = report::Range::new(Local::now(), if export { 30 } else { 14 }, None, None)?;
            let events = index.scan(range.scan_start, range.end, None)?;
            let data = range.usage(&events, &Settings::load(&config)?);
            if export {
                settings::atomic_write(
                    &dir.join("usage-snapshot.html"),
                    snapshot(&data).as_bytes(),
                )?;
            } else {
                println!("{}", serde_json::to_string_pretty(&data)?);
            }
        }
        "" | "--tray" | "--compact" => {
            desktop::run(config, index, mode == "--tray", mode == "--compact")?
        }
        _ => return Err("Unknown option. Use --help.".into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("AI Usage: {e}");
            ExitCode::FAILURE
        }
    }
}
