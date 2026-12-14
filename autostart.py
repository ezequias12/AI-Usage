"""Start AI Usage (tray mode) when Windows starts, via the per-user Run key.

Uses HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run, so no admin rights are needed.
On non-Windows systems autostart is reported as unavailable.
"""

from __future__ import annotations

import sys
from pathlib import Path

try:
    import winreg
except ImportError:  # not Windows
    winreg = None  # type: ignore[assignment]

RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
VALUE_NAME = "AIUsageTelemetry"
TRAY_SCRIPT = Path(__file__).resolve().parent / "tray.py"


def available() -> bool:
    return winreg is not None


def command() -> str:
    """pythonw (no console window) running tray.py from this folder."""
    exe = Path(sys.executable)
    pyw = exe.with_name("pythonw.exe")
    return f'"{pyw if pyw.exists() else exe}" "{TRAY_SCRIPT}"'


def is_enabled() -> bool:
    if winreg is None:
        return False
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as key:
            value, _ = winreg.QueryValueEx(key, VALUE_NAME)
    except OSError:
        return False
    # Only report "on" if the entry points at this copy of the app.
    return str(TRAY_SCRIPT).lower() in str(value).lower()


def set_enabled(enabled: bool) -> bool:
    if winreg is None:
        raise OSError("autostart is only supported on Windows")
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
        if enabled:
            winreg.SetValueEx(key, VALUE_NAME, 0, winreg.REG_SZ, command())
        else:
            try:
                winreg.DeleteValue(key, VALUE_NAME)
            except FileNotFoundError:
                pass
    return is_enabled()
