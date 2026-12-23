import asyncio
import contextlib
import fcntl
import json
import os
import secrets
import sys
import time
from pathlib import Path

from aiohttp import web
from aiortc import RTCSessionDescription
from device import STORIES, Device, run
from media import Capture, Video, offer

HERE = Path(__file__).parent
IDLE = 120
RECLAIM = 3


class Viewer:
    def __init__(self, ws, token, expires):
        self.ws, self.token, self.expires = ws, token, expires
        self.label = secrets.token_hex(3)
        self.visible = True
        self.fallback = False
        self.pc = None
        self.track = None
        self.attachment = None

    async def close_video(self):
        if self.pc:
            await self.pc.close()
            self.pc = self.track = self.attachment = None


class Studio:
    def __init__(self, device, capture):
        self.device, self.capture = device, capture
        self.viewers = set()
        self.owner = self.job = None
        self.resume_video = False
        self.grants = {}
        self.lock = asyncio.Lock()
        self.stopping = False
        self.preparing = None
        self.mode = "Screenshot"
        self.epoch = 0
        self.activity = time.monotonic()
        self.rotate()

    def request_stop(self):
        self.stopping = True
        self.capture.cancel()
        if self.preparing:
            self.preparing.cancel()

    def rotate(self):
        self.ticket = secrets.token_urlsafe()
        self.deadline = time.monotonic() + 60

    def pair(self, ws, token):
        now = time.monotonic()
        if (
            self.stopping
            or not isinstance(token, str)
            or not token.isascii()
            or len(self.viewers) >= 6
        ):
            return None
        if secrets.compare_digest(token, self.ticket) and now < self.deadline:
            expiry = now + 900
            self.rotate()
        else:
            expiry = self.grants.get(token, 0)
            if expiry <= now or any(v.token == token for v in self.viewers):
                return None
            del self.grants[token]
        fresh = secrets.token_urlsafe()
        self.grants[fresh] = expiry
        viewer = Viewer(ws, fresh, expiry)
        self.viewers.add(viewer)
        if len(self.viewers) == 1:
            self.owner = viewer
        return viewer

    async def state(self, viewer):
        if viewer.ws.closed:
            return
        geometry = (
            self.capture.geometry
            if self.mode == "Streaming" and not viewer.fallback
            else None
        )
        await viewer.ws.send_json(
            {
                "type": "state",
                "mode": "Screenshot" if viewer.fallback else self.mode,
                "geometry": geometry,
                "epoch": self.epoch,
                "revision": self.device.revision,
                "story": self.device.story,
                "owner": self.owner is viewer,
                "available": self.owner is None,
                "label": viewer.label,
                "cached": [] if self.device.udid else self.device.cached(),
            }
        )
        if not geometry and (self.mode == "Screenshot" or viewer.fallback):
            image = self.device.image()
            if image:
                await viewer.ws.send_bytes(image)
        if geometry and viewer.visible and not viewer.pc:
            viewer.attachment = secrets.token_hex(12)
            viewer.track = Video(self.capture.send)
            viewer.pc = await offer(viewer.track)
            await viewer.ws.send_json(
                {
                    "type": "offer",
                    "attachment": viewer.attachment,
                    "revision": self.device.revision,
                    "epoch": self.epoch,
                    "sdp": viewer.pc.localDescription.sdp,
                }
            )
            self.capture.send({"type": "keyframe"})

    async def broadcast(self):
        for v in list(self.viewers):
            try:
                await asyncio.wait_for(self.state(v), 3)
            except (TimeoutError, ConnectionError):
                await v.ws.close()

    async def invalidate(self, mode):
        self.capture.cancel()
        self.epoch += 1
        self.mode = mode
        for v in self.viewers:
            await v.close_video()
            v.fallback = False
        await self.broadcast()

    async def stop_capture(self):
        if self.job:
            job, self.job = self.job, None
            job.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await job

    def deliver(self, pts, key, data):
        for v in self.viewers:
            if v.track and v.visible:
                v.track.push(pts, key, data)

    async def pump(self):
        failures = 0
        while failures < 3:
            started = time.monotonic()
            try:
                ready = asyncio.Event()

                def frame(pts, key, data, ready=ready):
                    if self.mode != "Streaming" and key:
                        ready.set()
                    self.deliver(pts, key, data)

                async with asyncio.TaskGroup() as tasks:
                    tasks.create_task(self.capture.stream(self.device.udid, frame))
                    async with asyncio.timeout(26):
                        await ready.wait()
                    async with self.lock:
                        self.mode = "Streaming"
                        await self.broadcast()
            except (ExceptionGroup, TimeoutError):
                if self.job is not asyncio.current_task():
                    return
                # A stable run replenishes the restart budget. Orientation
                # changes also restart the process to flush both pipes.
                if ready.is_set() and time.monotonic() - started > 10:
                    failures = 0
                failures += 1
                async with self.lock:
                    await self.invalidate(
                        "Reconnecting" if failures < 3 else "Screenshot"
                    )
                if failures < 3:
                    await asyncio.sleep(0.5 * failures)

    async def focus(self, story=None):
        await self.stop_capture()
        self.resume_video = False
        await self.invalidate("Restoring")
        if self.stopping:
            return
        self.preparing = asyncio.create_task(self.device.focus(story))
        try:
            async with asyncio.timeout(240):
                await self.preparing
        except asyncio.CancelledError:
            await self.device.cleanup()
            if not self.stopping:
                raise
            return
        except (OSError, TimeoutError, ValueError, RuntimeError) as error:
            print(
                f"studio: focus failed: {type(error).__name__}: {error}",
                file=sys.stderr,
                flush=True,
            )
            await self.device.cleanup()
            await self.invalidate("Screenshot")
            return
        finally:
            self.preparing = None
        self.activity = time.monotonic()
        await self.invalidate("Screenshot")
        if self.stopping:
            return
        self.resume_video = True
        self.job = asyncio.create_task(self.pump())

    async def handle(self, v, m):
        now = time.monotonic()
        if self.stopping or now >= v.expires or v not in self.viewers:
            return
        kind = m.get("type")
        if kind == "visibility" and type(m.get("visible")) is bool:
            v.visible = m["visible"]
            if not v.visible:
                if self.owner is v:
                    self.capture.cancel()
                await v.close_video()
                if not any(w.visible for w in self.viewers):
                    await self.stop_capture()
                    await self.invalidate("Screenshot")
            elif self.resume_video and self.device.udid and self.job is None:
                self.job = asyncio.create_task(self.pump())
                await self.state(v)
            else:
                await self.state(v)
            return
        if not v.visible or m.get("epoch") != self.epoch:
            return
        if kind in ("answer", "retry", "fallback", "touch", "key") and (
            not v.attachment or m.get("attachment") != v.attachment
        ):
            return
        if (
            kind == "answer"
            and isinstance(m.get("sdp"), str)
            and v.pc
            and v.pc.signalingState == "have-local-offer"
        ):
            # Only the browser initiates ICE checks against our loopback
            # candidate. Never dial a client-supplied network destination.
            sdp = (
                "\r\n".join(
                    line
                    for line in m["sdp"].splitlines()
                    if not line.startswith(("a=candidate:", "a=end-of-candidates"))
                )
                + "\r\n"
            )
            await v.pc.setRemoteDescription(
                RTCSessionDescription(sdp=sdp, type="answer")
            )
            self.capture.send({"type": "keyframe"})
        elif kind == "claim" and self.owner is None:
            self.owner = v
            await self.broadcast()
        elif kind in ("retry", "fallback"):
            if v is self.owner:
                self.capture.cancel()
            v.fallback = kind == "fallback"
            await v.close_video()
            await self.state(v)
        elif self.owner is v:
            if kind == "release":
                self.capture.cancel()
                self.owner = None
                await self.broadcast()
            elif kind == "browse" and self.device.browse(m.get("story")):
                await self.invalidate("Screenshot")
            elif kind == "focus":
                await self.focus()
            elif (
                kind == "story"
                and isinstance(m.get("story"), str)
                and m["story"] in STORIES
            ):
                await self.focus(m["story"])
            elif (
                kind in ("touch", "key")
                and self.mode == "Streaming"
                and v.pc
                and v.pc.connectionState == "connected"
            ):
                self.capture.input(m)
                self.activity = now

    async def remove(self, v):
        self.viewers.discard(v)
        if self.owner is v:
            self.capture.cancel()
            self.owner = None
        await v.close_video()
        if not any(w.visible for w in self.viewers):
            await self.stop_capture()
            await self.invalidate("Screenshot")
        else:
            await self.broadcast()

    async def socket(self, request):
        if (
            request.headers.get("Origin") != self.origin
            or request.host != self.origin[7:]
        ):
            raise web.HTTPForbidden()
        ws = web.WebSocketResponse(heartbeat=60, max_msg_size=65536)
        await ws.prepare(request)
        v = None
        try:
            token = await ws.receive_str(timeout=5)
            # A reload can reconnect before the old socket's close arrives.
            # Let that holder leave. A duplicated tab is still refused.
            deadline = time.monotonic() + RECLAIM
            while (
                any(w.token == token for w in self.viewers)
                and time.monotonic() < deadline
            ):
                await asyncio.sleep(0.1)
            async with self.lock:
                v = self.pair(ws, token)
                if not v:
                    await ws.close(code=4001)
                    return ws
                await ws.send_json({"type": "paired", "token": v.token})
                await self.state(v)
                if self.resume_video and self.device.udid and self.job is None:
                    self.job = asyncio.create_task(self.pump())
            async for msg in ws:
                if msg.type != web.WSMsgType.TEXT:
                    break
                payload = json.loads(msg.data)
                if not isinstance(payload, dict):
                    break
                async with self.lock:
                    await self.handle(v, payload)
        except (ValueError, TypeError, KeyError, ConnectionError, TimeoutError):
            pass
        finally:
            if v:
                async with self.lock:
                    await self.remove(v)
        return ws

    async def release(self):
        self.resume_video = False
        await self.stop_capture()
        await self.invalidate("Saving")
        try:
            await self.device.release()
        finally:
            await self.invalidate("Screenshot")

    async def tick(self):
        now = time.monotonic()
        if now >= self.deadline:
            self.rotate()
        self.grants = {t: e for t, e in self.grants.items() if e > now}
        for v in list(self.viewers):
            if now >= v.expires:
                await v.ws.close(code=4001)
        if self.lock.locked():
            return
        async with self.lock:
            if self.device.udid and now - self.activity >= IDLE:
                await self.release()

    def app(self):
        app = web.Application()

        async def page(request):
            if request.host != self.origin[7:]:
                raise web.HTTPForbidden()
            return web.FileResponse(
                HERE / request.match_info.get("file", "index.html"),
                headers={
                    "Cache-Control": "no-store",
                    "Referrer-Policy": "no-referrer",
                    "Content-Security-Policy": "default-src 'self'; connect-src "
                    + self.origin.replace("http:", "ws:")
                    + "; img-src blob:; frame-ancestors 'none'; base-uri 'none'",
                },
            )

        app.router.add_get("/", page)
        app.router.add_get("/{file:studio[.](?:js|css)}", page)
        app.router.add_get("/session", self.socket)
        return app


async def main(config):
    os.umask(0o077)
    root = Path.home() / "Library/Application Support/MeridianStudio"
    root.mkdir(parents=True, exist_ok=True)
    lock = (root / "lock").open("w")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    device = Device(root, Path(config["app"]), config["runtime"])
    await device.cleanup()
    capture = Capture(
        Path(config["helper"]),
        config["sha256"],
        HERE.parent / ".build/release/CaptureBridge",
    )
    studio = Studio(device, capture)
    runner = web.AppRunner(studio.app(), access_log=None, shutdown_timeout=2)
    await runner.setup()
    site = web.TCPSite(runner, "127.0.0.1", 0)
    await site.start()
    studio.origin = "http://127.0.0.1:" + str(runner.addresses[0][1])
    stop = asyncio.Event()
    loop = asyncio.get_running_loop()

    def stop_local():
        loop.remove_reader(sys.stdin)
        studio.request_stop()
        stop.set()

    loop.add_reader(sys.stdin, stop_local)
    try:
        while not stop.is_set():
            await studio.tick()
            ids = [os.getpid()] + [p.pid for p in (capture.child, capture.decoder) if p]
            usage = await run(
                "/bin/ps", "-o", "pid=,pcpu=,rss=", "-p", ",".join(map(str, ids))
            )
            rows = [line.split() for line in usage.decode().splitlines()]
            resources = " · ".join(
                f"{pid} {cpu}% {int(kb) // 1024} MiB" for pid, cpu, kb in rows
            )
            print(
                json.dumps(
                    {
                        "story": device.story,
                        "controller": studio.owner.label if studio.owner else "Free",
                        "device": device.udid or "No device leased",
                        "mode": studio.mode,
                        "resources": resources,
                        "url": studio.origin + "/#" + studio.ticket,
                    }
                ),
                flush=True,
            )
            with contextlib.suppress(TimeoutError):
                await asyncio.wait_for(stop.wait(), 1)
    finally:
        studio.request_stop()
        await site.stop()
        for v in list(studio.viewers):
            await v.ws.close()
        async with studio.lock:
            await studio.release()
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(main(json.loads(Path(sys.argv[1]).read_text())))
