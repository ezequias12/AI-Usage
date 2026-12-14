"""Single source of truth for reference USD pricing and user settings.

Rates are USD per 1M tokens. First matching needle wins, so list the most
specific model names first.

Claude rates: Anthropic first-party API pricing (checked 2026-12-14).
  Cache writes: 1.25x input for the 5-minute TTL, 2x input for the 1-hour TTL.
  Cache reads vary per model.
Antigravity (Gemini) rates: Artificial Analysis reference pricing (see CONCLUSIONES.md).
"""

from __future__ import annotations

import json
from datetime import date
from pathlib import Path
from typing import NamedTuple

HERE = Path(__file__).resolve().parent
CONFIG_FILE = HERE / "config.json"


class Rates(NamedTuple):
    input: float
    cache_write_5m: float
    cache_write_1h: float
    cache_read: float
    output: float


def _claude(inp: float, cache_read: float, out: float) -> Rates:
    return Rates(inp, inp * 1.25, inp * 2.0, cache_read, out)


CLAUDE_RATES: list[tuple[str, Rates]] = [
    ("fable-5-2", _claude(8.00, 0.20, 40.00)),
    ("mythos-5-2", _claude(8.00, 0.20, 40.00)),
    ("fable-5-1", _claude(10.00, 0.25, 50.00)),
    ("mythos-5-1", _claude(10.00, 0.25, 50.00)),
    ("fable", _claude(10.00, 1.00, 50.00)),
    ("mythos", _claude(10.00, 1.00, 50.00)),
    ("opus-5-5", _claude(4.00, 0.20, 20.00)),
    ("opus", _claude(5.00, 0.50, 25.00)),  # Opus 5 / 4.8 / 4.7 / 4.6
    ("sonnet-5-5", _claude(2.00, 0.10, 10.00)),
    ("sonnet-5", _claude(2.00, 0.20, 10.00)),
    ("sonnet", _claude(3.00, 0.30, 15.00)),  # Sonnet 4.6
    ("haiku-5-5", _claude(0.10, 0.01, 0.50)),
    ("haiku", _claude(1.00, 0.10, 5.00)),  # Haiku 4.5
]
CLAUDE_DEFAULT = _claude(4.00, 0.20, 20.00)

# Claude Haiku 5.5 bills prompts over 100K tokens at 5x ($0.50 / $2.50).
LONG_PROMPT_RULES: list[tuple[str, int, float]] = [
    ("haiku-5-5", 100_000, 5.0),
]


def _agy(inp: float, cache_read: float, out: float) -> Rates:
    return Rates(inp, 0.0, 0.0, cache_read, out)


AGY_RATES: list[tuple[str, Rates]] = [
    ("hydrogen", _agy(1.50, 0.075, 7.50)),
    ("flash", _agy(0.75, 0.075, 3.75)),
    ("lite", _agy(0.10, 0.01, 0.40)),
    ("neon", _agy(3.00, 0.15, 15.00)),
    ("carbon", _agy(3.00, 0.15, 15.00)),
]
AGY_DEFAULT = _agy(3.00, 0.15, 15.00)


def rates_for(source: str, model: str) -> Rates:
    m_low = (model or "").lower()
    table, default = (AGY_RATES, AGY_DEFAULT) if source == "antigravity" else (CLAUDE_RATES, CLAUDE_DEFAULT)
    for needle, rates in table:
        if needle in m_low:
            return rates
    return default


def estimate_usd(
    source: str,
    model: str,
    in_tok: int = 0,
    cache_write_5m_tok: int = 0,
    cache_write_1h_tok: int = 0,
    cache_read_tok: int = 0,
    out_tok: int = 0,
) -> float:
    r = rates_for(source, model)
    mult = 1.0
    if source != "antigravity":
        prompt = in_tok + cache_write_5m_tok + cache_write_1h_tok + cache_read_tok
        m_low = (model or "").lower()
        for needle, threshold, factor in LONG_PROMPT_RULES:
            if needle in m_low and prompt > threshold:
                mult = factor
                break
    return mult * (
        in_tok * r.input
        + cache_write_5m_tok * r.cache_write_5m
        + cache_write_1h_tok * r.cache_write_1h
        + cache_read_tok * r.cache_read
        + out_tok * r.output
    ) / 1_000_000.0


# --- User settings (config.json next to this file) -------------------------

DEFAULT_SETTINGS = {
    "daily_budget_usd": 4.50,
    # Tray notifications fire once per day when today's total crosses each fraction.
    "alert_thresholds": [0.8, 1.0],
}


def load_settings() -> dict:
    settings = dict(DEFAULT_SETTINGS)
    try:
        user = json.loads(CONFIG_FILE.read_text(encoding="utf-8"))
        if isinstance(user, dict):
            settings.update({k: v for k, v in user.items() if k in DEFAULT_SETTINGS})
    except (OSError, ValueError):
        pass
    try:
        settings["daily_budget_usd"] = max(0.01, float(settings["daily_budget_usd"]))
    except (TypeError, ValueError):
        settings["daily_budget_usd"] = DEFAULT_SETTINGS["daily_budget_usd"]
    return settings


class BudgetAlerts:
    """Remembers which budget thresholds already fired today so each notifies once."""

    def __init__(self) -> None:
        self.day: date | None = None
        self.fired: set[float] = set()

    def crossed(self, total_usd: float, budget: float, thresholds: list[float], today: date | None = None) -> list[float]:
        today = today or date.today()
        if today != self.day:
            self.day, self.fired = today, set()
        new = [t for t in sorted(thresholds) if t not in self.fired and total_usd >= budget * t]
        self.fired.update(new)
        return new
