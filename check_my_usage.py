#!/usr/bin/env python3
"""Personal Antigravity usage summary from local conversation transcripts.

Scans local Antigravity transcript logs under:
    %USERPROFILE%\\.gemini\\antigravity\\brain\\*\\.system_generated\\logs\\transcript.jsonl

Counts only PLANNER_RESPONSE records (excluding CHECKPOINT records to avoid
double-counting) and groups metrics by local wall-clock date so end-of-day
checks match your actual workday.

Note on USD estimates:
    Gemini Enterprise does not expose official per-user USD billing for
    Antigravity. Token counts are 100% exact from your local transcripts;
    optional USD figures are local reference estimates only.
"""

from __future__ import annotations

import argparse
import glob
import io
import json
import os
import sys
from collections import defaultdict
from contextlib import redirect_stdout
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pricing  # noqa: E402  (single source of truth for rates and budget)

DAILY_BUDGET_USD = pricing.load_settings()["daily_budget_usd"]


def default_brain_dir() -> Path:
    return Path.home() / ".gemini" / "antigravity" / "brain"


def estimate_usd(model: str, in_tok: int, cache_tok: int, out_tok: int) -> float:
    """Rough reference USD estimate from exact token counts (rates in pricing.py)."""
    return pricing.estimate_usd("antigravity", model, in_tok=in_tok, cache_read_tok=cache_tok, out_tok=out_tok)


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


def scan_local_usage(
    brain_dir: Path,
    start_date: date,
    end_date: date,
) -> dict[str, Any]:
    """Scan local transcripts and aggregate metrics between start_date and end_date (inclusive)."""
    pattern = str(brain_dir / "*" / ".system_generated" / "logs" / "transcript.jsonl")
    files = glob.glob(pattern)

    # Pre-filter by file mtime (with 1-day cushion) so scanning stays fast over time
    local_tz = datetime.now().astimezone().tzinfo
    cutoff_epoch = (
        datetime.combine(start_date, datetime.min.time(), tzinfo=local_tz)
        - timedelta(days=1)
    ).timestamp()

    by_day: dict[str, dict[str, Any]] = defaultdict(
        lambda: {
            "calls": 0,
            "input_tokens": 0,
            "cache_read_tokens": 0,
            "output_tokens": 0,
            "est_usd": 0.0,
            "conversations": set(),
        }
    )
    by_model_target: dict[str, dict[str, Any]] = defaultdict(
        lambda: {
            "calls": 0,
            "input_tokens": 0,
            "cache_read_tokens": 0,
            "output_tokens": 0,
            "est_usd": 0.0,
        }
    )
    by_conv_target: dict[str, dict[str, Any]] = defaultdict(
        lambda: {
            "calls": 0,
            "input_tokens": 0,
            "cache_read_tokens": 0,
            "output_tokens": 0,
            "est_usd": 0.0,
            "last_activity": None,
        }
    )

    scanned_files = 0
    for filepath in files:
        try:
            if os.path.getmtime(filepath) < cutoff_epoch:
                continue
        except OSError:
            continue

        scanned_files += 1
        conv_id = Path(filepath).parents[2].name

        try:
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

                    local_dt = parse_utc_to_local(rec.get("created_at", ""))
                    if local_dt is None:
                        continue
                    rec_day = local_dt.date()
                    if rec_day < start_date or rec_day > end_date:
                        continue

                    in_tok = int(rec.get("input_tokens") or 0)
                    cache_tok = int(rec.get("cache_read_tokens") or 0)
                    out_tok = int(rec.get("output_tokens") or 0)
                    model = rec.get("model") or "unspecified"
                    usd = estimate_usd(model, in_tok, cache_tok, out_tok)

                    day_key = rec_day.isoformat()
                    d_entry = by_day[day_key]
                    d_entry["calls"] += 1
                    d_entry["input_tokens"] += in_tok
                    d_entry["cache_read_tokens"] += cache_tok
                    d_entry["output_tokens"] += out_tok
                    d_entry["est_usd"] += usd
                    d_entry["conversations"].add(conv_id)

                    if rec_day == end_date:
                        m_entry = by_model_target[model]
                        m_entry["calls"] += 1
                        m_entry["input_tokens"] += in_tok
                        m_entry["cache_read_tokens"] += cache_tok
                        m_entry["output_tokens"] += out_tok
                        m_entry["est_usd"] += usd

                        c_entry = by_conv_target[conv_id]
                        c_entry["calls"] += 1
                        c_entry["input_tokens"] += in_tok
                        c_entry["cache_read_tokens"] += cache_tok
                        c_entry["output_tokens"] += out_tok
                        c_entry["est_usd"] += usd
                        if (
                            c_entry["last_activity"] is None
                            or local_dt > c_entry["last_activity"]
                        ):
                            c_entry["last_activity"] = local_dt
        except OSError:
            continue

    # Convert sets and datetimes to serializable structures
    daily_rows: list[dict[str, Any]] = []
    cur = start_date
    while cur <= end_date:
        key = cur.isoformat()
        if key in by_day:
            row = by_day[key]
            daily_rows.append(
                {
                    "date": key,
                    "conversations": len(row["conversations"]),
                    "calls": row["calls"],
                    "input_tokens": row["input_tokens"],
                    "cache_read_tokens": row["cache_read_tokens"],
                    "output_tokens": row["output_tokens"],
                    "est_usd": round(row["est_usd"], 2),
                }
            )
        else:
            daily_rows.append(
                {
                    "date": key,
                    "conversations": 0,
                    "calls": 0,
                    "input_tokens": 0,
                    "cache_read_tokens": 0,
                    "output_tokens": 0,
                    "est_usd": 0.0,
                }
            )
        cur += timedelta(days=1)

    target_models = [
        {
            "model": m,
            "calls": v["calls"],
            "input_tokens": v["input_tokens"],
            "cache_read_tokens": v["cache_read_tokens"],
            "output_tokens": v["output_tokens"],
            "est_usd": round(v["est_usd"], 2),
        }
        for m, v in sorted(
            by_model_target.items(), key=lambda kv: kv[1]["est_usd"], reverse=True
        )
    ]

    top_convs = [
        {
            "conversation_id": cid,
            "calls": v["calls"],
            "input_tokens": v["input_tokens"],
            "cache_read_tokens": v["cache_read_tokens"],
            "output_tokens": v["output_tokens"],
            "est_usd": round(v["est_usd"], 2),
            "last_activity": v["last_activity"].strftime("%H:%M")
            if v["last_activity"]
            else "",
        }
        for cid, v in sorted(
            by_conv_target.items(),
            key=lambda kv: (kv[1]["est_usd"], kv[1]["input_tokens"]),
            reverse=True,
        )
    ]

    period_totals = {
        "days": (end_date - start_date).days + 1,
        "calls": sum(r["calls"] for r in daily_rows),
        "input_tokens": sum(r["input_tokens"] for r in daily_rows),
        "cache_read_tokens": sum(r["cache_read_tokens"] for r in daily_rows),
        "output_tokens": sum(r["output_tokens"] for r in daily_rows),
        "est_usd": round(sum(r["est_usd"] for r in daily_rows), 2),
    }

    return {
        "brain_dir": str(brain_dir),
        "scanned_files": scanned_files,
        "target_date": end_date.isoformat(),
        "start_date": start_date.isoformat(),
        "target_day": daily_rows[-1],
        "target_models": target_models,
        "top_conversations": top_convs,
        "daily_trend": daily_rows,
        "period_totals": period_totals,
    }


def fmt_tokens(n: int) -> str:
    if n >= 1_000_000:
        return f"{n / 1_000_000:.2f}M"
    if n >= 1_000:
        return f"{n / 1_000:.1f}K"
    return str(n)


def print_report(result: dict[str, Any], show_cost: bool, top_n: int) -> None:
    day = result["target_day"]
    tot_in = day["input_tokens"] + day["cache_read_tokens"]
    cache_pct = (day["cache_read_tokens"] / tot_in * 100.0) if tot_in > 0 else 0.0

    print(f"=== Personal Antigravity Usage ({result['target_date']} - local time) ===")
    print(f"Conversations : {day['conversations']}")
    print(f"Model calls   : {day['calls']}")
    print(
        f"Tokens        : in={fmt_tokens(day['input_tokens'])} | "
        f"cache={fmt_tokens(day['cache_read_tokens'])} ({cache_pct:.0f}% hit) | "
        f"out={fmt_tokens(day['output_tokens'])}"
    )
    if show_cost:
        cost_val = day["est_usd"]
        pct_used = (cost_val / DAILY_BUDGET_USD * 100.0) if DAILY_BUDGET_USD > 0 else 0.0
        if cost_val >= DAILY_BUDGET_USD:
            status = "🔴 [ALERTA: Superaste el límite diario de $4.50]"
        elif cost_val >= DAILY_BUDGET_USD * 0.75:
            status = "🟡 [ATENCIÓN: Cerca del límite diario (>=75%)]"
        else:
            status = "🟢 [OK: En presupuesto diario ($4.50 max)]"
        print(
            f"Est. ref cost : ~${cost_val:,.2f} {status}"
        )

    if result["target_models"]:
        print("\n--- By model (target day) ---")
        for m in result["target_models"]:
            cost_part = f" | ~${m['est_usd']:,.2f}" if show_cost else ""
            print(
                f"  {m['model']:<28} calls={m['calls']:<4} "
                f"in={fmt_tokens(m['input_tokens']):<7} "
                f"cache={fmt_tokens(m['cache_read_tokens']):<7} "
                f"out={fmt_tokens(m['output_tokens']):<6}{cost_part}"
            )

    if result["top_conversations"] and top_n > 0:
        print(f"\n--- Top {min(top_n, len(result['top_conversations']))} conversations (target day) ---")
        for c in result["top_conversations"][:top_n]:
            cost_part = f" | ~${c['est_usd']:,.2f}" if show_cost else ""
            print(
                f"  {c['conversation_id'][:8]}.. (last {c['last_activity']}) "
                f"calls={c['calls']:<4} in={fmt_tokens(c['input_tokens']):<7} "
                f"cache={fmt_tokens(c['cache_read_tokens']):<7} "
                f"out={fmt_tokens(c['output_tokens']):<6}{cost_part}"
            )

    if len(result["daily_trend"]) > 1:
        pt = result["period_totals"]
        print(f"\n--- Last {pt['days']} days trend (local time) ---")
        for r in result["daily_trend"]:
            cost_part = f" | ~${r['est_usd']:>6.2f}" if show_cost else ""
            marker = " <--" if r["date"] == result["target_date"] else ""
            print(
                f"  {r['date']}  convs={r['conversations']:<3} calls={r['calls']:<4} "
                f"in={fmt_tokens(r['input_tokens']):<7} "
                f"cache={fmt_tokens(r['cache_read_tokens']):<7} "
                f"out={fmt_tokens(r['output_tokens']):<6}{cost_part}{marker}"
            )
        cost_tot = f" | ~${pt['est_usd']:,.2f}" if show_cost else ""
        print(
            f"  TOTAL ({pt['days']}d) calls={pt['calls']} "
            f"in={fmt_tokens(pt['input_tokens'])} "
            f"cache={fmt_tokens(pt['cache_read_tokens'])} "
            f"out={fmt_tokens(pt['output_tokens'])}{cost_tot}"
        )


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Summarize your personal Antigravity token usage from local transcripts."
    )
    parser.add_argument(
        "--date",
        default=None,
        help="Target local date YYYY-MM-DD (defaults to today)",
    )
    parser.add_argument(
        "--days",
        type=int,
        default=7,
        help="Number of days to show in trend table (default: 7)",
    )
    parser.add_argument(
        "--top",
        type=int,
        default=5,
        help="Number of top conversations to display for target day (default: 5)",
    )
    parser.add_argument(
        "--brain-dir",
        default=str(default_brain_dir()),
        help="Path to Antigravity brain directory",
    )
    parser.add_argument(
        "--no-cost",
        action="store_true",
        help="Hide reference USD estimates and show exact tokens only",
    )
    parser.add_argument(
        "--with-group",
        action="store_true",
        help="Also query live GCP group quota pool via check_quota.py",
    )
    parser.add_argument(
        "--account",
        default=None,
        help="Optional gcloud account email override for --with-group",
    )
    parser.add_argument(
        "--log-dir",
        default=None,
        help="Optional directory to save daily report snapshots (YYYY-MM-DD.txt)",
    )
    parser.add_argument("--json", action="store_true", dest="as_json", help="Output JSON")
    return parser.parse_args()


def main() -> int:
    # Emoji status markers crash on cp1252 pipes/redirects; degrade instead of failing.
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(errors="replace")
    args = parse_args()
    if args.date:
        try:
            target_day = date.fromisoformat(args.date)
        except ValueError:
            print(f"ERROR: Invalid --date '{args.date}'. Expected YYYY-MM-DD.", file=sys.stderr)
            return 3
    else:
        target_day = datetime.now().astimezone().date()

    days = max(1, args.days)
    start_day = target_day - timedelta(days=days - 1)
    brain_dir = Path(args.brain_dir)
    if not brain_dir.exists():
        print(f"ERROR: Brain directory not found: {brain_dir}", file=sys.stderr)
        return 3

    result = scan_local_usage(brain_dir, start_day, target_day)

    group_data: dict[str, Any] | None = None
    group_exit = 0
    if args.with_group:
        try:
            sys.path.insert(0, str(Path(__file__).resolve().parent))
            import check_quota  # type: ignore

            group_data = check_quota.fetch_quota_status(
                project=check_quota.DEFAULT_PROJECT,
                location=check_quota.DEFAULT_LOCATION,
                tier=check_quota.DEFAULT_TIER,
                account=args.account or check_quota.DEFAULT_ACCOUNT,
            )
            status, group_exit = check_quota.evaluate_status(group_data, 70.0, 85.0)
            group_data["status"] = status
            result["group_quota"] = group_data
        except ImportError:
            result["group_quota_error"] = (
                "check_quota.py is not in this folder; group quota is unavailable. "
                "Run without --with-group."
            )
        except Exception as exc:
            result["group_quota_error"] = str(exc)

    if args.as_json:
        output_text = json.dumps(result, indent=2)
        print(output_text)
        if args.log_dir:
            log_path = Path(args.log_dir)
            log_path.mkdir(parents=True, exist_ok=True)
            (log_path / f"{target_day.isoformat()}.json").write_text(
                output_text + "\n", encoding="utf-8"
            )
        return group_exit

    buf = io.StringIO()
    with redirect_stdout(buf):
        print_report(result, show_cost=not args.no_cost, top_n=args.top)
        if args.with_group:
            print()
            if group_data is not None:
                import check_quota  # type: ignore

                check_quota.print_report(group_data, group_data["status"], 70.0, 85.0)
            elif "group_quota_error" in result:
                print(f"Group quota check failed: {result['group_quota_error']}")

    rendered = buf.getvalue()
    print(rendered, end="")

    if args.log_dir:
        log_path = Path(args.log_dir)
        log_path.mkdir(parents=True, exist_ok=True)
        stamp = datetime.now().astimezone().strftime("%Y-%m-%d %H:%M:%S %Z")
        entry = f"[Run at {stamp}]\n{rendered}\n"
        with open(log_path / f"{target_day.isoformat()}.txt", "a", encoding="utf-8") as fh:
            fh.write(entry)

    return group_exit


if __name__ == "__main__":
    sys.exit(main())
