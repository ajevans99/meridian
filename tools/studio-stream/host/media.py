import asyncio
import hashlib
import json
import os
import struct
from fractions import Fraction

import aioice.ice
import av
from aiortc import MediaStreamTrack, RTCConfiguration, RTCPeerConnection, RTCRtpSender
from aiortc.mediastreams import MediaStreamError
from device import run

# This dedicated local process must never bind media sockets on LAN interfaces.
# aioice skips loopback by default. Pin the discovery hook with the dependency.
aioice.ice.get_host_addresses = lambda **kwargs: ["127.0.0.1"]


class Video(MediaStreamTrack):
    kind = "video"

    def __init__(self, request):
        super().__init__()
        self.slot = asyncio.Queue(1)
        self.waiting = True
        self.request = request

    def push(self, pts, key, data):
        if self.slot.full():
            self.slot.get_nowait()
            if not key and not self.waiting:
                self.request({"type": "keyframe"})
            self.waiting = True
        if key:
            self.waiting = False
        if not self.waiting:
            self.slot.put_nowait((pts, data))

    async def recv(self):
        if self.readyState != "live":
            raise MediaStreamError
        pts, data = await self.slot.get()
        packet = av.Packet(data)
        packet.pts, packet.time_base = pts, Fraction(1, 1000000)
        return packet


async def offer(track):
    pc = RTCPeerConnection(RTCConfiguration(iceServers=[]))
    try:
        sender = pc.addTransceiver(track, direction="sendonly")
        sender.setCodecPreferences(
            [
                c
                for c in RTCRtpSender.getCapabilities("video").codecs
                if c.mimeType == "video/H264"
            ]
        )
        await pc.setLocalDescription(await pc.createOffer())
        return pc
    except BaseException:
        await pc.close()
        raise


async def reap(proc):
    if proc is None:
        return
    if proc.stdin:
        proc.stdin.close()
    try:
        await asyncio.wait_for(proc.wait(), 1)
    except TimeoutError:
        if proc.returncode is None:
            proc.kill()
        await proc.communicate()


class Capture:
    def __init__(self, helper, digest, bridge):
        self.helper, self.digest, self.bridge = helper, digest, bridge
        self.child = self.decoder = None
        self.geometry = self.touch = None

    def send(self, command):
        if not self.child or self.child.stdin.is_closing():
            return
        if self.child.stdin.transport.get_write_buffer_size() > 8192:
            self.child.stdin.close()
            return
        self.child.stdin.write(json.dumps(command).encode() + b"\n")

    def cancel(self):
        if self.touch:
            self.send(dict(type="touch", action="up", **self.touch))
            self.touch = None

    def input(self, msg):
        if not self.geometry:
            return
        if msg.get("type") == "key":
            usage = msg.get("usage")
            if type(usage) is int and 4 <= usage <= 56:
                self.send(
                    {"type": "key", "usage": usage, "shift": msg.get("shift") is True}
                )
            return
        if msg.get("type") != "touch":
            return
        action = msg.get("action")
        if action == "cancel":
            self.cancel()
            return
        if action not in ("down", "move", "up") or (action == "down") != (
            self.touch is None
        ):
            return
        x, y = msg.get("x"), msg.get("y")
        if not all(type(n) in (float, int) and 0 <= n <= 1 for n in (x, y)):
            self.cancel()
            return
        w, h, _, _ = self.geometry
        point = {"x": x * (w - 1), "y": y * (h - 1)}
        self.send(dict(type="touch", action=action, **point))
        self.touch = None if action == "up" else point

    async def start(self, udid):
        if hashlib.sha256(self.helper.read_bytes()).hexdigest() != self.digest:
            raise ValueError("unapproved helper")
        if (await run(self.helper, "--protocol", timeout=3)).strip() != b"3":
            raise ValueError("unsupported capture protocol")
        video, write = os.pipe()
        events, log = os.pipe()
        try:
            self.child = await asyncio.create_subprocess_exec(
                self.helper,
                "--udid",
                udid,
                "--scale",
                "0.5",
                "--fps",
                "30",
                stdin=-1,
                stdout=write,
                stderr=log,
            )
            self.decoder = await asyncio.create_subprocess_exec(
                self.bridge,
                str(events),
                pass_fds=(events,),
                stdin=video,
                stdout=-1,
                stderr=-1,
                limit=8192,
            )
        finally:
            for fd in video, write, events, log:
                os.close(fd)
        async with asyncio.timeout(20):
            line = json.loads(await self.decoder.stderr.readline())
            self.geometry = tuple(
                line[k] for k in ("width", "height", "encoded_width", "encoded_height")
            )

    async def commands(self):
        while await self.decoder.stderr.readline() == b'{"type":"keyframe"}\n':
            self.send({"type": "keyframe"})
        raise RuntimeError("capture ended")

    async def frames(self, deliver):
        reader = self.decoder.stdout
        while True:
            async with asyncio.timeout(5):
                size, flags, pts = struct.unpack(">IBQ", await reader.readexactly(13))
                if not 0 < size <= 8388608:
                    raise ValueError("bad frame")
                deliver(pts, flags & 1, await reader.readexactly(size))

    async def stream(self, udid, deliver):
        try:
            await self.start(udid)
            async with asyncio.TaskGroup() as group:
                group.create_task(self.commands())
                group.create_task(self.frames(deliver))
        finally:
            self.cancel()
            self.geometry = None
            await asyncio.gather(reap(self.child), reap(self.decoder))
            self.child = self.decoder = None
