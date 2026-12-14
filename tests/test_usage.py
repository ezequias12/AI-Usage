"""Stdlib-only tests: run with `python -m unittest discover -s tests` from the project root."""

from __future__ import annotations

import http.client
import json
import os
import sys
import tempfile
import threading
import unittest
from datetime import date
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

import pricing  # noqa: E402
import usage_server as us  # noqa: E402

DAY = date(2026, 12, 10)
TS = "2026-12-10T15:00:00Z"  # mid-day UTC: same local date in any UTC-11..UTC+8 zone


def claude_row(req_id: str, *, out: int = 100, cw: int = 0, cw_1h: int = 0, cr: int = 0,
               model: str = "claude-opus-5-5", session: str = "sess-abcdef") -> str:
    return json.dumps({
        "type": "assistant",
        "timestamp": TS,
        "requestId": req_id,
        "sessionId": session,
        "message": {
            "model": model,
            "usage": {
                "input_tokens": 10,
                "cache_creation_input_tokens": cw,
                "cache_creation": {"ephemeral_1h_input_tokens": cw_1h, "ephemeral_5m_input_tokens": cw - cw_1h},
                "cache_read_input_tokens": cr,
                "output_tokens": out,
            },
        },
    })


def write(path: Path, lines: list[str]) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


class PricingTests(unittest.TestCase):
    def test_specific_needles_win(self):
        self.assertEqual(pricing.rates_for("claude", "claude-sonnet-5-5").cache_read, 0.10)
        self.assertEqual(pricing.rates_for("claude", "claude-sonnet-5").cache_read, 0.20)
        self.assertEqual(pricing.rates_for("claude", "claude-opus-5-5").input, 4.00)
        self.assertEqual(pricing.rates_for("claude", "claude-opus-4-8").input, 5.00)
        self.assertEqual(pricing.rates_for("claude", "claude-fable-5-2").output, 40.00)

    def test_one_hour_cache_write_costs_double_input(self):
        usd_5m = pricing.estimate_usd("claude", "claude-opus-5-5", cache_write_5m_tok=1_000_000)
        usd_1h = pricing.estimate_usd("claude", "claude-opus-5-5", cache_write_1h_tok=1_000_000)
        self.assertAlmostEqual(usd_5m, 5.00)
        self.assertAlmostEqual(usd_1h, 8.00)

    def test_haiku_5_5_long_prompt_tier(self):
        short = pricing.estimate_usd("claude", "claude-haiku-5-5", in_tok=50_000)
        long = pricing.estimate_usd("claude", "claude-haiku-5-5", in_tok=200_000)
        self.assertAlmostEqual(short, 0.005)
        self.assertAlmostEqual(long, 200_000 * 0.50 / 1e6)

    def test_agy_rates(self):
        usd = pricing.estimate_usd("antigravity", "gemini-4-hydrogen-high", in_tok=1_000_000, out_tok=1_000_000)
        self.assertAlmostEqual(usd, 1.50 + 7.50)

    def test_settings_fallback_on_bad_config(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp) / "config.json"
            with mock.patch.object(pricing, "CONFIG_FILE", cfg):
                cfg.write_text('{"budgets": {"claude": "nope"}}', encoding="utf-8")
                self.assertEqual(pricing.load_settings()["budgets"], {"antigravity": 4.5, "claude": 4.5})
                cfg.write_text('{"daily_budget_usd": 10}', encoding="utf-8")  # legacy single budget
                self.assertEqual(pricing.load_settings()["budgets"], {"antigravity": 10.0, "claude": 10.0})
                cfg.write_text('{"budgets": {"antigravity": 2, "claude": 7}}', encoding="utf-8")
                s = pricing.load_settings()
                self.assertEqual(s["budgets"], {"antigravity": 2.0, "claude": 7.0})
                self.assertEqual(s["daily_budget_usd"], 9.0)

    def test_save_budgets_validates_and_persists(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp) / "config.json"
            cfg.write_text('{"daily_budget_usd": 4.5, "alert_thresholds": [0.5]}', encoding="utf-8")
            with mock.patch.object(pricing, "CONFIG_FILE", cfg):
                out = pricing.save_budgets({"claude": 12.345})
                self.assertEqual(out["budgets"], {"antigravity": 4.5, "claude": 12.35})
                saved = json.loads(cfg.read_text(encoding="utf-8"))
                self.assertNotIn("daily_budget_usd", saved)
                self.assertEqual(saved["alert_thresholds"], [0.5])
                for bad in ({"claude": 0}, {"claude": -1}, {"claude": "x"}, {"openai": 3}, {}, [1]):
                    with self.assertRaises(ValueError, msg=bad):
                        pricing.save_budgets(bad)

    def test_budget_alerts_fire_once_per_provider_per_day(self):
        alerts = pricing.BudgetAlerts()
        th = [0.8, 1.0]
        self.assertEqual(alerts.crossed("claude", 3.0, 4.5, th, today=DAY), [])
        self.assertEqual(alerts.crossed("claude", 3.7, 4.5, th, today=DAY), [0.8])
        self.assertEqual(alerts.crossed("claude", 3.9, 4.5, th, today=DAY), [])
        self.assertEqual(alerts.crossed("antigravity", 3.7, 4.5, th, today=DAY), [0.8])
        self.assertEqual(alerts.crossed("claude", 5.0, 4.5, th, today=DAY), [1.0])
        self.assertEqual(alerts.crossed("claude", 5.0, 4.5, th, today=date(2026, 12, 11)), [0.8, 1.0])

    def test_tray_tooltip_fits_windows_limit(self):
        spent, budgets = {"antigravity": 1.2, "claude": 5.0}, {"antigravity": 4.5, "claude": 4.5}
        text = pricing.tray_tooltip(spent, budgets, "16:02")
        self.assertEqual(text, "Today ~ $6.20 · 16:02\nAGY $1.20 / $4.50 · 27%\nClaude $5.00 / $4.50 · 111%")
        stale = pricing.tray_tooltip(spent, budgets, "16:02", stale=True)
        self.assertTrue(stale.startswith("Not updated · last read 16:02\n"))
        huge = pricing.tray_tooltip({"claude": 1e12}, {"antigravity": 1e5, "claude": 1e5}, "16:02")
        self.assertLessEqual(len(huge), pricing.TOOLTIP_MAX)

    def test_status_levels(self):
        th = [0.8, 1.0]
        self.assertEqual(pricing.status_level(3.0, 4.5, th), "ok")
        self.assertEqual(pricing.status_level(3.6, 4.5, th), "warn")
        self.assertEqual(pricing.status_level(4.5, 4.5, th), "over")
        budgets = {"antigravity": 4.5, "claude": 4.5}
        self.assertEqual(pricing.overall_status({"antigravity": 0, "claude": 3.7}, budgets, th), "warn")
        self.assertEqual(pricing.overall_status({"antigravity": 9, "claude": 3.7}, budgets, th), "over")


class ClaudeScanTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def scan(self, cache=None):
        return us.scan_claude(self.root, 0, DAY, DAY, cache)

    def test_same_request_in_two_files_counts_once(self):
        write(self.root / "D--PROYECTOS-Usage" / "a.jsonl", [claude_row("req_1"), claude_row("req_2")])
        write(self.root / "D--PROYECTOS-Usage" / "b.jsonl", [claude_row("req_1")])
        events = self.scan()
        self.assertEqual(sorted(e["req_id"] for e in events), ["req_1", "req_2"])

    def test_streamed_chunks_keep_last_row(self):
        write(self.root / "p" / "a.jsonl", [claude_row("req_1", out=5), claude_row("req_1", out=500)])
        events = self.scan()
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["out_tok"], 500)

    def test_subagent_label_uses_project(self):
        write(self.root / "D--PROYECTOS-Usage" / "sess" / "subagents" / "agent-1.jsonl", [claude_row("req_9")])
        (ev,) = self.scan()
        self.assertEqual(ev["conv_label"], "Usage:sess-a")

    def test_one_hour_cache_write_is_priced_at_2x(self):
        write(self.root / "p" / "a.jsonl", [claude_row("r", out=0, cw=1_000_000, cw_1h=1_000_000)])
        (ev,) = self.scan()
        expected = pricing.estimate_usd("claude", "claude-opus-5-5", in_tok=10, cache_write_1h_tok=1_000_000)
        self.assertAlmostEqual(ev["usd"], expected)

    def test_cache_hit_still_dedups_across_files(self):
        write(self.root / "p" / "a.jsonl", [claude_row("req_1")])
        write(self.root / "p" / "b.jsonl", [claude_row("req_1")])
        cache = us.ScanCache(self.root / "cache.json")
        self.assertEqual(len(self.scan(cache)), 1)
        self.assertEqual(len(self.scan(cache)), 1)  # second pass served from cache


class AntigravityScanTests(unittest.TestCase):
    def test_thinking_tokens_are_estimated(self):
        with tempfile.TemporaryDirectory() as tmp:
            brain = Path(tmp)
            rec = {
                "type": "PLANNER_RESPONSE", "created_at": TS, "model": "gemini-4-hydrogen-medium",
                "input_tokens": 100, "cache_read_tokens": 0, "output_tokens": 50, "thinking": "x" * 400,
            }
            write(brain / "conv-1234567890" / ".system_generated" / "logs" / "transcript.jsonl", [json.dumps(rec)])
            (ev,) = us.scan_antigravity(brain, 0, DAY, DAY)
            self.assertEqual(ev["think_tok"], 100)
            self.assertEqual(ev["conv_label"], "conv-123")


class MonthSummaryTests(unittest.TestCase):
    def ev(self, day: str, src: str, usd: float) -> dict:
        return {"day": day, "source": src, "usd": usd}

    def test_current_month_projection(self):
        events = [self.ev("2026-12-01", "claude", 10), self.ev("2026-12-10", "antigravity", 20),
                  self.ev("2026-11-30", "claude", 99)]
        m = us.month_summary(events, DAY, DAY, {"antigravity": 1.0, "claude": 2.0})
        self.assertEqual((m["month"], m["days_elapsed"], m["days_in_month"]), ("2026-12", 10, 31))
        self.assertEqual(m["spent"], {"antigravity": 20.0, "claude": 10.0, "total": 30.0})
        self.assertEqual(m["budgets"], {"antigravity": 31.0, "claude": 62.0, "total": 93.0})
        self.assertEqual(m["projected"]["total"], 93.0)

    def test_past_month_uses_all_days(self):
        m = us.month_summary([self.ev("2026-11-05", "claude", 30)], date(2026, 11, 5), DAY,
                             {"antigravity": 1.0, "claude": 1.0})
        self.assertEqual((m["days_elapsed"], m["days_in_month"]), (30, 30))
        self.assertEqual(m["projected"]["claude"], 30.0)

    def test_period_totals_exclude_month_only_days(self):
        rows = []
        for d, usd in (("2026-12-01", 50.0), ("2026-12-10", 2.0)):
            rows.append({"source": "claude", "day": d, "ts": f"{d}T15:00:00Z", "conv_id": "c", "conv_label": "c",
                         "model": "m", "in_tok": 0, "cache_write_tok": 0, "cache_read_tok": 0, "out_tok": 0,
                         "think_tok": 0, "usd": usd, "dt": None})
        fake_now = mock.MagicMock(wraps=us.datetime)
        fake_now.now.return_value = us.datetime(2026, 12, 10, 12, 0).astimezone()
        with mock.patch.object(us, "collect_events", return_value=rows), mock.patch.object(us, "datetime", fake_now):
            p = us.build_usage_payload(days=3)
        self.assertEqual(p["period_totals"]["est_usd"], 2.0)
        self.assertEqual(p["month"]["spent"]["claude"], 52.0)


class TrayIconTests(unittest.TestCase):
    def test_each_status_renders_distinct_badge(self):
        import tray_icon
        pixels = {s: tray_icon.icon_for(s).getpixel((52, 52)) for s in ("ok", "warn", "over", "stale")}
        self.assertEqual(len(set(pixels.values())), 4)
        self.assertEqual(tray_icon.icon_for("ok").size, (64, 64))


class ScanCacheTests(unittest.TestCase):
    def test_prunes_missing_and_only_saves_when_dirty(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "cache.json"
            path.write_text(json.dumps({"version": us.CACHE_VERSION, "files": {
                os.path.join(tmp, "gone.jsonl"): {"sig": "1:1", "events": []},
            }}), encoding="utf-8")
            cache = us.ScanCache(path)
            self.assertFalse(cache.dirty)
            cache.prune_missing()
            self.assertTrue(cache.dirty)
            cache.save_if_dirty()
            self.assertEqual(json.loads(path.read_text(encoding="utf-8"))["files"], {})
            mtime = path.stat().st_mtime_ns
            cache.save_if_dirty()  # nothing changed: no rewrite
            self.assertEqual(path.stat().st_mtime_ns, mtime)

    def test_old_format_is_discarded(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "cache.json"
            path.write_text(json.dumps({"C:\\old\\file.jsonl": {"sig": "1:1", "events": []}}), encoding="utf-8")
            cache = us.ScanCache(path)
            self.assertEqual(cache.files, {})
            self.assertTrue(cache.dirty)


class HttpSecurityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = us.UsageHTTPServer(("127.0.0.1", 0), us.UsageHandler)
        cls.port = cls.server.server_address[1]
        cls.shown = threading.Event()
        cls.server.on_show = cls.shown.set
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.patcher = mock.patch.object(us, "build_usage_payload", return_value={"ok": True})
        cls.patcher.start()

    @classmethod
    def tearDownClass(cls):
        cls.patcher.stop()
        cls.server.shutdown()
        cls.server.server_close()

    def request(self, method: str, path: str, headers: dict | None = None, body: bytes | None = None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        conn.request(method, path, body=body, headers=headers or {})
        resp = conn.getresponse()
        resp.body = resp.read()
        conn.close()
        return resp

    def test_settings_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.object(pricing, "CONFIG_FILE", Path(tmp) / "config.json"):
                body = json.dumps({"budgets": {"antigravity": 3, "claude": 6}}).encode()
                resp = self.request("POST", "/api/settings", {"Content-Type": "application/json"}, body)
                self.assertEqual(resp.status, 200)
                self.assertEqual(json.loads(resp.body)["budgets"], {"antigravity": 3.0, "claude": 6.0})
                resp = self.request("GET", "/api/settings")
                self.assertEqual(json.loads(resp.body)["daily_budget_usd"], 9.0)

    def test_autostart_toggle(self):
        with mock.patch.object(us.autostart, "set_enabled", return_value=True) as set_on, \
             mock.patch.object(us.autostart, "is_enabled", return_value=True):
            body = json.dumps({"autostart": True}).encode()
            resp = self.request("POST", "/api/settings", {"Content-Type": "application/json"}, body)
            self.assertEqual(resp.status, 200)
            self.assertTrue(json.loads(resp.body)["autostart"])
            set_on.assert_called_once_with(True)
            bad = json.dumps({"autostart": "yes"}).encode()
            resp = self.request("POST", "/api/settings", {"Content-Type": "application/json"}, bad)
            self.assertEqual(resp.status, 400)

    def test_settings_rejects_bad_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.object(pricing, "CONFIG_FILE", Path(tmp) / "config.json"):
                ok_body = json.dumps({"budgets": {"claude": 6}}).encode()
                # Form-style posts (what another website could send) are refused.
                resp = self.request("POST", "/api/settings", {"Content-Type": "text/plain"}, ok_body)
                self.assertEqual(resp.status, 400)
                resp = self.request("POST", "/api/settings", {"Content-Type": "application/json"}, b"{bad json")
                self.assertEqual(resp.status, 400)
                bad = json.dumps({"budgets": {"claude": -5}}).encode()
                resp = self.request("POST", "/api/settings", {"Content-Type": "application/json"}, bad)
                self.assertEqual(resp.status, 400)
                resp = self.request("POST", "/api/settings",
                                    {"Content-Type": "application/json", "Origin": "https://evil.example"}, ok_body)
                self.assertEqual(resp.status, 403)
                self.assertFalse((Path(tmp) / "config.json").exists())

    def test_usage_ok_without_cors_header(self):
        resp = self.request("GET", "/api/usage?days=7")
        self.assertEqual(resp.status, 200)
        self.assertIsNone(resp.getheader("Access-Control-Allow-Origin"))

    def test_foreign_origin_is_rejected(self):
        resp = self.request("GET", "/api/usage", {"Origin": "https://evil.example"})
        self.assertEqual(resp.status, 403)

    def test_cross_site_fetch_is_rejected(self):
        resp = self.request("GET", "/api/usage", {"Sec-Fetch-Site": "cross-site"})
        self.assertEqual(resp.status, 403)

    def test_dns_rebinding_host_is_rejected(self):
        resp = self.request("GET", "/api/usage", {"Host": f"evil.example:{self.port}"})
        self.assertEqual(resp.status, 403)

    def test_bad_params_return_400(self):
        self.assertEqual(self.request("GET", "/api/usage?days=abc").status, 400)
        self.assertEqual(self.request("GET", "/api/usage?source=x").status, 400)

    def test_show_requires_post(self):
        self.assertEqual(self.request("GET", "/api/show").status, 404)
        self.assertFalse(self.shown.is_set())
        self.assertEqual(self.request("POST", "/api/show").status, 200)
        self.assertTrue(self.shown.is_set())


if __name__ == "__main__":
    unittest.main()
