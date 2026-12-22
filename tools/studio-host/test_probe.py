import asyncio
import io
import os
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import probe


class ProbeTests(unittest.TestCase):
    def test_physical_peak_excludes_helper_and_signed_swap(self):
        rows = [dict(phase=phase, tree={"bytes": size}, helperBytes=200, swapBytes=10)
                for phase, size in [("during-launch", 100), ("unknown", 30), ("confirmed", 20)]]
        summary = probe.summarize(rows, 20)
        self.assertEqual(summary["peakBytes"], 100)
        self.assertEqual(summary["peakHelperBytes"], 200)
        self.assertEqual(summary["swapDeltaBytes"], -10)
        self.assertEqual(summary["settled"]["unknown"]["tree"]["bytes"], 30)
        with self.assertRaises(ValueError):
            probe.summarize(rows[:2], 20)

    def test_browser_statistics(self):
        start = dict(ms=100, bytes=200, frames=2, dropped=1)
        end = dict(ms=60100, bytes=60200, frames=10, dropped=3)
        interval = probe.traffic(start, end)
        self.assertEqual(interval, dict(ms=60000, bytes=60000, bps=8000, frames=8, dropped=2))
        with self.assertRaises(ValueError):
            probe.traffic(start, start)
        result = probe.latency(list(range(20, 0, -1)))
        self.assertEqual((result["count"], result["p50"], result["p95"]), (20, 10, 19))

    def test_invalid_meter_and_swap(self):
        with patch.object(probe, "command", return_value=b"total = 1G used = 2.50M free = 0M"):
            self.assertEqual(probe.swap(), 2621440)
        with patch.object(probe, "command", return_value=b'{"bytes": 0}'):
            with self.assertRaises(ValueError):
                probe.sample("meter", "id", "unknown")

    def test_real_snapshot_reader_with_synthetic_databases(self):
        ui = object.__new__(probe.UI)
        ui.call = lambda _: '''<App>
            <Text visible="true" label="Your booking is confirmed"/>
            <Button type="XCUIElementTypeButton" visible="true" enabled="true" label="Simulate local data loss"/>
            </App>'''
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            support = root / "Library" / "Application Support"
            support.mkdir(parents=True)
            for name, body in [("session", dict(stage="confirmed", draft="12A", confirmed=True)),
                               ("world", dict(remote=False, decision="confirmed"))]:
                db = sqlite3.connect(support / (name + ".sqlite"))
                db.execute("CREATE TABLE snapshot (id INTEGER, body BLOB)")
                db.execute("INSERT INTO snapshot VALUES (1, ?)", (json.dumps(body).encode(),))
                db.commit()
                db.close()
            self.assertEqual(len(ui.observe(root, "confirmed")["snapshot"]), 64)
            with self.assertRaises(ValueError):
                ui.observe(root, "unknown")


@unittest.skipUnless(os.getenv("STUDIO_CHROMIUM"), "optional browser smoke")
class ViewerTests(unittest.IsolatedAsyncioTestCase):
    async def test_fresh_browser_frame(self):
        from playwright.async_api import async_playwright
        async with async_playwright() as playwright:
            browser = await playwright.chromium.launch(executable_path=os.environ["STUDIO_CHROMIUM"])
            try:
                page = await browser.new_page()
                await page.expose_function("capture", lambda: (
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8"
                    "/x8AAwMCAO+jRZkAAAAASUVORK5CYII="))
                clicks = []
                await page.expose_function("nativeSwitch", lambda i: clicks.append(i))
                await page.evaluate(probe.VIEWER)
                self.assertGreater(await page.evaluate("transition(0)"), 0)
                self.assertEqual(clicks, [0])
                self.assertGreater(await page.evaluate("stats.frames"), 0)
            finally:
                await browser.close()


class ExperimentTests(unittest.IsolatedAsyncioTestCase):
    async def test_off_trace_and_summary(self):
        ui = Mock()
        ui.mobile.return_value = 1
        ui.observe.return_value = dict(snapshot="fixture", actions=["check"], accessibility="labels")
        commands = "ready launch-unknown marker-unknown unknown terminated launch-confirmed marker-confirmed confirmed finish"
        source = io.StringIO(commands.replace(" ", "\n") + "\n")

        def sample(_, device, phase):
            self.assertEqual(device, "fixture")
            return dict(phase=phase, tree={"bytes": 1024}, helperBytes=512, pressure=1, swapBytes=10)

        sleep = asyncio.sleep
        output = io.StringIO()
        with (tempfile.TemporaryDirectory() as directory,
              patch("sys.stdin", source), patch("sys.stdout", output),
              patch.object(probe, "swap", return_value=30), patch.object(probe, "sample", sample),
              patch.object(asyncio, "sleep", lambda _: sleep(.001))):
            root = Path(directory)
            cell = root / "1-stock-off"
            cell.mkdir()
            await probe.experiment("fixture", cell, root, "meter", False, ui, None)
            result = json.loads((cell / "evidence.json").read_text())
            self.assertEqual(result["resources"]["swapDeltaBytes"], -20)
            self.assertTrue(result["terminated"] and result["recovered"])
            self.assertEqual([c.args[0] for c in ui.switch.call_args_list], [0, 1] * 5)
            self.assertNotIn("inputToVisible", result)
            with self.assertRaises(ValueError):
                probe.summary(root)
            (root / "COMPLETE").touch()
            (root / "matrix.json").write_text('[{"cell":"1-stock-off","parity":"pass"}]')
            probe.summary(root)
            self.assertTrue(output.getvalue().endswith(",,,,,,,pass\n"))
