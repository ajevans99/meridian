"""Fault injections at the controller, SQLite/UniFFI and IndexedDB/WASM barriers."""
from copy import deepcopy
import json
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory
import unittest
from uuid import uuid4

from studio_link import browser_page, drive, host, script, web


class LinkedTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.browser = browser_page()
        cls.page = cls.browser.__enter__()
        cls.addClassCleanup(cls.browser.__exit__, None, None, None)

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.directory = Path(tmp.name)
        self.session = uuid4().hex
        self.steps = script(self.session)
        self.report = dict(inputs=[], frames=[])

    def swift(self, message):
        return host(self.directory, self.session, message)

    def chromium(self, message):
        return web(self.page, self.session, message)

    def pair(self, message):
        return self.swift(message), self.chromium(message)

    def test_malformed_and_echoed_commands(self):
        first = self.steps[0]
        for change in (dict(version=2), dict(session=uuid4().hex), dict(sequence=2),
                       dict(generation=3), dict(action="deliver")):
            self.assertEqual(self.pair(first | change), (None, None))
        self.assertTrue(all(self.pair(first)))
        self.assertEqual(self.pair(first), (None, None))
        self.assertTrue(all(self.pair(self.steps[1])))

    def mailbox(self, replacement=None):
        with sqlite3.connect(self.directory / "mailbox.sqlite") as db:
            old = db.execute("SELECT body FROM snapshot WHERE id=1").fetchone()[0]
            if replacement:
                db.execute("UPDATE snapshot SET body=? WHERE id=1", (replacement[0],))
        web_old = self.page.evaluate("""async ([name, value]) => {
            const {IndexedJournal} = await import('./dist/journal.js');
            const box = new IndexedJournal(name);
            const old = await box.read();
            if (value) await box.write(value);
            return old;
        }""", [f"studio-{self.session}-mailbox", replacement and replacement[1]])
        return old, web_old

    def test_stale_purchase_reply_after_restore_and_fork(self):
        for message in self.steps[:2]:
            self.assertTrue(all(self.pair(message)))
        lost = self.mailbox()
        self.assertTrue(all(self.pair(self.steps[2])))
        self.page.reload()
        self.page.wait_for_function("performance.getEntriesByName('lab-ready').length > 0")
        for index in (4, 7):
            pending = self.pair(self.steps[index - 1])
            self.assertEqual([f["screen"]["stage"] for f in pending], ["pending"] * 2)
            current = self.mailbox(lost)
            # Same purchase ID and result, different generation and sequence.
            self.assertEqual(json.loads(lost[0])["reply"], json.loads(current[0])["reply"])
            self.assertEqual(self.pair(self.steps[index]), (None, None))
            self.assertEqual(self.page.locator("#booking").get_attribute("data-sequence"), str(index))
            self.mailbox(current)
            for frame in self.pair(self.steps[index]):
                self.assertEqual(frame["screen"]["stage"], "confirmed")
            if index == 4:
                for frame in self.pair(self.steps[5]):
                    self.assertEqual(frame["authority"], "")
                    self.assertEqual(frame["screen"]["stage"], "selected")

    def test_first_mismatch_stops_before_purchase(self):
        def drift(message):
            frame = self.chromium(message)
            frame["screen"]["snapshot"] = '{"private":"never log"}'
            return frame

        with self.assertRaisesRegex(ValueError, "frame 1: snapshot differs$"):
            drive(self.steps, self.swift, drift, self.report)
        self.assertEqual(self.report, dict(inputs=self.steps[:1], frames=[]))
        self.assertTrue(all(self.pair(self.steps[1])))

    def test_stale_render_after_restore(self):
        frames = []

        def echo(message):
            frames.append(self.chromium(message))
            return deepcopy(frames[1] if message["sequence"] == 4 else frames[-1])

        with self.assertRaisesRegex(ValueError, "frame 4: missing or stale web"):
            drive(self.steps, self.swift, echo, self.report)
        self.assertEqual(len(frames), 4)
        self.assertEqual(len(self.report["frames"]), 3)

    def test_recovery_and_successful_branch(self):
        drive(self.steps, self.swift, self.chromium, self.report)
        rows = self.report["frames"]
        self.assertEqual([r["operation"] for r in rows if r["operation"]],
                         ["purchase", "query", "purchase"])
        self.assertNotIn("snapshot", json.dumps(self.report))
        for name in ("baseline", "fork"):
            with sqlite3.connect(self.directory / f"{name}.sqlite") as db:
                self.assertTrue(json.loads(db.execute("SELECT body FROM snapshot").fetchone()[0])["confirmed"])


if __name__ == "__main__":
    unittest.main()
