#!/usr/bin/env python3
"""Unified native Windows app + system-tray monitor for Antigravity + Claude usage.

- Opening the app launches both the native WebView2 window and the tray icon.
- `--tray` (or tray.py) starts with the window hidden: only the tray icon shows.
- Hovering the tray icon shows today's AGY / Claude totals; it refreshes every 5s.
- A notification fires once per day when today's total crosses each budget threshold.
- Clicking X hides the window to the tray; clicking the tray icon (or launching
  AI Usage again) restores it. 'Salir' in the tray shuts everything down cleanly.
"""

from __future__ import annotations

import argparse
import sys
import threading
import urllib.request
from pathlib import Path

import pystray
import webview
from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import usage_server  # noqa: E402
from pricing import BudgetAlerts, load_settings  # noqa: E402

ICON_PATH = HERE / "app_icon.ico"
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
    state = {"agy": 0.0, "claude": 0.0, "quitting": False}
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
        except Exception:
            pass

    server.on_show = show_window

    def on_closing() -> bool:
        if state["quitting"]:
            return True
        window.hide()
        return False

    window.events.closing += on_closing

    icon_img = Image.open(ICON_PATH)

    def quit_all(_icon=None, _item=None) -> None:
        state["quitting"] = True
        stop_event.set()
        try:
            tray_icon.stop()
        except Exception:
            pass
        try:
            window.destroy()
        except Exception:
            pass

    tray_icon = pystray.Icon(
        "AIUsageTelemetry",
        icon_img,
        "AI Usage — loading...",
        menu=pystray.Menu(
            pystray.MenuItem(lambda _: f"AGY hoy:    ${state['agy']:.2f}", None, enabled=False),
            pystray.MenuItem(lambda _: f"Claude hoy: ${state['claude']:.2f}", None, enabled=False),
            pystray.Menu.SEPARATOR,
            pystray.MenuItem("Abrir Dashboard", show_window, default=True),
            pystray.MenuItem("Actualizar ahora", lambda _i, _m: threading.Thread(target=poll_once, daemon=True).start()),
            pystray.MenuItem("Salir", quit_all),
        ),
    )

    def poll_once() -> None:
        try:
            data = usage_server.build_usage_payload(days=1, source_filter="all")
            ts = data["target_sources"]
            state["agy"] = float(ts["antigravity"]["est_usd"] or 0.0)
            state["claude"] = float(ts["claude"]["est_usd"] or 0.0)
            total = state["agy"] + state["claude"]
            budget = float(data["daily_budget_usd"])
            tray_icon.title = (
                f"AGY: ${state['agy']:.2f} | Claude: ${state['claude']:.2f}\n"
                f"Total: ${total:.2f} / ${budget:.2f} ({total / budget:.0%})"
            )
            tray_icon.update_menu()

            thresholds = load_settings()["alert_thresholds"]
            for t in alerts.crossed(total, budget, thresholds):
                msg = "Superaste el presupuesto diario" if t >= 1.0 else f"Llegaste al {t:.0%} del presupuesto diario"
                try:
                    tray_icon.notify(f"{msg}: ${total:.2f} de ${budget:.2f}", "AI Usage")
                except Exception:
                    pass
        except Exception as exc:
            tray_icon.title = f"AI Usage (error: {str(exc)[:40]})"

    def poll_loop() -> None:
        while not stop_event.is_set():
            poll_once()
            stop_event.wait(POLL_SECONDS)

    threading.Thread(target=server.serve_forever, daemon=True).start()
    threading.Thread(target=poll_loop, daemon=True).start()
    threading.Thread(target=tray_icon.run, daemon=True).start()

    try:
        webview.start()
    finally:
        state["quitting"] = True
        stop_event.set()
        try:
            tray_icon.stop()
        except Exception:
            pass
        server.shutdown()
        server.server_close()
    return 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="AI Usage Telemetry")
    parser.add_argument("--tray", action="store_true", help="Start with the window hidden (tray icon only)")
    sys.exit(main(start_hidden=parser.parse_args().tray))
