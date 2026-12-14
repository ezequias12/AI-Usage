# AI Usage Telemetry (`Usage/`)

Local tray icon and dashboard for daily Antigravity and Claude Code token usage, with reference USD estimates. It also holds a `gemini-4-hydrogen` vs `gemini-4-neon` benchmark.

Everything runs on your machine. The dashboard server listens only on `127.0.0.1`, sends no CORS headers, and rejects requests from other websites (`Origin` / `Sec-Fetch-Site`) and from foreign `Host` names (DNS rebinding).

## Setup

```powershell
instalar.bat   # installs pywebview/pystray/pillow, creates the shortcuts and config.json
```

- `AI Usage.lnk`: opens the window plus the tray icon.
- `AI Usage Tray.lnk`: tray icon only. Hover it to see today's totals; click it to open the dashboard. To start it with Windows, copy it into `shell:startup`.

## Files

- `app.py`: native window (WebView2) and tray icon. `--tray` starts with the window hidden. `tray.py` is the same thing in tray mode.
- `usage_server.py`: log scanner, aggregator and local HTTP API (`GET /api/usage`, `POST /api/show`).
  - Antigravity logs: `%USERPROFILE%\.gemini\antigravity\brain\*\.system_generated\logs\transcript.jsonl`.
  - Claude logs: `%USERPROFILE%\.claude\projects\**\*.jsonl`, including subagents. Requests are deduplicated by `requestId` across files.
  - Antigravity thinking tokens are estimated from the thinking text length (about 4 characters per token).
- `pricing.py`: the only place rates live, plus settings and budget alerts. Claude 1-hour cache writes are billed at 2x input; 5-minute writes at 1.25x.
- `config.json` (copied from `config.example.json`): `daily_budget_usd` and `alert_thresholds`. The tray sends one notification per threshold per day.
- `check_my_usage.py` / `run_my_usage.bat`: Antigravity-only CLI report. `--with-group` needs `check_quota.py`, which is not in this repo.
- `bench_suite.py`, `bench_runs/`, `CONCLUSIONES.md`: model benchmark and its analysis.

## Commands

```powershell
python -m unittest discover -s tests       # tests (stdlib only)
python usage_server.py --once              # print the JSON payload
python usage_server.py --build-html        # write usage_snapshot.js so dashboard.html works offline
python check_my_usage.py --days 14
python bench_suite.py --models gemini-4-hydrogen:medium,gemini-4-neon:medium
```

Note: `usage_snapshot.js`, `config.json`, `.scan_cache.json` and `logs/` hold your personal usage data and are git-ignored.
