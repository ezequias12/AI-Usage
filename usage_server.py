#!/usr/bin/env python3
"""Local HTTP server & aggregator for Antigravity + Claude Code usage dashboard.

Reads local JSONL transcripts directly from:
  - Antigravity: %USERPROFILE%\\.gemini\\antigravity\\brain\\*\\.system_generated\\logs\\transcript.jsonl
  - Claude:      %USERPROFILE%\\.claude\\projects\\**\\*.jsonl

Zero external dependencies (Python 3 stdlib only).
"""

from __future__ import annotations

import argparse
import calendar
import glob
import json
import os
import sys
import threading
import urllib.parse
import webbrowser
from collections import defaultdict
from datetime import date, datetime, timedelta, timezone
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import autostart  # noqa: E402
from pricing import PROVIDERS, estimate_usd, load_settings, save_budgets  # noqa: E402

DASHBOARD_HTML = HERE / "dashboard.html"
SCAN_CACHE_FILE = HERE / ".scan_cache.json"
SNAPSHOT_JS = HERE / "usage_snapshot.js"
# Bump when the cached event shape or pricing changes, so stale entries get rescanned.
CACHE_VERSION = 2

VALID_SOURCES = ("all", "antigravity", "claude")
MAX_DAYS = 90
# Antigravity logs only keep the thinking text, not a token count: ~4 chars per token.
CHARS_PER_TOKEN_ESTIMATE = 4


def parse_utc_to_local(ts_raw: str) -> datetime | None:
    if not ts_raw:
        return None
    try:
        dt = datetime.fromisoformat(ts_raw.replace("Z", "+00:00"))
        if dt.tzinfo is None:
            dt = dt.replace(tzinfo=timezone.utc)
        return dt.astimezone()
    except ValueError:
        return None


# --- Scan cache ---------------------------------------------------------------


class ScanCache:
    """Per-file parsed events keyed by path, invalidated by mtime+size signature.

    Only written to disk when something changed, and entries for files that no
    longer exist are pruned. Not thread-safe by itself: callers hold _SCAN_LOCK.
    """

    def __init__(self, path: Path) -> None:
        self.path = path
        self.files: dict[str, dict[str, Any]] = {}
        self.dirty = False
        self._load()

    def _load(self) -> None:
        try:
            raw = json.loads(self.path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return
        if isinstance(raw, dict) and raw.get("version") == CACHE_VERSION and isinstance(raw.get("files"), dict):
            self.files = raw["files"]
        else:
            # Old format or another version: start fresh and overwrite on next save.
            self.dirty = True

    def get(self, filepath: str, sig: str) -> list[dict[str, Any]] | None:
        entry = self.files.get(filepath)
        if entry and entry.get("sig") == sig:
            return entry["events"]
        return None

    def put(self, filepath: str, sig: str, events: list[dict[str, Any]]) -> None:
        self.files[filepath] = {"sig": sig, "events": events}
        self.dirty = True

    def prune_missing(self) -> None:
        for fp in [fp for fp in self.files if not os.path.exists(fp)]:
            del self.files[fp]
            self.dirty = True

    def save_if_dirty(self) -> None:
        if not self.dirty:
            return
        tmp = self.path.with_suffix(".tmp")
        try:
            tmp.write_text(json.dumps({"version": CACHE_VERSION, "files": self.files}), encoding="utf-8")
            os.replace(tmp, self.path)
            self.dirty = False
        except OSError:
            pass


_SCAN_LOCK = threading.Lock()
_CACHE: ScanCache | None = None


def _get_cache() -> ScanCache:
    global _CACHE
    if _CACHE is None:
        _CACHE = ScanCache(SCAN_CACHE_FILE)
    return _CACHE


def _hydrate(ev: dict[str, Any]) -> dict[str, Any]:
    out = dict(ev)
    out["dt"] = parse_utc_to_local(ev["ts"])
    return out


def _in_range(ev: dict[str, Any], start_iso: str, end_iso: str) -> bool:
    return start_iso <= ev["day"] <= end_iso


# --- Antigravity ------------------------------------------------------------------


def _parse_antigravity_file(filepath: str) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = []
    conv_id = Path(filepath).parents[2].name
    with open(filepath, "r", encoding="utf-8", errors="ignore") as fh:
        for line in fh:
            if "PLANNER_RESPONSE" not in line:
                continue
            try:
                rec = json.loads(line)
            except json.JSONDecodeError:
                continue
            if rec.get("type") != "PLANNER_RESPONSE":
                continue

            ts_raw = rec.get("created_at", "")
            local_dt = parse_utc_to_local(ts_raw)
            if local_dt is None:
                continue

            in_tok = int(rec.get("input_tokens") or 0)
            cache_read = int(rec.get("cache_read_tokens") or 0)
            out_tok = int(rec.get("output_tokens") or 0)
            thinking = rec.get("thinking") or ""
            think_est = len(thinking) // CHARS_PER_TOKEN_ESTIMATE if isinstance(thinking, str) else 0
            model = rec.get("model") or "unspecified"

            events.append({
                "source": "antigravity",
                "day": local_dt.date().isoformat(),
                "ts": ts_raw,
                "conv_id": conv_id,
                "conv_label": conv_id[:8],
                "model": model,
                "in_tok": in_tok,
                "cache_write_tok": 0,
                "cache_read_tok": cache_read,
                "out_tok": out_tok,
                "think_tok": think_est,
                "usd": estimate_usd("antigravity", model, in_tok=in_tok, cache_read_tok=cache_read, out_tok=out_tok),
            })
    return events


def scan_antigravity(
    brain_dir: Path,
    cutoff_epoch: float,
    start_date: date,
    end_date: date,
    cache: ScanCache | None = None,
) -> list[dict[str, Any]]:
    if not brain_dir.exists():
        return []
    start_iso, end_iso = start_date.isoformat(), end_date.isoformat()
    events: list[dict[str, Any]] = []
    pattern = str(brain_dir / "*" / ".system_generated" / "logs" / "transcript.jsonl")
    for filepath in glob.glob(pattern):
        try:
            st = os.stat(filepath)
        except OSError:
            continue
        if st.st_mtime < cutoff_epoch:
            continue
        sig = f"{st.st_mtime_ns}:{st.st_size}"
        file_events = cache.get(filepath, sig) if cache else None
        if file_events is None:
            try:
                file_events = _parse_antigravity_file(filepath)
            except OSError:
                continue
            if cache:
                cache.put(filepath, sig, file_events)
        events.extend(_hydrate(e) for e in file_events if _in_range(e, start_iso, end_iso))
    return events


# --- Claude -----------------------------------------------------------------------


def _claude_project_dir(filepath: Path) -> str:
    # Subagent logs live in <project>/<session>/subagents/agent-*.jsonl
    if filepath.parent.name == "subagents" and len(filepath.parents) >= 3:
        return filepath.parents[2].name
    return filepath.parent.name


def _parse_claude_file(filepath: Path) -> list[dict[str, Any]]:
    """Parse one Claude Code JSONL, keeping the last row per requestId (streamed chunks)."""
    dedup: dict[str, dict[str, Any]] = {}
    fallback_idx = 0
    proj_name = _claude_project_dir(filepath)
    short_proj = proj_name.split("-")[-1] if "-" in proj_name else proj_name
    with open(filepath, "r", encoding="utf-8", errors="ignore") as fh:
        for line in fh:
            if '"assistant"' not in line or '"usage"' not in line:
                continue
            try:
                rec = json.loads(line)
            except json.JSONDecodeError:
                continue
            if rec.get("type") != "assistant":
                continue

            msg = rec.get("message") or {}
            usage = msg.get("usage") or {}
            if not usage:
                continue

            ts_raw = rec.get("timestamp", "")
            local_dt = parse_utc_to_local(ts_raw)
            if local_dt is None:
                continue

            model = msg.get("model") or rec.get("requestedModel") or "claude-unspecified"
            effort = rec.get("effort") or rec.get("perTurnEffort") or ""
            display_model = f"{model} ({effort})" if effort else model

            in_tok = int(usage.get("input_tokens") or 0)
            cache_write = int(usage.get("cache_creation_input_tokens") or 0)
            cc = usage.get("cache_creation") or {}
            cw_1h = int(cc.get("ephemeral_1h_input_tokens") or 0)
            # Anything not reported as 1h is billed at the 5-minute write rate.
            cw_5m = max(0, cache_write - cw_1h)
            cache_read = int(usage.get("cache_read_input_tokens") or 0)
            out_tok = int(usage.get("output_tokens") or 0)
            out_details = usage.get("output_tokens_details") or {}
            think_tok = int(out_details.get("thinking_tokens") or 0)

            req_id = rec.get("requestId") or msg.get("id") or ""
            if req_id:
                key = req_id
            else:
                fallback_idx += 1
                key = f"_row_{fallback_idx}"

            session_id = rec.get("sessionId") or filepath.stem
            dedup[key] = {
                "source": "claude",
                "day": local_dt.date().isoformat(),
                "ts": ts_raw,
                "req_id": req_id,
                "conv_id": session_id,
                "conv_label": f"{short_proj}:{session_id[:6]}",
                "model": display_model,
                "in_tok": in_tok,
                "cache_write_tok": cache_write,
                "cache_read_tok": cache_read,
                "out_tok": out_tok,
                "think_tok": think_tok,
                "usd": estimate_usd(
                    "claude", model,
                    in_tok=in_tok, cache_write_5m_tok=cw_5m, cache_write_1h_tok=cw_1h,
                    cache_read_tok=cache_read, out_tok=out_tok,
                ),
            }
    return list(dedup.values())


def scan_claude(
    claude_dir: Path,
    cutoff_epoch: float,
    start_date: date,
    end_date: date,
    cache: ScanCache | None = None,
) -> list[dict[str, Any]]:
    """Scan Claude Code JSONL logs.

    The same requestId can show up in several files (resumed sessions copy history),
    so events are deduplicated by requestId across all files, not per file.
    """
    if not claude_dir.exists():
        return []
    start_iso, end_iso = start_date.isoformat(), end_date.isoformat()
    events: list[dict[str, Any]] = []
    seen_req: set[str] = set()

    for filepath in sorted(claude_dir.rglob("*.jsonl")):
        try:
            st = filepath.stat()
        except OSError:
            continue
        if st.st_mtime < cutoff_epoch:
            continue
        fpath_str = str(filepath)
        sig = f"{st.st_mtime_ns}:{st.st_size}"
        file_events = cache.get(fpath_str, sig) if cache else None
        if file_events is None:
            try:
                file_events = _parse_claude_file(filepath)
            except OSError:
                continue
            if cache:
                cache.put(fpath_str, sig, file_events)

        for ev in file_events:
            req_id = ev.get("req_id")
            if req_id:
                if req_id in seen_req:
                    continue
                seen_req.add(req_id)
            if _in_range(ev, start_iso, end_iso):
                events.append(_hydrate(ev))

    return events


# --- Aggregation ------------------------------------------------------------------


def collect_events(
    source_filter: str,
    start_day: date,
    end_day: date,
    cutoff_epoch: float,
    brain_dir: Path | None = None,
    claude_dir: Path | None = None,
) -> list[dict[str, Any]]:
    brain_dir = brain_dir or Path.home() / ".gemini" / "antigravity" / "brain"
    claude_dir = claude_dir or Path.home() / ".claude" / "projects"
    events: list[dict[str, Any]] = []
    # The tray poller and HTTP threads share the cache: serialize scan + save.
    with _SCAN_LOCK:
        cache = _get_cache()
        if source_filter in ("all", "antigravity"):
            events.extend(scan_antigravity(brain_dir, cutoff_epoch, start_day, end_day, cache))
        if source_filter in ("all", "claude"):
            events.extend(scan_claude(claude_dir, cutoff_epoch, start_day, end_day, cache))
        cache.prune_missing()
        cache.save_if_dirty()
    return events


def month_summary(
    events: list[dict[str, Any]],
    target_day: date,
    today: date,
    daily_budgets: dict[str, float],
) -> dict[str, Any]:
    """Month-to-date spend, monthly budget (daily x days in month) and a linear projection."""
    first = target_day.replace(day=1)
    days_in_month = calendar.monthrange(first.year, first.month)[1]
    if (first.year, first.month) == (today.year, today.month):
        days_elapsed = today.day
    elif first < today:
        days_elapsed = days_in_month
    else:
        days_elapsed = 0
    prefix = first.isoformat()[:7]

    spent = {p: 0.0 for p in PROVIDERS}
    for ev in events:
        if ev["day"].startswith(prefix):
            spent[ev["source"]] += ev["usd"]
    budgets = {p: daily_budgets[p] * days_in_month for p in PROVIDERS}
    projected = {p: (spent[p] / days_elapsed * days_in_month) if days_elapsed else 0.0 for p in PROVIDERS}
    for d in (spent, budgets, projected):
        d["total"] = sum(d[p] for p in PROVIDERS)
    rnd = lambda d: {k: round(v, 2) for k, v in d.items()}  # noqa: E731
    return {
        "month": prefix,
        "days_elapsed": days_elapsed,
        "days_in_month": days_in_month,
        "spent": rnd(spent),
        "budgets": rnd(budgets),
        "projected": rnd(projected),
    }


def build_usage_payload(
    days: int = 14,
    source_filter: str = "all",
    target_date_str: str | None = None,
) -> dict[str, Any]:
    if source_filter not in VALID_SOURCES:
        source_filter = "all"
    now_local = datetime.now().astimezone()
    target_day = now_local.date()
    if target_date_str:
        try:
            target_day = date.fromisoformat(target_date_str)
        except ValueError:
            pass

    days = max(1, min(days, MAX_DAYS))
    # Ensure window covers both target_day and recent trend
    end_day = max(target_day, now_local.date())
    start_day = end_day - timedelta(days=days - 1)
    if target_day < start_day:
        start_day = target_day

    # Also scan the whole calendar month of the target day, for the monthly panel.
    month_first = target_day.replace(day=1)
    scan_start = min(start_day, month_first)
    cutoff_epoch = (
        datetime.combine(scan_start, datetime.min.time(), tzinfo=now_local.tzinfo)
        - timedelta(days=1)
    ).timestamp()

    all_events = collect_events(source_filter, scan_start, end_day, cutoff_epoch)
    start_iso, end_iso = start_day.isoformat(), end_day.isoformat()

    def empty_bucket() -> dict[str, Any]:
        return {
            "calls": 0,
            "in_tok": 0,
            "cache_write_tok": 0,
            "cache_read_tok": 0,
            "out_tok": 0,
            "think_tok": 0,
            "usd": 0.0,
            "convs": set(),
        }

    def add(bucket: dict[str, Any], ev: dict[str, Any]) -> None:
        bucket["calls"] += 1
        bucket["in_tok"] += ev["in_tok"]
        bucket["cache_write_tok"] += ev["cache_write_tok"]
        bucket["cache_read_tok"] += ev["cache_read_tok"]
        bucket["out_tok"] += ev["out_tok"]
        bucket["think_tok"] += ev["think_tok"]
        bucket["usd"] += ev["usd"]

    by_day_all: dict[str, dict[str, Any]] = defaultdict(empty_bucket)
    by_day_src: dict[str, dict[str, dict[str, Any]]] = defaultdict(
        lambda: {"antigravity": empty_bucket(), "claude": empty_bucket()}
    )
    by_model_target: dict[tuple[str, str], dict[str, Any]] = defaultdict(empty_bucket)
    by_conv_target: dict[tuple[str, str], dict[str, Any]] = defaultdict(
        lambda: {**empty_bucket(), "conv_label": "", "last_dt": None, "models": set()}
    )

    target_iso = target_day.isoformat()
    source_totals_period = {"antigravity": empty_bucket(), "claude": empty_bucket()}
    source_totals_target = {"antigravity": empty_bucket(), "claude": empty_bucket()}

    for ev in all_events:
        d = ev["day"]
        src = ev["source"]
        if not start_iso <= d <= end_iso:
            continue  # month-only event, counted by month_summary()
        for bucket in (by_day_all[d], by_day_src[d][src], source_totals_period[src]):
            add(bucket, ev)
            bucket["convs"].add(ev["conv_id"])

        if d == target_iso:
            for bucket in (
                source_totals_target[src],
                by_model_target[(src, ev["model"])],
                by_conv_target[(src, ev["conv_id"])],
            ):
                add(bucket, ev)

            source_totals_target[src]["convs"].add(ev["conv_id"])
            c_b = by_conv_target[(src, ev["conv_id"])]
            c_b["conv_label"] = ev["conv_label"]
            c_b["models"].add(ev["model"])
            if ev["dt"] and (c_b["last_dt"] is None or ev["dt"] > c_b["last_dt"]):
                c_b["last_dt"] = ev["dt"]

    def serialize_bucket(b: dict[str, Any]) -> dict[str, Any]:
        return {
            "calls": b["calls"],
            "conversations": len(b.get("convs", ())),
            "input_tokens": b["in_tok"],
            "cache_write_tokens": b["cache_write_tok"],
            "cache_read_tokens": b["cache_read_tok"],
            "output_tokens": b["out_tok"],
            "thinking_tokens": b["think_tok"],
            "est_usd": round(b["usd"], 2),
        }

    daily_trend: list[dict[str, Any]] = []
    cur = start_day
    while cur <= end_day:
        k = cur.isoformat()
        row = serialize_bucket(by_day_all[k])
        row["date"] = k
        row["antigravity_usd"] = round(by_day_src[k]["antigravity"]["usd"], 2)
        row["claude_usd"] = round(by_day_src[k]["claude"]["usd"], 2)
        row["antigravity_calls"] = by_day_src[k]["antigravity"]["calls"]
        row["claude_calls"] = by_day_src[k]["claude"]["calls"]
        daily_trend.append(row)
        cur += timedelta(days=1)

    target_row = next((r for r in daily_trend if r["date"] == target_iso), serialize_bucket(empty_bucket()))
    target_row["date"] = target_iso

    models_list = [
        {"source": src, "model": model, **serialize_bucket(b)}
        for (src, model), b in sorted(by_model_target.items(), key=lambda kv: kv[1]["usd"], reverse=True)
    ]

    convs_list = [
        {
            "source": src,
            "conversation_id": cid,
            "label": b["conv_label"],
            "models": sorted(b["models"]),
            "last_activity": b["last_dt"].strftime("%H:%M") if b["last_dt"] else "",
            **serialize_bucket(b),
        }
        for (src, cid), b in sorted(by_conv_target.items(), key=lambda kv: kv[1]["usd"], reverse=True)
    ][:15]

    period_totals = {
        "days": len(daily_trend),
        "calls": sum(r["calls"] for r in daily_trend),
        "input_tokens": sum(r["input_tokens"] for r in daily_trend),
        "cache_write_tokens": sum(r["cache_write_tokens"] for r in daily_trend),
        "cache_read_tokens": sum(r["cache_read_tokens"] for r in daily_trend),
        "output_tokens": sum(r["output_tokens"] for r in daily_trend),
        "thinking_tokens": sum(r["thinking_tokens"] for r in daily_trend),
        "est_usd": round(sum(r["est_usd"] for r in daily_trend), 2),
        "antigravity": serialize_bucket(source_totals_period["antigravity"]),
        "claude": serialize_bucket(source_totals_period["claude"]),
    }

    settings = load_settings()
    return {
        "generated_at": now_local.strftime("%Y-%m-%d %H:%M:%S"),
        "target_date": target_iso,
        "source_filter": source_filter,
        "daily_budget_usd": settings["daily_budget_usd"],
        "budgets": settings["budgets"],
        "alert_thresholds": settings["alert_thresholds"],
        "month": month_summary(all_events, target_day, now_local.date(), settings["budgets"]),
        "target_day": target_row,
        "target_sources": {
            "antigravity": serialize_bucket(source_totals_target["antigravity"]),
            "claude": serialize_bucket(source_totals_target["claude"]),
        },
        "by_model": models_list,
        "top_conversations": convs_list,
        "daily_trend": daily_trend,
        "period_totals": period_totals,
    }


# --- HTTP server ------------------------------------------------------------------


class UsageHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = False
    daemon_threads = True
    on_show = None

    def allowed_hosts(self) -> set[str]:
        host, port = self.server_address[:2]
        return {f"127.0.0.1:{port}", f"localhost:{port}", f"{host}:{port}"}


class UsageHandler(BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:
        # Keep console quiet unless error
        pass

    def _send(self, code: int, content_type: str, body: bytes) -> None:
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        # Deliberately no Access-Control-Allow-Origin: other websites must not read this data.
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _send_json(self, code: int, obj: Any) -> None:
        self._send(code, "application/json; charset=utf-8", json.dumps(obj).encode("utf-8"))

    def _is_trusted(self) -> bool:
        """Reject requests not addressed to us (DNS rebinding) or sent by other websites."""
        allowed = self.server.allowed_hosts()  # type: ignore[attr-defined]
        if (self.headers.get("Host") or "") not in allowed:
            return False
        origin = self.headers.get("Origin")
        if origin is not None and origin not in {f"http://{h}" for h in allowed}:
            return False
        site = self.headers.get("Sec-Fetch-Site")
        if site is not None and site not in ("same-origin", "none"):
            return False
        return True

    def do_GET(self) -> None:
        if not self._is_trusted():
            self._send(HTTPStatus.FORBIDDEN, "text/plain", b"Forbidden")
            return
        parsed = urllib.parse.urlparse(self.path)
        if parsed.path in ("/", "/index.html"):
            if not DASHBOARD_HTML.exists():
                self._send(HTTPStatus.NOT_FOUND, "text/plain", b"dashboard.html not found")
                return
            self._send(HTTPStatus.OK, "text/html; charset=utf-8", DASHBOARD_HTML.read_bytes())
            return

        if parsed.path == "/api/settings":
            self._send_json(HTTPStatus.OK, settings_view())
            return

        if parsed.path == "/api/usage":
            qs = urllib.parse.parse_qs(parsed.query)
            try:
                days = int(qs.get("days", ["14"])[0])
            except ValueError:
                self._send_json(HTTPStatus.BAD_REQUEST, {"error": "days must be an integer"})
                return
            source = qs.get("source", ["all"])[0]
            if source not in VALID_SOURCES:
                self._send_json(HTTPStatus.BAD_REQUEST, {"error": f"source must be one of {VALID_SOURCES}"})
                return
            target_date = qs.get("date", [None])[0]
            try:
                payload = build_usage_payload(days=days, source_filter=source, target_date_str=target_date)
            except Exception as exc:  # keep the server alive on unexpected log shapes
                self._send_json(HTTPStatus.INTERNAL_SERVER_ERROR, {"error": str(exc)})
                return
            self._send_json(HTTPStatus.OK, payload)
            return

        self._send(HTTPStatus.NOT_FOUND, "text/plain", b"Not Found")

    def _handle_save_settings(self) -> None:
        try:
            body = _read_json_body(self)
            if not isinstance(body, dict) or not ({"budgets", "autostart"} & body.keys()):
                raise ValueError('expected {"budgets": {...}} and/or {"autostart": true|false}')
            if "autostart" in body and not isinstance(body["autostart"], bool):
                raise ValueError("autostart must be true or false")
            if "budgets" in body:
                save_budgets(body["budgets"])
            if "autostart" in body:
                autostart.set_enabled(body["autostart"])
            settings = settings_view()
        except ValueError as exc:  # includes json.JSONDecodeError
            self._send_json(HTTPStatus.BAD_REQUEST, {"error": str(exc)})
            return
        except OSError as exc:
            self._send_json(HTTPStatus.INTERNAL_SERVER_ERROR, {"error": f"could not save config: {exc}"})
            return
        self._send_json(HTTPStatus.OK, settings)

    def do_POST(self) -> None:
        if not self._is_trusted():
            self._send(HTTPStatus.FORBIDDEN, "text/plain", b"Forbidden")
            return
        path = urllib.parse.urlparse(self.path).path
        if path == "/api/settings":
            self._handle_save_settings()
            return
        if path == "/api/show":
            cb = getattr(self.server, "on_show", None)
            if callable(cb):
                cb()
            self._send_json(HTTPStatus.OK, {"ok": True})
            return
        self._send(HTTPStatus.NOT_FOUND, "text/plain", b"Not Found")


def settings_view() -> dict[str, Any]:
    return {
        **load_settings(),
        "autostart": autostart.is_enabled(),
        "autostart_available": autostart.available(),
    }


def _read_json_body(handler: BaseHTTPRequestHandler, max_bytes: int = 4096) -> Any:
    # Requiring application/json also blocks plain HTML form posts from other sites.
    ctype = (handler.headers.get("Content-Type") or "").split(";")[0].strip().lower()
    if ctype != "application/json":
        raise ValueError("Content-Type must be application/json")
    try:
        length = int(handler.headers.get("Content-Length") or 0)
    except ValueError:
        raise ValueError("invalid Content-Length")
    if length <= 0 or length > max_bytes:
        raise ValueError(f"body must be 1..{max_bytes} bytes")
    return json.loads(handler.rfile.read(length).decode("utf-8"))


def build_static_html(open_browser: bool = True) -> None:
    """Write a 30-day snapshot to usage_snapshot.js so dashboard.html works offline (file://).

    The snapshot lives in its own git-ignored file so dashboard.html never carries usage data.
    """
    if not DASHBOARD_HTML.exists():
        return
    payload = build_usage_payload(days=30, source_filter="all")
    # Escape "</" so log-derived strings can't close a <script> tag.
    data_js = json.dumps(payload).replace("</", "<\\/")
    SNAPSHOT_JS.write_text(f"window.__EMBEDDED_USAGE__ = {data_js};\n", encoding="utf-8")
    if open_browser:
        webbrowser.open(DASHBOARD_HTML.as_uri())


def main() -> int:
    parser = argparse.ArgumentParser(description="Local Antigravity + Claude usage dashboard server")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--no-browser", action="store_true", help="Do not open browser automatically")
    parser.add_argument("--once", action="store_true", help="Print JSON summary once and exit")
    parser.add_argument("--build-html", action="store_true", help="Update dashboard.html snapshot and exit")
    args = parser.parse_args()

    if args.once:
        print(json.dumps(build_usage_payload(), indent=2))
        return 0

    if args.build_html:
        build_static_html(open_browser=not args.no_browser)
        return 0

    try:
        server = UsageHTTPServer((args.host, args.port), UsageHandler)
    except OSError as exc:
        print(f"Port {args.port} already in use ({exc}). Opening existing dashboard...")
        if not args.no_browser:
            webbrowser.open(f"http://{args.host}:{args.port}/")
        return 0
    url = f"http://{args.host}:{args.port}/"
    print(f"Usage Dashboard running at {url}  (Ctrl+C to stop)")
    if not args.no_browser:
        webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nStopped.")
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
