# AI Usage Telemetry (`Usage/`)

Local tray icon and dashboard for daily Antigravity and Claude Code token usage, with reference USD estimates. It also holds a `gemini-4-hydrogen` vs `gemini-4-neon` benchmark.

Everything runs on your machine. The dashboard server listens only on `127.0.0.1`, sends no CORS headers, and rejects requests from other websites (`Origin` / `Sec-Fetch-Site`) and from foreign `Host` names (DNS rebinding).

## Setup

```powershell
instalar.bat   # installs pywebview/pystray/pillow, creates the shortcuts and config.json
```

- `AI Usage.lnk`: opens the window plus the tray icon.
- `AI Usage Tray.lnk`: tray icon only. Hover it to see today's totals; click it to open the dashboard.
- **Start with Windows**: toggle it from the tray menu or the dashboard settings. It adds a per-user `Run` registry entry, so it needs no admin rights.

The tray icon carries a badge with the worst budget state: green (ok), amber (past a warning threshold), red `!` (over budget), and grey (loading, or the last refresh failed; the tooltip then shows the last good read).

## Files

- `app.py`: native window (WebView2) and tray icon. `--tray` starts with the window hidden. `tray.py` is the same thing in tray mode.
- `tray_icon.py`: renders the tray icon status badges. `autostart.py`: the Start with Windows registry entry.
- `usage_server.py`: log scanner, aggregator and local HTTP API (`GET /api/usage`, `GET /api/session?source=&id=&date=`, `GET/POST /api/settings`, `POST /api/show`). The full payload includes a `months` list: estimated spend per provider for the current calendar month (`in_progress`, with `days_in_month`/`days_elapsed` and a `projected` end-of-month estimate) and the two previous ones, plus `providers`, `monthly_budgets`, `alert_thresholds` and `unknown_rate_models` (models with no known rate table, priced at the provider default). The tray uses a separate light payload (`build_tray_payload()`): today only, no trend/months scan. The scan cache (`.scan_cache.json`, v3) stores token counts only; USD is always computed at aggregate time from current rates in `pricing.py`.
  - Providers are registered in `pricing.py:PROVIDER_REGISTRY`; each one also needs a scanner in `usage_server.py:SCANNERS`. Log roots:
  - Antigravity logs: `%USERPROFILE%\.gemini\antigravity\brain\*\.system_generated\logs\transcript.jsonl`.
  - Claude logs: `%USERPROFILE%\.claude\projects\**\*.jsonl`, including subagents. Requests are deduplicated by `requestId` across files.
  - Antigravity thinking tokens are estimated from the thinking text length (about 4 characters per token).
- `pricing.py`: the only place rates live, plus settings and budget alerts. Claude 1-hour cache writes are billed at 2x input; 5-minute writes at 1.25x.
- `config.json` (copied from `config.example.json`): per-provider daily `budgets`, `monthly_budgets` (`0` = no monthly limit) and `alert_thresholds` (fractions of the daily budget, default `[0.8, 1.0]`). All editable from the dashboard (**Settings** button, `GET/POST /api/settings`). The tray sends one notification per provider, per threshold, per day. Clicking a session row in the dashboard shows its calls per hour and model (`GET /api/session`).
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

## Portable zip (another PC, no installer)

```powershell
python pack_portable.py   # or double-click empaquetar.bat -> AI-Usage-Telemetry.zip (source only, no personal data)
```

On the target PC: unzip and run `adaptar.bat` (validates Python, creates `config.json`, tries pip but falls back to stdlib-only, runs tests + `--once`). The full step-by-step for the local AI on that PC is in `LEEME-PORTABLE.md`. No `.exe`/installer: works without admin rights and respects corporate policy.
