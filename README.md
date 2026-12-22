# AI Usage Telemetry

Local Windows tray monitor for Claude Code and Antigravity. Rust handles accounting, scanning, settings, notifications and reports. Slint renders the native dashboard in software. The executable embeds the UI, fonts, icons and rate tables.

## Run on Windows x64

To share the app, send `dist/AI-Usage-Portable.zip`. It holds the executable, a short guide in Spanish and the asset licenses. Recipients extract it and open **ai-usage.exe**. They need Windows 10 or 11 x64 and no other software. The rest of this document covers `AI-Usage-Windows-x64.zip`, which adds the source.

Extract the entire ZIP to a writable folder owned by your user. Open **ai-usage.exe**. The monitor works offline. The interface is in Spanish by default and can be switched to English in **Ajustes**. This document uses the English labels. The portable package is also an editable source tree. Its root contains `Cargo.toml`, `Cargo.lock`, `src/`, `ui/`, the build and test scripts and the ready-to-run executable. Being able to use the app does not require a compiler.

**Optional installation.** Run `instalar.bat` for shortcuts in the app folder and your Start menu. The app registers its own notification identity on launch. **Start with Windows** is on by default: the first launch, when there is no `config.json` yet, enables it and says so in a notification. Turn it off from the tray or **Settings** and it stays off. Existing setups keep their choice. For local shortcuts only, run `./install.ps1 -LocalOnly` in PowerShell.

**Upgrades.** When a newer release exists, the dashboard shows an **Update** button. It downloads `ai-usage.exe` from the GitHub release, compares it with the SHA-256 published by GitHub, replaces the executable and restarts. To do it by hand, choose **Quit** on the current tray icon before replacing files. Keep your own `config.json` next to the executable. Your usage history remains in your Windows profile. After moving the folder, open the app once from its new location to repair the startup entry, and recreate the shortcuts.

## Daily use

- **AI Usage Tray** starts just the monitor. It checks today's spend every five seconds, or every fifteen after a minute without changes. The icon is a gauge that follows the taskbar color, and its needle shows the budget used by the provider closest to its limit. It turns amber at a warning threshold, red at or over budget and gray after a failed refresh. Hover for a popup with today's spend, both budgets and the last seven days. Right-click for refresh, compact view, startup and quit.
- **AI Usage** opens the full dashboard. Launching it again focuses the same instance. The window's close button and Alt+F4 release the dashboard. Minimize keeps the window available. **Quit** stops monitoring.
- Drag the header or logo, double-click to maximize or restore, and drag the edges to resize. **Compact view** shows today across both providers. **Expand dashboard** restores the previous filters and size while the window remains open.
- Choose 7, 14 or 30 days and switch between stacked bars and areas. Focus a day and use the arrow keys and Enter to select it. Cards compare against the preceding day when available. Cached input is reported separately.
- Click a session or press Enter for its breakdown by hour and model. Repeated clicks keep the same selection. Escape closes the detail. Refresh preserves it while the session remains in the report.
- The monthly panel projects current spend from elapsed calendar days. A combined limit is shown only when each displayed provider has a cap.

## Settings and privacy

Changes in **Settings** are saved automatically; text fields wait one second after you stop typing. They are saved atomically to `config.json` next to the executable. A missing file uses the defaults in `config.example.json`. If the file contains invalid JSON, correct it before changing settings. The app refuses to overwrite unreadable settings.

| Setting | Meaning |
| --- | --- |
| `budgets` | Daily reference USD per provider. Default 10 each. Zero means unlimited. |
| `monthly_budgets` | Monthly limits. Zero means unlimited. |
| `alert_thresholds` | Daily fractions, e.g. `[0.8, 1.0]`. Enter percentages in Settings. |
| `daily_notifications` | Disable to silence warnings and overruns. Bars and tray colors still update. |
| `providers` | Turn `antigravity` or `claude` off to leave it out of the dashboard, totals, alerts, tray and exports. At least one stays on. |
| `language` | `es` (default) or `en`. |
| `check_updates` | Ask GitHub for a newer release at startup and every six hours. |
| `theme` | `light` (default) or `dark`. Applies to the dashboard, the tray popup and the HTML export. |
| `refresh_seconds` | Dashboard refresh interval in seconds. Choose 5, 15, 30 (default), or 0 for manual updates. The independent tray scan still runs every five seconds. |

The running monitor remembers crossed thresholds for each provider until the local date changes. Re-enabling notifications does not replay muted crossings. Restarting the application resets this in-memory state.

The app reads these locations under the current Windows profile.

- `.gemini\antigravity\brain\*\.system_generated\logs\transcript.jsonl`
- `.gemini\antigravity-cli\brain\*\.system_generated\logs\transcript.jsonl`
- `AppData\Roaming\orca\agy-sessions\*\brain\*\.system_generated\logs\transcript.jsonl`
- `.claude\projects\**\*.jsonl`, including subagents

The scanner indexes usage metadata in memory. It checks file signatures, reads appended records after validating the previous tail and re-reads changed or truncated files when necessary. For Claude it keeps the final streamed row for a request and deduplicates copied requests across files. Antigravity thinking tokens are approximated from character counts. Costs are estimates using the ordered tables in `rates.json`. Unknown models use the last entry and are flagged in the dashboard. Rebuild after changing rates.

The dashboard sends requests to the scanner on a local worker thread. No HTTP port is opened. The only network requests go to GitHub, to read the latest release and to download it after you choose **Update**. They carry no usage data. The portable archive uses an explicit file list that excludes logs, settings, usage exports and compiled dependencies.

## Command line

| Command | Result |
| --- | --- |
| `.\ai-usage.exe` | Open the dashboard |
| `.\ai-usage.exe --tray` | Start the monitor without a window |
| `.\ai-usage.exe --compact` | Open compact view |
| `.\ai-usage.exe --once \| Out-String` | Print a 14-day report as JSON in PowerShell |
| `.\ai-usage.exe --build-html` | Write a self-contained 30-day `usage-snapshot.html` beside the app |

Exports contain private usage data. JSON includes session IDs. The HTML export shows shortened session labels, model names and spending, with the same formatting as the native dashboard. It has no scripts, raw transcripts, embedded JSON, external fonts or network dependencies. Use a current browser for the range and chart controls, monthly breakdown and session popovers. The hourly breakdown and preferences are available in the native dashboard.

## Build or edit the portable source tree

Use Windows x64 and current stable Rust. Install MSVC Build Tools with the Windows SDK, or the Rust GNU toolchain and MinGW-w64 with GCC and windres on PATH. The first build needs access to the public Cargo registry unless the dependencies have been cached. Dependencies and compiler tools are not bundled in the ZIP. An existing isolated toolchain under `target/build-tools` is also recognized.

```powershell
.\build.ps1 -Test -Package
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
```

Double-clicking `empaquetar.bat` runs the first command and pauses to show the result. The script uses the locked dependencies and copies the release to the project root. With `-Package`, a running root copy stays unchanged while the new release goes into `dist/AI-Usage-Portable.zip` and `dist/AI-Usage-Windows-x64.zip`. Quit and rerun the build to update that local copy. If you add a new module or asset, add its relative path to the source list in `build.ps1`.

- Edit `ui/*.slint` for layout and `src/desktop.rs` for window interactions. `src/view.rs` converts report data to presentation models. `src/instance.rs` forwards launches through Windows events.
- `src/scanner.rs`, `src/model.rs`, `src/pricing.rs` and `src/report.rs` implement parsing and accounting. Update `rates.json` and rebuild to change rates.
- `src/worker.rs` schedules independent dashboard and tray scans. `src/tray.rs`, `src/icon.rs`, `src/popup.rs`, `src/monitor.rs`, `src/startup.rs` and `src/settings.rs` handle the tray, notifications and preferences. Colors for both themes are in `Theme` in `ui/common.slint`.
- `src/lang.rs` and `Lang` in `ui/common.slint` choose between the Spanish and English texts, written side by side. `src/update.rs` finds and installs releases.
- `src/snapshot.rs` renders the report with `ui/snapshot.css`. `ui/fonts/OFL.txt` covers Geist fonts. Lucide and Feather notices are in `ui/icons/LICENSE.txt`. Slint attribution is in **About AI Usage**.

## Checks and distribution

`-Test` runs native Rust and headless Slint tests and checks shortcuts in a temporary folder. With `-Package` it also compares every archived file with its source and exercises the extracted executable with a temporary profile, duplicate records and directory junctions. For an independent dependency advisory check, use `cargo audit` with the RustSec cargo-audit tool installed.

The ZIP excludes the Git database, credentials, build cache, settings, logs, shortcuts and exported reports. Transfer the original ZIP. A used app folder can contain personal data. Compare its SHA-256 with the value from the computer that built it using `Get-FileHash .\AI-Usage-Windows-x64.zip -Algorithm SHA256`. A checksum verifies a copy when the expected value comes from a trusted source. The executable is unsigned.

The monitor ignores reparse points below the user profile in the log paths, skips individual JSONL records larger than 8 MiB and refuses to read or save a configuration above 256 KiB. Redirected folders or oversized records can therefore reduce reported totals. Use a private local folder and keep generated reports private.
