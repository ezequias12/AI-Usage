#!/usr/bin/env python3
"""Start AI Usage in tray-only mode (window hidden until you click the icon).

Kept as an entry point for the "AI Usage Tray" shortcut; all logic lives in app.py.
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import app  # noqa: E402

if __name__ == "__main__":
    sys.exit(app.main(start_hidden=True))
