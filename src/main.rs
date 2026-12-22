#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod desktop;
mod files;
mod icon;
mod instance;
mod lang;
mod model;
mod monitor;
mod popup;
mod pricing;
mod report;
mod scanner;
mod settings;
mod snapshot;
mod startup;
#[cfg(test)]
mod tests;
mod tray;
mod update;
mod view;
mod worker;

use chrono::Local;
use lang::t;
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
    // A broken file is reported by whoever needs it. Here it only picks the language.
    lang::set(Settings::load(&config).unwrap_or_default().language);
    let args: Vec<_> = env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    if args.len() > 1 {
        return Err(t(
            "Usá una sola opción. Probá --help.",
            "Expected a single option. Use --help.",
        )
        .into());
    }
    match mode {
        "--help" | "-h" => println!(
            "{}",
            t(
                "ai-usage.exe [--tray | --compact | --once | --build-html]\n  --tray        Inicia sin abrir el panel\n  --compact     Abre la vista compacta\n  --once        Imprime el informe JSON de 14 días\n  --build-html  Guarda usage-snapshot.html junto al programa",
                "ai-usage.exe [--tray | --compact | --once | --build-html]\n  --tray        Start without a dashboard\n  --compact     Open the compact view\n  --once        Print the 14-day JSON report\n  --build-html  Write usage-snapshot.html beside the app",
            )
        ),
        "--once" | "--build-html" => {
            let export = mode == "--build-html";
            let settings = Settings::load(&config)?;
            let days = if export { 30 } else { 14 };
            let range = report::Range::new(Local::now(), days, None, settings.only())?;
            let events = index.scan(range.scan_start, range.end, range.filter)?;
            let data = range.usage(&events, &settings);
            if export {
                settings::atomic_write(
                    &dir.join("usage-snapshot.html"),
                    snapshot(&data, settings.theme).as_bytes(),
                )?;
            } else {
                println!("{}", serde_json::to_string_pretty(&data)?);
            }
        }
        "" | "--tray" | "--compact" | update::RESTARTED => {
            let exe = env::current_exe()?;
            if desktop::run(config, index, mode)? {
                std::process::Command::new(exe)
                    .arg(update::RESTARTED)
                    .spawn()?;
            }
        }
        _ => {
            return Err(t(
                "Opción desconocida. Probá --help.",
                "Unknown option. Use --help.",
            )
            .into());
        }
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
