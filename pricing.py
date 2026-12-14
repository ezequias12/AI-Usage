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
import os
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

PROVIDERS = ("antigravity", "claude")
PROVIDER_NAMES = {"antigravity": "AGY", "claude": "Claude"}
MAX_BUDGET_USD = 100_000.0

DEFAULT_SETTINGS = {
    # Daily reference budget per provider, in USD. Editable from the dashboard.
    "budgets": {"antigravity": 4.50, "claude": 4.50},
    # Tray notifications fire once per day per provider when spend crosses each fraction.
    "alert_thresholds": [0.8, 1.0],
}


def _valid_budget(value) -> float | None:
    try:
        v = float(value)
    except (TypeError, ValueError):
        return None
    return v if 0 < v <= MAX_BUDGET_USD else None


def _read_config() -> dict:
    try:
        raw = json.loads(CONFIG_FILE.read_text(encoding="utf-8"))
        return raw if isinstance(raw, dict) else {}
    except (OSError, ValueError):
        return {}


def load_settings() -> dict:
    user = _read_config()
    budgets = dict(DEFAULT_SETTINGS["budgets"])
    # Legacy single budget: apply it to every provider.
    legacy = _valid_budget(user.get("daily_budget_usd"))
    if legacy is not None:
        budgets = {p: legacy for p in PROVIDERS}
    if isinstance(user.get("budgets"), dict):
        for p in PROVIDERS:
            v = _valid_budget(user["budgets"].get(p))
            if v is not None:
                budgets[p] = v

    thresholds = DEFAULT_SETTINGS["alert_thresholds"]
    raw_t = user.get("alert_thresholds")
    if isinstance(raw_t, list):
        parsed = [float(t) for t in raw_t if isinstance(t, (int, float)) and 0 < t <= 10]
        if parsed:
            thresholds = sorted(set(parsed))

    return {
        "budgets": budgets,
        "daily_budget_usd": round(sum(budgets.values()), 2),
        "alert_thresholds": list(thresholds),
    }


def save_budgets(new_budgets: dict) -> dict:
    """Validate and persist per-provider budgets. Raises ValueError on bad input."""
    if not isinstance(new_budgets, dict) or not new_budgets:
        raise ValueError("budgets must be an object like {\"antigravity\": 4.5, \"claude\": 4.5}")
    unknown = set(new_budgets) - set(PROVIDERS)
    if unknown:
        raise ValueError(f"unknown provider(s): {sorted(unknown)}")
    clean = {}
    for p, v in new_budgets.items():
        b = _valid_budget(v)
        if b is None:
            raise ValueError(f"budget for {p} must be a number between 0 and {MAX_BUDGET_USD:,.0f}")
        clean[p] = round(b, 2)

    current = load_settings()
    user = _read_config()
    user.pop("daily_budget_usd", None)  # superseded by per-provider budgets
    user["budgets"] = {**current["budgets"], **clean}
    user.setdefault("alert_thresholds", current["alert_thresholds"])
    tmp = CONFIG_FILE.with_suffix(".tmp")
    tmp.write_text(json.dumps(user, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, CONFIG_FILE)
    return load_settings()


class BudgetAlerts:
    """Remembers which (provider, threshold) alerts fired today so each notifies once."""

    def __init__(self) -> None:
        self.day: date | None = None
        self.fired: set[tuple[str, float]] = set()

    def crossed(
        self,
        provider: str,
        spent_usd: float,
        budget: float,
        thresholds: list[float],
        today: date | None = None,
    ) -> list[float]:
        today = today or date.today()
        if today != self.day:
            self.day, self.fired = today, set()
        new = [t for t in sorted(thresholds) if (provider, t) not in self.fired and spent_usd >= budget * t]
        self.fired.update((provider, t) for t in new)
        return new


STATUS_ORDER = ("ok", "warn", "over")


def status_level(spent: float, budget: float, thresholds: list[float]) -> str:
    """'over' at or above the budget, 'warn' past any threshold below 1, else 'ok'."""
    if budget <= 0:
        return "ok"
    if spent >= budget:
        return "over"
    if any(0 < t < 1 and spent >= t * budget for t in thresholds):
        return "warn"
    return "ok"


def overall_status(spent: dict[str, float], budgets: dict[str, float], thresholds: list[float]) -> str:
    """Worst status across providers."""
    levels = [status_level(spent.get(p, 0.0), budgets.get(p, 0.0), thresholds) for p in PROVIDERS]
    return max(levels, key=STATUS_ORDER.index)


TOOLTIP_MAX = 127  # Windows NOTIFYICONDATAW.szTip is 128 UTF-16 units including the terminator


def tray_tooltip(
    spent: dict[str, float],
    budgets: dict[str, float],
    updated_at: str = "",
    stale: bool = False,
) -> str:
    """Hover text for the tray icon, e.g.

    Today ~ $5.15 · 16:02
    AGY $0.00 / $4.50 · 0%
    Claude $5.15 / $4.50 · 114%
    """
    total = sum(spent.get(p, 0.0) for p in PROVIDERS)
    if stale:
        head = f"Not updated · last read {updated_at}" if updated_at else "Not updated"
    else:
        head = f"Today ~ ${total:.2f}" + (f" · {updated_at}" if updated_at else "")
    lines = [head]
    for p in PROVIDERS:
        s_, b = spent.get(p, 0.0), budgets.get(p) or 0.0
        pct = f" · {s_ / b:.0%}" if b > 0 else ""
        lines.append(f"{PROVIDER_NAMES[p]} ${s_:.2f} / ${b:.2f}{pct}")
    return "\n".join(lines)[:TOOLTIP_MAX]
