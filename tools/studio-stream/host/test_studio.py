import asyncio
import contextlib
import hashlib
import io
import os
import shutil
import subprocess
import unittest
from unittest.mock import AsyncMock, Mock

from aiohttp import ClientSession, WSServerHandshakeError, web
from aiortc import RTCConfiguration, RTCPeerConnection, RTCSessionDescription
from media import Capture
from playwright.async_api import async_playwright
from studio import HERE, Studio


class Lab:
    udid = None
    story = "browse"
    revision = "fixture"

    async def focus(self, story=None):
        self.udid = "synthetic"
        self.story = story or self.story

    async def release(self):
        self.udid = None

    def cached(self):
        return []

    def image(self):
        return getattr(self, "png", None)


class TestStudio(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        child = HERE / "fixture.py"
        self.capture = Capture(
            child,
            hashlib.sha256(child.read_bytes()).hexdigest(),
            HERE.parent / ".build/debug/CaptureBridge",
        )
        self.host = Studio(Lab(), self.capture)

    async def test_stop_during_boot(self):
        started = asyncio.Event()

        async def boot(story):
            started.set()
            await asyncio.Event().wait()

        self.host.device.focus = boot
        self.host.device.cleanup = AsyncMock()
        async with asyncio.timeout(3):
            preparing = asyncio.create_task(self.host.focus())
            await started.wait()
            self.host.request_stop()
            await preparing
        self.host.device.cleanup.assert_awaited_once()
        self.assertIsNone(self.host.job)
        self.assertIsNone(self.host.pair(Mock(), self.host.ticket))

    async def test_focus_failure_is_reported(self):
        self.host.device.focus = AsyncMock(
            side_effect=ValueError("invalid simulator image")
        )
        self.host.device.cleanup = AsyncMock()
        with contextlib.redirect_stderr(io.StringIO()) as err:
            await self.host.focus("lost")
        self.host.device.cleanup.assert_awaited_once()
        self.assertEqual(self.host.mode, "Screenshot")
        self.assertIsNone(self.host.job)
        self.assertIn(
            "focus failed: ValueError: invalid simulator image", err.getvalue()
        )

    async def test_roles(self):
        h = self.host
        ticket = h.ticket
        a = h.pair(Mock(), ticket)
        self.assertIsNone(h.pair(Mock(), ticket))
        b = h.pair(Mock(), h.ticket)
        self.assertIs(h.owner, a)
        h.focus = Mock(side_effect=AssertionError)
        for viewer, epoch in ((b, 0), (a, -1)):
            await h.handle(viewer, {"type": "story", "story": "lost", "epoch": epoch})
        await h.handle(a, {"type": "story", "story": "shell", "epoch": 0})
        a.expires = 0
        await h.handle(a, {"type": "story", "story": "lost", "epoch": 0})
        h.deadline = 0
        self.assertIsNone(h.pair(Mock(), h.ticket))

    def test_rotation_cancel_keyboard(self):
        c = self.capture
        c.send = Mock()
        for width, height in [(400, 800), (800, 400)]:
            c.geometry = (width, height, 2 * width, 2 * height)
            for action in ("down", "move", "cancel"):
                c.input({"type": "touch", "action": action, "x": 0.5, "y": 1})
            c.send.assert_called_with(
                {"type": "touch", "action": "up", "x": (width - 1) / 2, "y": height - 1}
            )
            self.assertIsNone(c.touch)
        c.input({"type": "key", "usage": 4, "shift": True})
        c.input({"type": "key", "usage": 999})
        c.send.assert_called_with({"type": "key", "usage": 4, "shift": True})

    async def serve(self):
        h = self.host
        runner = web.AppRunner(h.app(), shutdown_timeout=2)
        await runner.setup()
        self.addAsyncCleanup(runner.cleanup)
        self.addAsyncCleanup(h.stop_capture)
        await web.TCPSite(runner, "127.0.0.1", 0).start()
        h.origin = "http://127.0.0.1:" + str(runner.addresses[0][1])
        return h

    async def test_reload_reclaims_grant(self):
        h = await self.serve()
        async with ClientSession() as client, asyncio.timeout(20):
            url = h.origin + "/session"
            old = await client.ws_connect(url, origin=h.origin)
            await old.send_str(h.ticket)
            grant = (await old.receive_json())["token"]
            await old.receive_json()
            async with client.ws_connect(url, origin=h.origin) as new:
                await new.send_str(grant)
                await asyncio.sleep(0.3)
                await old.close()
                paired = await new.receive_json()
                self.assertEqual(paired["type"], "paired")
                self.assertTrue((await new.receive_json())["owner"])
                async with client.ws_connect(url, origin=h.origin) as copy:
                    await copy.send_str(paired["token"])
                    closed = await copy.receive()
                    self.assertEqual(closed.type, web.WSMsgType.CLOSE)
                    self.assertEqual(closed.data, 4001)

    async def test_rtc(self):
        asyncio.get_running_loop().set_debug(False)
        h = await self.serve()
        async with ClientSession() as client, asyncio.timeout(120):
            url = h.origin + "/session"
            with self.assertRaises(WSServerHandshakeError):
                await client.ws_connect(url, origin="https://example.invalid")
            async with client.ws_connect(url, origin=h.origin) as ws:
                await ws.send_str(h.ticket)
                token = (await ws.receive_json())["token"]
                state = await ws.receive_json()
                await ws.send_json({"type": "focus", "epoch": state["epoch"]})

                async def receive():
                    while True:
                        msg = await ws.receive()
                        if msg.type != web.WSMsgType.TEXT:
                            self.assertEqual(msg.type, web.WSMsgType.BINARY)
                            continue
                        event = msg.json()
                        if event["type"] == "offer":
                            break
                    pc = RTCPeerConnection(RTCConfiguration(iceServers=[]))
                    self.addAsyncCleanup(pc.close)
                    await pc.setRemoteDescription(
                        RTCSessionDescription(sdp=event["sdp"], type="offer")
                    )
                    await pc.setLocalDescription(await pc.createAnswer())
                    await ws.send_json(
                        {
                            "type": "answer",
                            "attachment": event["attachment"],
                            "sdp": pc.localDescription.sdp,
                            "epoch": event["epoch"],
                        }
                    )
                    frame = await pc.getReceivers()[0].track.recv()
                    self.assertEqual((frame.width, frame.height), (320, 640))
                    return event["epoch"]

                epoch = await receive()
                self.capture.send = Mock(wraps=self.capture.send)
                key = {"type": "key", "usage": 4, "epoch": epoch}
                await ws.send_json({**key, "usage": 5, "attachment": "stale"})
                await ws.send_json({**key, "attachment": h.owner.attachment})
                await asyncio.sleep(0.3)
                self.capture.send.assert_any_call(
                    {"type": "key", "usage": 4, "shift": False}
                )
                self.assertNotIn(
                    {"type": "key", "usage": 5, "shift": False},
                    [call.args[0] for call in self.capture.send.call_args_list],
                )
                old = self.capture.child
                old.kill()
                self.assertGreater(await receive(), epoch)
                self.assertIsNot(old, self.capture.child)
                await ws.send_json({"type": "visibility", "visible": False})
                while h.capture.child:
                    await asyncio.sleep(0.05)
                await ws.send_json({"type": "visibility", "visible": True})
                await receive()
            while h.viewers:
                await asyncio.sleep(0.05)
            async with client.ws_connect(url, origin=h.origin) as ws:
                await ws.send_str(token)
                self.assertEqual((await ws.receive_json())["type"], "paired")
                await receive()

    async def test_geometry_barrier(self):
        # Send a real second handshake over the dedicated display pipe.
        # An old peer must never receive data from the new orientation.
        events, log = os.pipe()
        try:
            bridge = await asyncio.create_subprocess_exec(
                self.capture.bridge,
                str(events),
                pass_fds=(events,),
                stdin=-1,
                stdout=-1,
                stderr=-1,
            )
            async with asyncio.timeout(10):
                os.write(
                    log,
                    b'{"protocol":3,"ready":true,"width":160,"height":320,"encoded_width":320,"encoded_height":640}\n',
                )
                self.assertIn(b'"width":160', await bridge.stderr.readline())
                self.assertEqual(
                    await bridge.stderr.readline(), b'{"type":"keyframe"}\n'
                )
                os.write(
                    log,
                    b'{"protocol":3,"ready":true,"width":320,"height":160,"encoded_width":640,"encoded_height":320}\n',
                )
                self.assertEqual(await bridge.wait(), 2)
        finally:
            os.close(log)
            os.close(events)

    async def test_browser_fallback(self):
        h = await self.serve()
        self.capture.digest = "unapproved"
        h.device.png = await asyncio.to_thread(
            subprocess.check_output,
            [
                "ffmpeg",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x640",
                "-frames:v",
                "1",
                "-threads",
                "1",
                "-f",
                "image2pipe",
                "-vcodec",
                "png",
                "-",
            ],
        )
        async with async_playwright() as pw:
            browser = await pw.chromium.launch(executable_path=shutil.which("chromium"))
            page = await browser.new_page()
            await page.goto(h.origin + "/#" + h.ticket)
            await page.click("#focus")
            await page.get_by_text("Reconnecting", exact=True).wait_for()
            await page.get_by_text("Screenshot", exact=True).wait_for()
            await page.locator("img").wait_for()
            if out := os.getenv("STUDIO_ARTIFACT"):
                await page.screenshot(path=out)
            other = await browser.new_page()
            await other.goto(h.origin + "/#" + h.ticket)
            await other.get_by_text("Read-only observer", exact=False).wait_for()
            self.assertTrue(await other.is_disabled("#focus"))
            await other.close()
            await page.reload()
            await page.click('[data-story="lost"]')
            await page.get_by_text("lost · fixture", exact=True).wait_for()
            self.assertEqual(h.device.story, "lost")
            h.activity = -500
            await h.tick()
            self.assertIsNone(h.device.udid)
            await browser.close()
