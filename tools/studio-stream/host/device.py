"""One local, disposable Booking Lab. No browser-supplied paths or argv."""

import asyncio
import hashlib
import json
import os
import plistlib
import tempfile
import uuid
from pathlib import Path

BUNDLE = "org.meridianair.BookingLab"
MODEL = "com.apple.CoreSimulator.SimDeviceType.iPhone-16"
STORIES = {
    "browse": "browsing",
    "select": "selected",
    "lost": "unknown",
    "recover": "confirmed",
}


def publish(path, data):
    tmp = path.with_suffix(".part")
    tmp.write_bytes(data)
    os.replace(tmp, path)


async def run(*args, timeout=30):
    proc = await asyncio.create_subprocess_exec(*args, stdout=-1, stderr=-3, stdin=-3)
    try:
        out, _ = await asyncio.wait_for(proc.communicate(), timeout)
        if proc.returncode:
            raise RuntimeError("local command failed")
        return out
    finally:
        if proc.returncode is None:
            proc.kill()
            await proc.wait()


async def sim(*args):
    return await run("/usr/bin/xcrun", "simctl", *args, timeout=90)


class Device:
    def __init__(self, root, app, runtime):
        info = plistlib.loads((app / "Info.plist").read_bytes())
        if (
            info["CFBundleIdentifier"] != BUNDLE
            or info["DTPlatformName"] != "iphonesimulator"
        ):
            raise ValueError("expected Booking Lab simulator build")
        digest = hashlib.sha256()
        for file in sorted(app.rglob("*")):
            if file.is_file():
                digest.update(str(file.relative_to(app)).encode())
                digest.update(hashlib.sha256(file.read_bytes()).digest())
        if not runtime or Path(runtime).name != runtime or runtime in (".", ".."):
            raise ValueError("invalid runtime identifier")
        self.runtime, self.app = runtime, app
        self.lease = root / "owned.json"
        self.root = root / digest.hexdigest() / runtime / MODEL / "synthetic-stock-v1"
        self.root.mkdir(parents=True, exist_ok=True)
        self.index = self.root / "latest.json"
        self.story, self.revision = (
            json.loads(self.index.read_bytes())
            if self.index.exists()
            else ("browse", "initial")
        )
        self.udid = self.data = None

    @property
    def directory(self):
        return self.root / self.story / self.revision

    def image(self):
        path = self.directory / "frame.png"
        return path.read_bytes() if path.exists() else None

    def cached(self):
        return [story for story in STORIES if (self.root / story / "saved").exists()]

    def browse(self, story):
        if self.udid or story not in self.cached():
            return False
        revision = (self.root / story / "saved").read_text()
        self.story, self.revision = story, revision
        return True

    async def cleanup(self):
        if not self.lease.exists():
            return
        name, udid = json.loads(self.lease.read_bytes())

        async def owned():
            devices = json.loads(await sim("list", "devices", "-j"))["devices"]
            return [
                d["udid"]
                for group in devices.values()
                for d in group
                if d["name"] == name or d["udid"] == udid
            ]

        ids = await owned()
        if ids:
            if len(ids) != 1 or (udid and ids != [udid]):
                raise RuntimeError("ambiguous ownership")
            await sim("delete", ids[0])
            if await owned():
                raise RuntimeError("cleanup unverified")
        self.lease.unlink()
        self.udid = self.data = None

    async def focus(self, story=None):
        if story is not None:
            if story not in STORIES:
                raise ValueError("unknown story")
            await self.cleanup()
        if self.udid:
            return
        if self.lease.exists():
            await self.cleanup()
        name = "MeridianStudio-" + uuid.uuid4().hex
        publish(self.lease, json.dumps([name, None]).encode())
        self.udid = str(
            uuid.UUID((await sim("create", name, MODEL, self.runtime)).decode().strip())
        ).upper()
        publish(self.lease, json.dumps([name, self.udid]).encode())
        await sim("bootstatus", self.udid, "-b")
        await sim("install", self.udid, self.app)
        self.data = Path(
            (await sim("get_app_container", self.udid, BUNDLE, "data")).decode().strip()
        )
        checkpoint = self.directory / "checkpoint.json"
        target = story or self.story
        if story is None and checkpoint.exists():
            folder = self.data / "Library/Application Support"
            folder.mkdir(parents=True, exist_ok=True)
            for key, value in zip(
                ("session", "world"), json.loads(checkpoint.read_bytes()), strict=True
            ):
                if value:
                    publish(folder / (key + ".sqlite"), bytes.fromhex(value))
            revision = await self.launch()
        else:
            if target == "recover":
                await self.launch("lost")
                await sim("terminate", self.udid, BUNDLE)
            revision = await self.launch(target)
        self.story = target
        await self.snapshot(revision)

    async def launch(self, story=None):
        nonce = str(uuid.uuid4()).upper()
        flags = []
        if story in ("select", "lost"):
            flags.append("--studio-select")
        if story == "lost":
            flags.append("--studio-lost")
        await sim("launch", self.udid, BUNDLE, "--studio", nonce, *flags)
        marker = self.data / "Documents/studio-ready"
        async with asyncio.timeout(45):
            while True:
                if marker.exists():
                    token, stage = marker.read_text().split()
                    if token == nonce:
                        if story and stage != STORIES[story]:
                            raise RuntimeError("story mismatch")
                        break
                await asyncio.sleep(0.2)
        await asyncio.sleep(0.5)
        return nonce

    async def snapshot(self, revision=None):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "frame.png"
            await sim("io", self.udid, "screenshot", "--type=png", str(path))
            png = path.read_bytes()
        if not png.startswith(b"\x89PNG\r\n\x1a\n"):
            raise ValueError("invalid simulator image")
        self.revision = revision or uuid.uuid4().hex
        self.directory.mkdir(parents=True)
        publish(self.directory / "frame.png", png)

    async def release(self):
        try:
            if self.data:
                await self.snapshot()
                await sim("terminate", self.udid, BUNDLE)
                files = [
                    self.data / "Library/Application Support" / (n + ".sqlite")
                    for n in ("session", "world")
                ]
                values = [f.read_bytes().hex() if f.exists() else None for f in files]
                if not values[0]:
                    raise RuntimeError("missing checkpoint")
                publish(self.directory / "checkpoint.json", json.dumps(values).encode())
                publish(self.directory.parent / "saved", self.revision.encode())
                publish(self.index, json.dumps([self.story, self.revision]).encode())
        finally:
            await self.cleanup()
