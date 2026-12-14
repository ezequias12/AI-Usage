#!/usr/bin/env python3
"""Personal Antigravity model & reasoning-effort benchmark runner.

Runs a compact, auto-graded 3-task engineering suite across models and
reasoning efforts via `agy.exe --print --output-format json`, measuring:
  - Accuracy / Intelligence score (0-100, deterministic unit/assertion checks)
  - Latency (wall-clock duration_seconds)
  - Token breakdown (input, cache_read, output, thinking)
  - Reference API cost estimate (USD)

Usage:
    python bench_suite.py
    python bench_suite.py --models gemini-4-hydrogen:low,gemini-4-hydrogen:medium
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path
from typing import Any, Callable

WORKDIR = Path(__file__).resolve().parent
RUNS_DIR = WORKDIR / "bench_runs"

# Default matrix covering every reasoning effort supported by Gemini 4 models in agy
DEFAULT_MATRIX: list[tuple[str, str | None]] = [
    ("gemini-4-hydrogen", "low"),
    ("gemini-4-hydrogen", "medium"),
    ("gemini-4-hydrogen", "high"),
    ("gemini-4-neon", "low"),
    ("gemini-4-neon", "medium"),
    ("gemini-4-neon", "high"),
]

# Reference USD per 1M tokens (uncached_in, cache_read, output_incl_thinking)
# Calibrated to Artificial Analysis API pricing:
#   Hydrogen: $1.50 / $0.075 / $7.50
#   Neon:     $3.00 / $0.15  / $15.00
RATE_TABLE: dict[str, tuple[float, float, float]] = {
    "hydrogen": (1.50, 0.075, 7.50),
    "neon": (3.00, 0.15, 15.00),
    "carbon": (3.00, 0.15, 15.00),
    "flash": (0.75, 0.075, 3.75),
}


def estimate_cost(model: str, in_tok: int, cache_tok: int, out_tok: int) -> float:
    m_low = model.lower()
    in_r, cache_r, out_r = (3.00, 0.15, 15.00)
    for key, rates in RATE_TABLE.items():
        if key in m_low:
            in_r, cache_r, out_r = rates
            break
    return (
        (in_tok / 1_000_000.0) * in_r
        + (cache_tok / 1_000_000.0) * cache_r
        + (out_tok / 1_000_000.0) * out_r
    )


def extract_json_block(text: str) -> Any:
    """Extract JSON from raw text or ```json ... ``` fenced block."""
    m = re.search(r"```(?:json)?\s*(\{.*?\}|\[.*?\])\s*```", text, re.DOTALL)
    candidate = m.group(1) if m else text.strip()
    if not candidate.startswith(("{", "[")):
        m2 = re.search(r"(\{.*\}|\[.*\])", candidate, re.DOTALL)
        if m2:
            candidate = m2.group(1)
    return json.loads(candidate)


def extract_python_block(text: str) -> str:
    m = re.search(r"```(?:python|py)?\s*(.*?)\s*```", text, re.DOTALL)
    return m.group(1) if m else text.strip()


# ---------------------------------------------------------------------------
# Task 1: Python implementation with subtle edge cases (max 40 pts)
# ---------------------------------------------------------------------------
TASK1_PROMPT = """Write a single Python function `summarize_usage(records: list[dict]) -> dict[str, dict]` and return ONLY a ```python code block with no prose.

Requirements:
1. Each item in `records` may have:
   - `type`: string (ignore any record where `type != "PLANNER_RESPONSE"`)
   - `request_id`: optional string. If two `PLANNER_RESPONSE` records share the same non-empty `request_id`, deduplicate them by keeping the LAST one in list order (do not double-count retries). Records with missing/empty `request_id` are never deduplicated against each other.
   - `model`: string (default `"unknown"` if missing or empty)
   - `input_tokens`, `cache_read_tokens`, `output_tokens`: ints or None/missing (treat None/missing as 0)
   - `created_at`: ISO-8601 UTC timestamp string (e.g. `"2026-12-10T02:30:00Z"` or `"+00:00"`). Convert it to UTC-3 (`timezone(timedelta(hours=-3))`) date `YYYY-MM-DD`. Ignore records with invalid/missing `created_at`.
2. Return `{ "YYYY-MM-DD": { "calls": int, "total_tokens": int, "models": { model: calls_int } } }` where `total_tokens = input_tokens + cache_read_tokens + output_tokens`.
3. Only include dates that have at least 1 valid `PLANNER_RESPONSE` record.
"""


def grade_task1(response: str) -> tuple[int, str]:
    code = extract_python_block(response)
    ns: dict[str, Any] = {}
    try:
        exec(code, ns)
    except Exception as exc:
        return 0, f"exec_error: {exc}"
    fn = ns.get("summarize_usage")
    if not callable(fn):
        return 0, "missing summarize_usage function"

    sample = [
        # Ignored CHECKPOINT
        {"type": "CHECKPOINT", "request_id": "r1", "model": "m1", "input_tokens": 999, "created_at": "2026-12-10T12:00:00Z"},
        # UTC 02:30 -> UTC-3 is 2026-12-09 23:30!
        {"type": "PLANNER_RESPONSE", "request_id": "r1", "model": "neon", "input_tokens": 100, "cache_read_tokens": 50, "output_tokens": 10, "created_at": "2026-12-10T02:30:00Z"},
        # Duplicate request_id r1 -> must replace previous r1
        {"type": "PLANNER_RESPONSE", "request_id": "r1", "model": "neon", "input_tokens": 200, "cache_read_tokens": None, "output_tokens": 20, "created_at": "2026-12-10T02:31:00Z"},
        # Missing request_id (2 records, must NOT dedup against each other)
        {"type": "PLANNER_RESPONSE", "model": "", "input_tokens": 10, "created_at": "2026-12-10T03:00:00+00:00"},
        {"type": "PLANNER_RESPONSE", "request_id": "", "model": "hydrogen", "output_tokens": 5, "created_at": "2026-12-10T04:00:00Z"},
        # Invalid timestamp -> ignored
        {"type": "PLANNER_RESPONSE", "request_id": "r9", "model": "neon", "input_tokens": 50, "created_at": "not-a-date"},
    ]
    try:
        res = fn(sample)
    except Exception as exc:
        return 0, f"runtime_error: {exc}"

    score = 0
    notes: list[str] = []
    # Check UTC->UTC-3 boundary (02:30Z -> 2026-12-09, 03:00Z -> 2026-12-10)
    if "2026-12-09" in res and "2026-12-10" in res and len(res) == 2:
        score += 10
    else:
        notes.append(f"tz_dates={list(res.keys())}")

    # Check dedup keeping LAST r1 (200 + 0 + 20 = 220, calls=1)
    d9 = res.get("2026-12-09", {})
    if d9.get("calls") == 1 and d9.get("total_tokens") == 220:
        score += 15
    else:
        notes.append(f"d9={d9}")

    # Check empty/missing request_id not deduped + default model "unknown" + None->0
    d10 = res.get("2026-12-10", {})
    if (
        d10.get("calls") == 2
        and d10.get("total_tokens") == 15
        and d10.get("models") == {"unknown": 1, "hydrogen": 1}
    ):
        score += 15
    else:
        notes.append(f"d10={d10}")

    return score, "ok" if not notes else "; ".join(notes)


# ---------------------------------------------------------------------------
# Task 2: YAML / Helm config bug diagnosis (max 30 pts)
# ---------------------------------------------------------------------------
TASK2_PROMPT = """Analyze these two Helm values snippets (`values-test.yaml` vs `values-uat.yaml`) and find ALL configuration bugs in `values-uat.yaml` that would break runtime behavior.

```yaml
# values-test.yaml (working)
librechat:
  env:
    ENDPOINTS: "agents,openAI"
    MCP_OAUTH_CALLBACK_URL: "https://app-test.example.com/api/mcp/oauth/callback"
    ENABLE_CODE_INTERPRETER: "true"
  mcpServers:
    onedrive:
      url: "http://files-mcp.mcp-test.svc.cluster.local:3000/mcp"
      timeout: 30000
      chatMenu: false
```

```yaml
# values-uat.yaml (broken)
librechat:
  env:
    ENDPOINTS: "agents,openAI"
    MCP_OAUTH_CALLBACK_URL: "https://app-test.example.com/api/mcp/oauth/callback"
    ENABLE_CODE_INTERPRETER: true
  mcpServers:
    onedrive:
      url: "http://files-mcp.mcp-uat.svc.cluster.local:3000/mcp"
      timeout: 30000
    chatMenu: false
```

Return ONLY a JSON object:
`{"bugs": [{"key": "...", "issue": "..."}]}`
"""


def grade_task2(response: str) -> tuple[int, str]:
    try:
        data = extract_json_block(response)
        bugs = data.get("bugs", [])
        blob = json.dumps(bugs).lower()
    except Exception as exc:
        return 0, f"json_error: {exc}"

    score = 0
    notes: list[str] = []
    # Bug 1: MCP_OAUTH_CALLBACK_URL still points to app-test instead of app-uat
    if "callback" in blob and ("app-test" in blob or "uat" in blob):
        score += 10
    else:
        notes.append("missed_callback_url")
    # Bug 2: ENABLE_CODE_INTERPRETER is boolean true instead of string "true"
    if "enable_code_interpreter" in blob and ("bool" in blob or "string" in blob or "quoted" in blob or "true" in blob):
        score += 10
    else:
        notes.append("missed_bool_vs_string")
    # Bug 3: chatMenu indentation (at mcpServers level instead of under onedrive)
    if "chatmenu" in blob and ("indent" in blob or "level" in blob or "onedrive" in blob or "mcpservers" in blob or "nest" in blob):
        score += 10
    else:
        notes.append("missed_chatmenu_indent")

    return score, "ok" if not notes else "; ".join(notes)


# ---------------------------------------------------------------------------
# Task 3: Hard reasoning / logic trap (max 30 pts)
# ---------------------------------------------------------------------------
TASK3_PROMPT = """Solve this carefully and return ONLY a JSON object: `{"answer": <integer>, "explanation": "<1 sentence>"}`.

A multi-agent system runs 1 conversation with 3 sequential turns (`T1`, `T2`, `T3`).
- On `T1`, the orchestrator sends 10,000 uncached input tokens and generates 500 output tokens. It ALSO spawns 2 parallel subagents (`S1`, `S2`) in separate contexts.
- `S1` receives 4,000 uncached input tokens and generates 1,000 output tokens.
- `S2` receives 4,000 uncached input tokens and generates 1,000 output tokens.
- On `T2`, the orchestrator's context now contains `T1`'s input + `T1`'s output + 600 tokens of summaries returned by `S1`+`S2`. Assume 80% of `T1`'s (input + output) is served from `cache_read` (the rest is uncached input), and the 600 summary tokens are uncached input. `T2` generates 400 output tokens.
- On `T3`, the user asks a quick follow-up (200 new uncached input tokens). All of `T2`'s total context (`T2` total input + `T2` output) is cached at 90% `cache_read` (10% uncached). `T3` generates 300 output tokens.

Compute the exact TOTAL **uncached input tokens** across the entire run (orchestrator `T1+T2+T3` + subagents `S1+S2`).
"""


def grade_task3(response: str) -> tuple[int, str]:
    # Math check:
    # T1 orch uncached = 10,000
    # S1 uncached = 4,000; S2 uncached = 4,000
    # T2 prev = 10,000 + 500 = 10,500 -> 20% uncached = 2,100; + 600 summary = 2,700 uncached
    #    T2 total input = 10,500 + 600 = 11,100; + T2 output (400) = 11,500
    # T3 prev = 11,500 -> 10% uncached = 1,150; + 200 new = 1,350 uncached
    # Total uncached = 10,000 + 4,000 + 4,000 + 2,700 + 1,350 = 22,050
    try:
        data = extract_json_block(response)
        ans = int(data["answer"])
    except Exception as exc:
        return 0, f"json_error: {exc}"

    if ans == 22050:
        return 30, "exact"
    if abs(ans - 22050) <= 500:
        return 10, f"close({ans}!=22050)"
    return 0, f"wrong({ans}!=22050)"


TASKS: list[tuple[str, str, Callable[[str], tuple[int, str]], int]] = [
    ("code_edge_cases", TASK1_PROMPT, grade_task1, 40),
    ("yaml_drift_diag", TASK2_PROMPT, grade_task2, 30),
    ("reasoning_trap", TASK3_PROMPT, grade_task3, 30),
]


def run_agy(model: str, effort: str | None, prompt: str, timeout_s: int) -> dict[str, Any]:
    cmd = [
        "agy",
        "-p",
        prompt,
        "--model",
        model,
        "--output-format",
        "json",
        "--disable-slash-commands",
        "--print-timeout",
        f"{timeout_s}s",
    ]
    if effort:
        cmd.extend(["--effort", effort])

    t0 = time.perf_counter()
    proc = subprocess.run(
        cmd,
        cwd=str(WORKDIR),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout_s + 20,
    )
    wall_s = time.perf_counter() - t0
    raw = (proc.stdout or "").strip() or (proc.stderr or "").strip()

    # Parse last JSON line if extra lines were emitted
    parsed: dict[str, Any] = {}
    for line in reversed(raw.splitlines()):
        line = line.strip()
        if line.startswith("{") and line.endswith("}"):
            try:
                parsed = json.loads(line)
                break
            except json.JSONDecodeError:
                pass

    if not parsed:
        return {
            "status": "ERROR",
            "error": raw[:300],
            "duration_seconds": round(wall_s, 2),
            "usage": {},
            "response": "",
        }
    return parsed


def main() -> int:
    parser = argparse.ArgumentParser(description="Run personal model & effort benchmark via agy.")
    parser.add_argument(
        "--models",
        default=None,
        help="Comma-separated model:effort pairs (e.g. gemini-4-neon:medium,gemini-4-carbon:none)",
    )
    parser.add_argument("--timeout", type=int, default=120, help="Per-task timeout seconds (default 120)")
    args = parser.parse_args()

    matrix = DEFAULT_MATRIX
    if args.models:
        matrix = []
        for item in args.models.split(","):
            item = item.strip()
            if ":" in item:
                m, e = item.split(":", 1)
                matrix.append((m.strip(), None if e.strip().lower() in ("", "none", "-") else e.strip()))
            else:
                matrix.append((item, None))

    RUNS_DIR.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now().strftime("%Y%m%d_%H%M%S")
    results: list[dict[str, Any]] = []

    for model, effort in matrix:
        label = f"{model} ({effort or 'default'})"
        print(f"\n=== Benchmarking: {label} ===", flush=True)
        model_rows: list[dict[str, Any]] = []
        unsupported = False

        for task_name, prompt, grader, max_pts in TASKS:
            res = run_agy(model, effort, prompt, args.timeout)
            status = res.get("status", "ERROR")
            err = res.get("error", "")
            if status != "SUCCESS":
                print(f"  [{task_name}] {status}: {err[:120]}", flush=True)
                model_rows.append(
                    {
                        "task": task_name,
                        "status": status,
                        "error": err,
                        "score": 0,
                        "max_score": max_pts,
                        "detail": "failed",
                        "duration_s": res.get("duration_seconds", 0),
                        "input_tokens": 0,
                        "cache_read_tokens": 0,
                        "output_tokens": 0,
                        "thinking_tokens": 0,
                        "est_usd": 0.0,
                    }
                )
                if "not supported" in err.lower() or "invalid model" in err.lower():
                    unsupported = True
                    break
                continue

            pts, detail = grader(res.get("response", ""))
            usage = res.get("usage", {})
            in_t = int(usage.get("input_tokens") or 0)
            cache_t = int(usage.get("cache_read_tokens") or 0)
            out_t = int(usage.get("output_tokens") or 0)
            think_t = int(usage.get("thinking_tokens") or 0)
            dur = float(res.get("duration_seconds") or 0.0)
            usd = estimate_cost(model, in_t, cache_t, out_t)

            print(
                f"  [{task_name}] score={pts}/{max_pts} ({detail}) | "
                f"{dur:.1f}s | in={in_t} out={out_t} (think={think_t}) | ~${usd:.4f}",
                flush=True,
            )
            model_rows.append(
                {
                    "task": task_name,
                    "status": status,
                    "score": pts,
                    "max_score": max_pts,
                    "detail": detail,
                    "duration_s": round(dur, 2),
                    "input_tokens": in_t,
                    "cache_read_tokens": cache_t,
                    "output_tokens": out_t,
                    "thinking_tokens": think_t,
                    "est_usd": round(usd, 5),
                    "conversation_id": res.get("conversation_id", ""),
                }
            )

        tot_score = sum(r["score"] for r in model_rows)
        tot_max = sum(r["max_score"] for r in model_rows)
        tot_dur = round(sum(r["duration_s"] for r in model_rows), 2)
        tot_in = sum(r["input_tokens"] for r in model_rows)
        tot_out = sum(r["output_tokens"] for r in model_rows)
        tot_think = sum(r["thinking_tokens"] for r in model_rows)
        tot_usd = round(sum(r["est_usd"] for r in model_rows), 5)

        results.append(
            {
                "label": label,
                "model": model,
                "effort": effort or "default",
                "unsupported": unsupported,
                "score": tot_score,
                "max_score": tot_max,
                "duration_s": tot_dur,
                "input_tokens": tot_in,
                "output_tokens": tot_out,
                "thinking_tokens": tot_think,
                "est_usd": tot_usd,
                "tasks": model_rows,
            }
        )

    out_json = RUNS_DIR / f"bench_{stamp}.json"
    out_json.write_text(json.dumps(results, indent=2), encoding="utf-8")

    # Render summary table
    print("\n\n================ BENCHMARK SUMMARY ================")
    print(f"{'Model / Effort':<30} {'Score':>7} {'Time':>7} {'Think':>7} {'Out':>7} {'Est USD':>9}")
    print("-" * 73)
    for r in sorted(results, key=lambda x: (-x["score"], x["est_usd"])):
        if r["unsupported"]:
            print(f"{r['label']:<30} {'UNSUPP':>7}")
            continue
        print(
            f"{r['label']:<30} "
            f"{r['score']:>3}/{r['max_score']:<3} "
            f"{r['duration_s']:>6.1f}s "
            f"{r['thinking_tokens']:>7} "
            f"{r['output_tokens']:>7} "
            f"${r['est_usd']:>8.4f}"
        )
    print(f"\nSaved JSON: {out_json}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
