use std::{env, fs, io, path::Path};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "AIUsageTelemetry";

const NOTIFICATIONS: &str = r"Software\Classes\AppUserModelId\local.aiusage.telemetry";

/// Notifications need a registered app identity. Doing it here lets a copied
/// executable work without running the installer.
pub fn register_notifications() -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(NOTIFICATIONS)?;
    key.set_value("DisplayName", &"AI Usage")
}

fn command() -> io::Result<String> {
    Ok(format!("\"{}\" --tray", env::current_exe()?.display()))
}

fn current() -> io::Result<Option<String>> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN)?;
    match key.get_value(NAME) {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn enabled() -> bool {
    matches!((current(),command()),(Ok(Some(actual)),Ok(expected)) if actual.eq_ignore_ascii_case(&expected))
}

pub fn set(enabled: bool) -> io::Result<()> {
    let key =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE)?;
    let cmd = command()?;
    if enabled {
        key.set_value(NAME, &cmd)
    } else if current()?.is_some_and(|value| value.eq_ignore_ascii_case(&cmd)) {
        key.delete_value(NAME)
    } else {
        Ok(())
    }
}

/// Executable of a stored command, which is always quoted.
fn target(command: &str) -> Option<&Path> {
    command.strip_prefix('"')?.split('"').next().map(Path::new)
}

/// Startup is on by default. A missing configuration marks the first run, and
/// creating it first ensures that a later choice of the user is never undone.
/// An entry whose program is gone was left behind by a moved folder.
fn wanted(config: &Path, stored: Option<&str>) -> io::Result<bool> {
    let first = match fs::File::create_new(config) {
        Ok(mut file) => {
            io::Write::write_all(&mut file, b"{}\n")?;
            true
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
        Err(e) => return Err(e),
    };
    Ok(match stored {
        None => first,
        Some(command) => target(command).is_some_and(|exe| !exe.exists()),
    })
}

/// Returns whether startup was turned on for a new user.
pub fn prepare(config: &Path) -> io::Result<bool> {
    // Opened from inside a ZIP, the program runs from a folder that will vanish.
    if env::current_exe()?.starts_with(env::temp_dir()) {
        return Ok(false);
    }
    let stored = current()?;
    let enable = wanted(config, stored.as_deref())?;
    if enable {
        set(true)?;
    }
    Ok(enable && stored.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_is_on_for_new_users_and_respects_later_choices() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        let exe = dir.path().join("ai-usage.exe");
        let entry = format!("\"{}\" --tray", exe.display());
        assert!(wanted(&config, None).unwrap());
        // From now on the user decides.
        assert!(!wanted(&config, None).unwrap());
        assert_eq!(fs::read_to_string(&config).unwrap(), "{}\n");
        // The folder was moved.
        assert!(wanted(&config, Some(&entry)).unwrap());
        // Another copy already starts with Windows.
        fs::write(&exe, "").unwrap();
        fs::remove_file(&config).unwrap();
        assert!(!wanted(&config, Some(&entry)).unwrap());
    }
}
