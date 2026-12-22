"""Trusted local P9.1 probe. Only stdout protocol messages go to StudioHost."""
import asyncio
import base64
import ctypes
import hashlib
import importlib.metadata
import json
import math
from pathlib import Path
import platform
import re
import sqlite3
import subprocess
import sys
import time
import urllib.request
import xml.etree.ElementTree as ET

BUNDLE = "org.meridianair.BookingLab"
SIM = ["/usr/bin/xcrun", "simctl"]
CLOCK = time.monotonic


def command(*args):
    return subprocess.check_output(args, timeout=30)


def digest(path):
    h = hashlib.sha256()
    for file in sorted(path.rglob("*")) if path.is_dir() else [path]:
        if file.is_file():
            h.update(str(file.relative_to(path)).encode() + b"\0")
            with file.open("rb") as source:
                h.update(hashlib.file_digest(source, "sha256").digest())
    return h.hexdigest()


def identity(app, meter, profile, runtime):
    if pressure() != 1:
        raise RuntimeError("Host memory pressure is not normal")
    devices = json.loads(command(*SIM, "list", "runtimes", "available", "-j"))
    build, = [r["buildversion"] for r in devices["runtimes"] if r["identifier"] == runtime]
    print(json.dumps(dict(
        sha256=[digest(Path(p)) for p in (app, meter, profile, __file__)],
        runtimeBuild=build, python=platform.python_version(), mac=platform.platform(),
        model=command("/usr/sbin/sysctl", "-n", "hw.model").decode().strip(),
        packages={p: importlib.metadata.version(p) for p in ("playwright", "psutil")},
        appium=command("appium", "--version").decode().strip(),
        drivers=command("appium", "driver", "list", "--installed", "--json").decode(),
    ), sort_keys=True))


def swap():
    text = command("/usr/sbin/sysctl", "-n", "vm.swapusage").decode()
    match = re.search(r"used\s*=\s*([\d.]+)([KMGT])", text)
    if not match:
        raise ValueError("Missing swap usage")
    return round(float(match[1]) * 1024 ** (" KMGT".index(match[2])))


def helper_bytes():
    import psutil

    # Darwin rusage_info_v0 through ri_phys_footprint. Reserve space for the tail.
    class Usage(ctypes.Structure):
        _fields_ = [("uuid", ctypes.c_byte * 16), ("before", ctypes.c_uint64 * 7),
                    ("phys_footprint", ctypes.c_uint64), ("tail", ctypes.c_uint64 * 16)]

    lib = ctypes.CDLL("/usr/lib/libproc.dylib")
    root = psutil.Process()
    total = 0
    for proc in [root, *root.children(recursive=True)]:
        usage = Usage()
        if lib.proc_pid_rusage(proc.pid, 0, ctypes.byref(usage)) == 0:
            total += usage.phys_footprint
        elif proc.is_running():
            raise RuntimeError("Cannot sample helper physical footprint")
    return total


def pressure():
    return int(command("/usr/sbin/sysctl", "-n", "kern.memorystatus_vm_pressure_level"))


def sample(meter, device, phase):
    tree = json.loads(command(meter, "measure", device, "--json"))
    if tree["bytes"] <= 0 or tree["cpu"] < 0:
        raise ValueError("Invalid process tree measurement")
    return dict(phase=phase, tree=tree, helperBytes=helper_bytes(), swapBytes=swap(),
                pressure=pressure(),
                encoderPercent=None)


def summarize(rows, before):
    settled = {r["phase"]: r for r in rows if r["phase"] in ("unknown", "confirmed")}
    if len(settled) != 2:
        raise ValueError("Missing settled measurements")
    return dict(samples=len(rows), settled=settled, peakBytes=max(r["tree"]["bytes"] for r in rows),
                peakHelperBytes=max(r["helperBytes"] for r in rows),
                swapDeltaBytes=rows[-1]["swapBytes"] - before)


class UI:
    """W3C commands against a dedicated local Appium XCUITest server."""
    def __init__(self, device):
        self.url = "http://127.0.0.1:4723/session"
        self.http = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        session = self.call("", {"capabilities": {"alwaysMatch": {
            "platformName": "iOS", "appium:automationName": "XCUITest",
            "appium:udid": device, "appium:bundleId": BUNDLE, "appium:noReset": True,
            "appium:isHeadless": True, "appium:autoLaunch": False, "appium:newCommandTimeout": 240,
        }}}, timeout=180)
        self.url += "/" + session["sessionId"]
        capabilities = session["capabilities"]
        actual = capabilities.get("udid", capabilities.get("appium:udid"))
        if not actual or actual.lower() != device.lower():
            self.call("", method="DELETE")
            raise ValueError("Appium device mismatch")

    def call(self, path, data=None, method=None, timeout=30):
        request = urllib.request.Request(self.url + path, None if data is None else json.dumps(data).encode(),
                                         {"Content-Type": "application/json"}, method=method)
        with self.http.open(request, timeout=timeout) as response:
            return json.load(response)["value"]

    def mobile(self, action, bundle=BUNDLE):
        return self.call("/execute/sync", {"script": "mobile: " + action, "args": [{"bundleId": bundle}]})

    def element(self, strategy, value):
        found = self.call("/elements", {"using": strategy, "value": value})
        if not found:
            raise ValueError("Missing UI element " + value)
        return "/element/" + found[0]["element-6066-11e4-a52e-4f735466cecf"]

    def observe(self, container, stage):
        source = ET.fromstring(self.call("/source"))
        elements = [(n.get("type"), n.get("label"), n.get("enabled")) for n in source.iter()
                    if n.get("visible") == "true" and n.get("label")]
        actions = sorted(label for kind, label, enabled in elements
                         if kind == "XCUIElementTypeButton" and enabled == "true")
        expected = ["Simulate local data loss"]
        if stage == "unknown":
            expected.insert(0, "Check order")
        summary = "Reply lost." if stage == "unknown" else "Your booking is confirmed"
        if actions != expected or not any(summary in label for _, label, _ in elements):
            raise ValueError("Unexpected actions or accessibility labels at " + stage)
        snapshots = []
        for name in ("session", "world"):
            path = container / "Library" / "Application Support" / (name + ".sqlite")
            db = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)
            try:
                snapshots.append(json.loads(db.execute("SELECT body FROM snapshot WHERE id=1").fetchone()[0]))
            finally:
                db.close()
        client = snapshots[0]
        if (client["stage"] != stage or client["draft"] != "12A"
                or client["confirmed"] != (stage == "confirmed")):
            raise ValueError("Unexpected Seat 12A snapshot")
        if snapshots[1] != {"remote": False, "decision": "confirmed"}:
            raise ValueError("Missing synthetic purchase")
        return dict(snapshot=hashlib.sha256(json.dumps(snapshots, sort_keys=True).encode()).hexdigest(),
                    accessibility=hashlib.sha256(json.dumps(elements).encode()).hexdigest(), actions=actions)

    def switch(self, index):
        label, target = [("Simulate local data loss", "Sign in to demo account"),
                         ("Sign in to demo account", "Your booking is confirmed")][index]
        self.call(self.element("accessibility id", label) + "/click", {})
        deadline = CLOCK() + 15
        while CLOCK() < deadline:
            if self.call("/elements", {"using": "accessibility id", "value": target}):
                return
            time.sleep(.1)
        raise TimeoutError(target)

    def lifecycle(self, evidence):
        settings = "com.apple.Preferences"
        self.mobile("launchApp", settings)
        evidence["background"] = self.mobile("queryAppState") in (2, 3)
        # Booking Lab has no editable controls. Exercise a local simulator Settings field.
        # Reveal search on Settings versions with a collapsed navigation bar.
        self.call("/execute/sync", {"script": "mobile: swipe", "args": [{"direction": "down"}]})
        field = self.element("class name", "XCUIElementTypeSearchField")
        self.call(field + "/click", {})
        self.call(field + "/value", {"text": "Meridian12A"})
        evidence["keyboard"] = self.call(field + "/attribute/value") == "Meridian12A"
        self.mobile("activateApp")
        evidence["resumed"] = self.mobile("queryAppState") == 4
        self.element("accessibility id", "Your booking is confirmed")


# Browser clock covers the input, native transition, fresh capture, decode and two animation frames.
VIEWER = """
async () => {
  const image = document.body.appendChild(new Image());
  const paint = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  window.stats = {bytes: 0, frames: 0, dropped: 0};
  let pending;
  window.frame = async () => {
    if (pending) { stats.dropped++; return pending; }
    pending = (async () => {
      const png = await capture();
      image.src = 'data:image/png;base64,' + png;
      await image.decode();
      await paint();
      stats.bytes += png.length;
      stats.frames++;
    })();
    try { await pending; } finally { pending = null; }
  };
  window.fresh = async () => { await pending; await frame(); return performance.now(); };
  window.transition = async i => {
    const start = performance.now();
    await nativeSwitch(i);
    return (await fresh()) - start;
  };
  window.timer = setInterval(() => frame().catch(() => window.failed = true), 500);
}
"""


def traffic(start, end):
    elapsed = end["ms"] - start["ms"]
    if elapsed <= 0 or end["frames"] <= start["frames"]:
        raise ValueError("No frames in stream interval")
    size = end["bytes"] - start["bytes"]
    return dict(ms=elapsed, bytes=size, bps=size * 8000 / elapsed,
                frames=end["frames"] - start["frames"], dropped=end["dropped"] - start["dropped"])


def latency(values):
    ordered = sorted(values)
    return dict(count=len(values), ms=values, p50=ordered[math.ceil(len(values) * .5) - 1],
                p95=ordered[math.ceil(len(values) * .95) - 1])


async def experiment(device, folder, container, meter, enabled, ui, browser):
    evidence = dict(stream=enabled, warmMs=[])
    phase = "setup"
    start = CLOCK()
    rows = []

    async def record(label):
        row = await asyncio.to_thread(sample, meter, device, label)
        row["seconds"] = CLOCK() - start
        rows.append(row)
        if row["pressure"] != 1:
            raise RuntimeError("Stop benchmark under host memory pressure")
        with (folder / "samples.jsonl").open("a") as log:
            print(json.dumps(row), file=log)

    async def periodic():
        while True:
            await asyncio.sleep(1)
            await record("during-" + phase)

    async def capture():
        data = await asyncio.to_thread(command, *SIM, "io", device, "screenshot", "--type=png", "-")
        return base64.b64encode(data).decode()

    async def switch(index):
        before = CLOCK()
        await asyncio.to_thread(ui.switch, index)
        evidence["warmMs"].append(1000 * (CLOCK() - before))

    async def stats():
        return await page.evaluate("() => ({...stats, ms:performance.now()})")

    if enabled:
        evidence["browser"] = browser.version
        page = await browser.new_page()
        await page.expose_function("capture", capture)
        await page.expose_function("nativeSwitch", switch)
        await page.evaluate(VIEWER)
    before = swap()
    await record("baseline")
    task = asyncio.create_task(periodic())
    try:
        while line := await asyncio.to_thread(sys.stdin.readline):
            phase = line.strip()
            if task.done():
                task.result()
            if phase == "launch-unknown" and enabled:
                launch = await page.evaluate("performance.now()")
            elif phase == "marker-unknown" and enabled:
                evidence["firstUsableMs"] = await page.evaluate("fresh()") - launch
            elif phase in ("unknown", "confirmed"):
                await record(phase)
                evidence[phase] = await asyncio.to_thread(ui.observe, container, phase)
            elif phase == "terminated":
                evidence["terminated"] = await asyncio.to_thread(ui.mobile, "queryAppState") == 1
            elif phase == "finish":
                if enabled:
                    idle = await stats()
                for _ in range(60):
                    await asyncio.sleep(1)
                    if task.done():
                        task.result()
                if enabled:
                    active = await stats()
                    evidence["idle"] = traffic(idle, active)
                times = []
                for index in [0, 1] * 5:
                    if enabled:
                        times.append(await page.evaluate("i => transition(i)", index))
                    else:
                        await switch(index)
                if enabled:
                    evidence["active"] = traffic(active, await stats())
                    evidence["inputToVisible"] = latency(times)
                    if await page.evaluate("async () => { clearInterval(timer); await fresh(); return Boolean(window.failed); }"):
                        raise ValueError("Browser capture failed")
                await asyncio.to_thread(ui.lifecycle, evidence)
                restored = await asyncio.to_thread(ui.observe, container, "confirmed")
                evidence["restored"] = restored
                evidence["recovered"] = all(restored[k] == evidence["confirmed"][k]
                                            for k in ("actions", "accessibility"))
                await record("end")
                if task.done():
                    task.result()
                evidence["resources"] = summarize(rows, before)
                (folder / "evidence.json").write_text(json.dumps(evidence, indent=2))
                return
            print("ok", flush=True)
    finally:
        task.cancel()
        await asyncio.gather(task, return_exceptions=True)


async def main(device, output, container, meter, stream):
    ui = UI(device)
    try:
        args = (device, Path(output), Path(container), meter, stream == "on", ui)
        if stream == "on":
            from playwright.async_api import async_playwright
            async with async_playwright() as playwright:
                browser = await playwright.chromium.launch(chromium_sandbox=True)
                try:
                    await experiment(*args, browser)
                finally:
                    await browser.close()
        else:
            await experiment(*args, None)
    finally:
        ui.call("", method="DELETE")
    print("ok", flush=True)


def summary(root):
    if not (root / "COMPLETE").exists():
        raise ValueError("Incomplete matrix")
    print("cell,peakMiB,unknownMiB,confirmedMiB,helperPeakMiB,swapDeltaMiB,warmP50Ms,"
          "firstUsableMs,idleBytes,activeBps,dropped,p50Ms,p95Ms,parity")
    for result in json.loads((root / "matrix.json").read_text()):
        cell = result["cell"]
        data = json.loads((root / cell / "evidence.json").read_text())
        resources = data["resources"]
        sizes = [resources["peakBytes"], resources["settled"]["unknown"]["tree"]["bytes"],
                 resources["settled"]["confirmed"]["tree"]["bytes"], resources["peakHelperBytes"],
                 resources["swapDeltaBytes"]]
        stream = [""] * 6
        if data["stream"]:
            stream = [data["firstUsableMs"], data["idle"]["bytes"], data["active"]["bps"],
                      data["active"]["dropped"], data["inputToVisible"]["p50"], data["inputToVisible"]["p95"]]
        print(cell, *(round(x / 2**20, 2) for x in sizes), latency(data["warmMs"])["p50"],
              *stream, result["parity"], sep=",")


if __name__ == "__main__":
    if sys.argv[1] == "summary":
        summary(Path(sys.argv[2]))
    elif sys.argv[1] == "identity":
        identity(*sys.argv[2:])
    else:
        asyncio.run(main(*sys.argv[1:]))
