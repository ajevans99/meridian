import json
import plistlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from device import BUNDLE, Device

UDID = "ABCD1234-1234-1234-1234-123456789ABC"


class DeviceTest(unittest.IsolatedAsyncioTestCase):
    async def test_idle_restore_and_cleanup(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            app = root / "Lab.app"
            app.mkdir()
            (app / "Info.plist").write_bytes(
                plistlib.dumps(
                    {"CFBundleIdentifier": BUNDLE, "DTPlatformName": "iphonesimulator"}
                )
            )
            data = root / "data"
            (data / "Documents").mkdir(parents=True)
            store = data / "Library/Application Support/session.sqlite"
            store.parent.mkdir(parents=True)
            devices = [{"name": "other", "udid": "unowned"}]
            calls = []

            async def sim(command, *args):
                calls.append(command)
                if command == "create":
                    devices.append({"name": args[0], "udid": UDID})
                    return UDID.encode()
                if command == "list":
                    return json.dumps({"devices": {"fixture": devices}}).encode()
                self.assertEqual(args[0], UDID)
                if command == "delete":
                    devices.pop()
                if command == "get_app_container":
                    return str(data).encode()
                if command == "launch":
                    (data / "Documents/studio-ready").write_text(args[3] + " browsing")
                if command == "io":
                    Path(args[-1]).write_bytes(b"\x89PNG\r\n\x1a\nfixture")
                    return b""

            with patch("device.sim", sim):
                lab = Device(root, app, "fixture")
                await lab.focus()
                self.assertEqual(
                    (data / "Documents/studio-ready").read_text(),
                    lab.revision + " browsing",
                )
                store.write_bytes(b"synthetic")
                await lab.release()
                self.assertEqual(len(devices), 1)
                store.unlink()
                restored = Device(root, app, "fixture")
                self.assertTrue(restored.image())
                self.assertTrue(restored.browse("browse"))
                self.assertFalse(restored.browse("../other"))
                self.assertIsNone(Device(root, app, "other").image())
                self.assertEqual(calls.count("create"), 1)
                await restored.focus()
                self.assertEqual(store.read_bytes(), b"synthetic")
                await Device(root, app, "fixture").cleanup()
                self.assertEqual(devices, [{"name": "other", "udid": "unowned"}])
