#!/usr/bin/env python3
"""Unified native Windows app + system-tray monitor for Antigravity + Claude usage.

- Opening the app launches both the native WebView2 window and the tray icon.
- `--tray` (or tray.py) starts with the window hidden: only the tray icon shows.
- The tray icon carries a colored badge with the worst budget state (ok / warn / over),
  grey while loading or when the last refresh failed. Hover it for today's totals.
- A notification fires once per day per provider when spend crosses each threshold.
- Clicking X hides the window to the tray; clicking the tray icon (or launching
  AI Usage again) restores it. 'Quit' in the tray shuts everything down cleanly.
"""

from __future__ import annotations

import argparse
import sys
import threading
import urllib.request
from datetime import datetime
from pathlib import Path

import pystray
import webview

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import autostart  # noqa: E402
import tray_icon  # noqa: E402
import usage_server  # noqa: E402
from pricing import (  # noqa: E402
    PROVIDER_NAMES,
    PROVIDERS,
    BudgetAlerts,
    load_settings,
    overall_status,
    tray_tooltip,
)

POLL_SECONDS = 5
PORT = 8765


def notify_existing_instance() -> bool:
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/api/show", data=b"", method="POST")
    try:
        with urllib.request.urlopen(req, timeout=0.6) as resp:
            return resp.status == 200
    except Exception:
        return False


def main(start_hidden: bool = False) -> int:
    if notify_existing_instance():
        return 0

    try:
        server = usage_server.UsageHTTPServer(("127.0.0.1", PORT), usage_server.UsageHandler)
    except OSError:
        server = usage_server.UsageHTTPServer(("127.0.0.1", 0), usage_server.UsageHandler)

    port = server.server_address[1]
    url = f"http://127.0.0.1:{port}/"

    stop_event = threading.Event()
    state = {
        "spent": {p: 0.0 for p in PROVIDERS},
        "budgets": load_settings()["budgets"],
        "updated_at": "",  # HH:MM of the last successful read
        "status": "stale",
        "autostart": autostart.is_enabled(),
        "quitting": False,
    }
    alerts = BudgetAlerts()

    window = webview.create_window(
        "AI Usage Telemetry",
        url=url,
        width=1280,
        height=880,
        min_size=(860, 600),
        background_color="#0b0d12",
        hidden=start_hidden,
    )

    def show_window(_icon=None, _item=None) -> None:
        try:
            window.show()
            window.restore()
            # The page may have been hidden for hours: refresh it right away.
            window.evaluate_js("window.loadUsage && window.loadUsage()")
        except Exception:
            pass

    server.on_show = show_window

    def on_closing() -> bool:
        if state["quitting"]:
            return True
        window.hide()
        return False

    window.events.closing += on_closing

    def quit_all(_icon=None, _item=None) -> None:
        state["quitting"] = True
        stop_event.set()
        try:
            tray_icon_obj.stop()
        except Exception:
            pass
        try:
            window.destroy()
        except Exception:
            pass

    def toggle_autostart(_icon=None, _item=None) -> None:
        try:
            state["autostart"] = autostart.set_enabled(not state["autostart"])
        except OSError as exc:
            tray_icon_obj.notify(f"Could not change autostart: {exc}", "AI Usage")
        tray_icon_obj.update_menu()

    def provider_line(p: str) -> str:
        return f"{PROVIDER_NAMES[p]} today: ${state['spent'][p]:.2f} / ${state['budgets'][p]:.2f}"

    tray_icon_obj = pystray.Icon(
        "AIUsageTelemetry",
        tray_icon.icon_for("stale"),
        "AI Usage · reading logs…",
        menu=pystray.Menu(
            pystray.MenuItem(lambda _: provider_line("antigravity"), None, enabled=False),
            pystray.MenuItem(lambda _: provider_line("claude"), None, enabled=False),
            pystray.Menu.SEPARATOR,
            pystray.MenuItem("Open dashboard", show_window, default=True),
            pystray.MenuItem("Refresh now", lambda _i, _m: threading.Thread(target=poll_once, daemon=True).start()),
            pystray.MenuItem(
                "Start with Windows",
                toggle_autostart,
                checked=lambda _: state["autostart"],
                visible=autostart.available(),
            ),
            pystray.Menu.SEPARATOR,
            pystray.MenuItem("Quit", quit_all),
        ),
    )

    def set_status(status: str) -> None:
        if status != state["status"]:
            state["status"] = status
            tray_icon_obj.icon = tray_icon.icon_for(status)

    def poll_once() -> None:
        try:
            data = usage_server.build_usage_payload(days=1, source_filter="all")
        except Exception:
            # Keep the last good numbers visible, flagged as stale.
            tray_icon_obj.title = tray_tooltip(state["spent"], state["budgets"], state["updated_at"], stale=True)
            set_status("stale")
            return

        ts = data["target_sources"]
        spent = {p: float(ts[p]["est_usd"] or 0.0) for p in PROVIDERS}
        budgets = data["budgets"]
        thresholds = data["alert_thresholds"]
        state.update(spent=spent, budgets=budgets, updated_at=datetime.now().strftime("%H:%M"))
        # Pick up a toggle made from the dashboard.
        state["autostart"] = autostart.is_enabled()

        tray_icon_obj.title = tray_tooltip(spent, budgets, state["updated_at"])
        set_status(overall_status(spent, budgets, thresholds))
        tray_icon_obj.update_menu()

        for provider in PROVIDERS:
            for t in alerts.crossed(provider, spent[provider], budgets[provider], thresholds):
                name = PROVIDER_NAMES[provider]
                msg = (
                    f"{name} is over its daily budget" if t >= 1.0
                    else f"{name} reached {t:.0%} of its daily budget"
                )
                try:
                    tray_icon_obj.notify(f"{msg}: ${spent[provider]:.2f} of ${budgets[provider]:.2f}", "AI Usage")
                except Exception:
                    pass

    def poll_loop() -> None:
        while not stop_event.is_set():
            poll_once()
            stop_event.wait(POLL_SECONDS)

    threading.Thread(target=server.serve_forever, daemon=True).start()
    threading.Thread(target=poll_loop, daemon=True).start()
    threading.Thread(target=tray_icon_obj.run, daemon=True).start()

    try:
        webview.start()
    finally:
        state["quitting"] = True
        stop_event.set()
        try:
            tray_icon_obj.stop()
        except Exception:
            pass
        server.shutdown()
        server.server_close()
    return 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="AI Usage Telemetry")
    parser.add_argument("--tray", action="store_true", help="Start with the window hidden (tray icon only)")
    sys.exit(main(start_hidden=parser.parse_args().tray))
