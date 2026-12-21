use std::{env, io};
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
