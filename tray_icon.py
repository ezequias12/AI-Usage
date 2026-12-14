"""Tray icon images: the app icon with a status badge (budget state at a glance).

ok    green dot      both providers under the warning threshold
warn  amber dot      a provider passed a warning threshold (e.g. 80%)
over  red dot + "!"  a provider reached its daily budget
stale grey dot       loading, or the last refresh failed
"""

from __future__ import annotations

from functools import lru_cache
from pathlib import Path

from PIL import Image, ImageDraw

ICON_PATH = Path(__file__).resolve().parent / "app_icon.ico"
SIZE = 64

BADGE_COLORS = {
    "ok": (52, 211, 153),
    "warn": (251, 191, 36),
    "over": (248, 113, 113),
    "stale": (100, 116, 139),
}
OUTLINE = (11, 13, 18)


@lru_cache(maxsize=None)
def base_icon() -> Image.Image:
    with Image.open(ICON_PATH) as img:
        return img.convert("RGBA").resize((SIZE, SIZE), Image.LANCZOS)


@lru_cache(maxsize=None)
def icon_for(status: str) -> Image.Image:
    """The app icon with a badge in the bottom-right corner. Cached per status."""
    img = base_icon().copy()
    color = BADGE_COLORS.get(status, BADGE_COLORS["stale"])
    d = ImageDraw.Draw(img)
    # Badge: ~45% of the icon so it stays readable when Windows shrinks it to 16 px.
    r = int(SIZE * 0.23)
    cx, cy = SIZE - r - 1, SIZE - r - 1
    d.ellipse((cx - r - 3, cy - r - 3, cx + r + 3, cy + r + 3), fill=OUTLINE)
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=color)
    if status == "over":
        w = max(3, r // 3)
        d.rectangle((cx - w // 2, cy - r + 4, cx + w // 2, cy + r // 4), fill=OUTLINE)
        d.rectangle((cx - w // 2, cy + r // 2 - 1, cx + w // 2, cy + r // 2 + w - 1), fill=OUTLINE)
    return img
