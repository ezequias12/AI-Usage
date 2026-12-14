#!/usr/bin/env python3
"""Build AI-Usage-Telemetry.zip with source files only.

Excludes personal/generated artifacts: config.json, .scan_cache.json,
usage_snapshot.js, logs/, bench_runs/, *.lnk, .git/, __pycache__/.
Stdlib only. Run: python pack_portable.py
"""

from __future__ import annotations

import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "AI-Usage-Telemetry.zip"

INCLUDE = [
    "app.py",
    "autostart.py",
    "pricing.py",
    "tray.py",
    "tray_icon.py",
    "usage_server.py",
    "check_my_usage.py",
    "pack_portable.py",
    "dashboard.html",
    "config.example.json",
    "app_icon.ico",
    "instalar.bat",
    "adaptar.bat",
    "empaquetar.bat",
    "run_my_usage.bat",
    "start_dashboard.bat",
    "LEEME-PORTABLE.md",
    "README.md",
    "CONCLUSIONES.md",
    "bench_suite.py",
]


def main() -> int:
    included: list[Path] = []
    with zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED) as zf:
        for name in INCLUDE:
            p = HERE / name
            if p.is_file():
                zf.write(p, f"AI Usage Telemetry/{name}")
                included.append(p)
        tests = HERE / "tests"
        if tests.is_dir():
            for p in sorted(tests.rglob("*.py")):
                if "__pycache__" not in p.parts:
                    zf.write(p, f"AI Usage Telemetry/tests/{p.name}")
                    included.append(p)
    print(f"Wrote {OUT.name} with {len(included)} files ({OUT.stat().st_size/1024:.0f} KB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
