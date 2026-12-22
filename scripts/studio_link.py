"""One local controller, two isolated P3 worlds, one barrier per committed screen."""
import argparse
import base64
from contextlib import contextmanager
from html import escape
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from uuid import uuid4

from studio_inspector import (ROOT, STORY, EXPECTED, compare, browser_page)

# Rewind restores frame 1 exactly. The second purchase gets its reply directly.
ORACLE = EXPECTED + [EXPECTED[0], EXPECTED[1], ("confirmed", None, None)]
LABELS = {"select": "Select 12A", "buy": "Buy 12A", "lose": "Drop the reply",
              "restore": "Terminate and restore", "deliver": "Deliver reply",
              "rewind": "Rewind to selection"}
BUNDLE = "org.meridianair.BookingLab"


def script(session):
    wire = subprocess.check_output([ROOT / "target/debug/studio", session], text=True)
    return [json.loads(line) for line in wire.splitlines()]


def host(directory, session, message):
    data = subprocess.check_output(
        [ROOT / "target/apple/host-tests", "--linked", directory, session],
        input=json.dumps(message), text=True, timeout=30)
    return json.loads(data)


def web(page, session, message):
    return page.evaluate("""async ([session, message]) =>
        (await import('./dist/studio.test.js')).step(session, message)""", [session, message])


@contextmanager
def simulator(device, session, out):
    def sim(command, *args):
        return subprocess.check_output(["xcrun", "simctl", command, device, BUNDLE, *args],
                                       text=True, timeout=45,
                                       env={**os.environ, "SIMCTL_CHILD_MERIDIAN_STUDIO": session})

    directory = Path(sim("get_app_container", "data").strip()) / "Documents" / ("studio-" + session)
    directory.mkdir(parents=True)
    running = False

    def advance(message):
        nonlocal running
        if message["action"] == "restore":
            sim("terminate")
            running = False
        if not running:
            sim("launch")
            running = True
        tmp = directory / "input.tmp"
        tmp.write_text(json.dumps(message))
        tmp.replace(directory / "input.json")
        seq = message["sequence"]
        frame = directory / f"{seq}.json"
        deadline = time.monotonic() + 30
        while not frame.exists():
            if (directory / "failed").exists() or time.monotonic() > deadline:
                raise ValueError(f"frame {seq}: missing SwiftUI acknowledgement")
            time.sleep(.1)
        result = json.loads(frame.read_text())
        if result.get("message") == message:
            shutil.copyfile(directory / f"{seq}.png", out / f"{seq}-swift.png")
        return result

    try:
        yield advance
    finally:
        if running:
            sim("terminate")


def check(message, left, right, native, browser):
    seq = message["sequence"]
    for name, frame in (("Swift", left), ("web", right)):
        if not frame or frame.get("message") != message:
            raise ValueError(f"frame {seq}: missing or stale {name} acknowledgement")
    native.append(left)
    browser.append(right)
    row = compare(native, browser, ORACLE[:seq])[-1]
    authority = json.loads(left["authority"] or "null")
    if authority != json.loads(right["authority"] or "null"):
        raise ValueError(f"frame {seq}: authority differs")
    expected = None if seq in (1, 6) else {"remote": False, "decision": "confirmed"}
    if authority != expected:
        raise ValueError(f"frame {seq}: unexpected authority decision")
    if seq == 6 and native[0]["screen"] != left["screen"]:
        raise ValueError("frame 6: selection checkpoint differs")
    if seq in (5, 8) and json.loads(left["screen"]["snapshot"])["confirmed"] is not True:
        raise ValueError(f"frame {seq}: missing durable confirmation")
    row["authority"] = authority["decision"] if authority else None
    return row


def drive(messages, native_step, web_step, report):
    native, browser = [], []
    for message in messages:
        report["inputs"].append(message)
        left = native_step(message)
        right = web_step(message)
        row = check(message, left, right, native, browser)
        report["frames"].append(dict(message=message, **row))
    if len(native) != len(ORACLE):
        raise ValueError("incomplete story")


def render(out, report, live=False):
    html = """<!doctype html><meta charset=utf-8><title>12A · Studio</title>
<style>body{font:17px system-ui;background:#f2f6fa;color:#173352;max-width:1050px;margin:auto;padding:2em}
button{padding:.9em 1.4em;color:white;background:#00635b;border:0;border-radius:.5em;font:bold 1em system-ui;cursor:pointer}
button:disabled{opacity:.6}body{overflow-wrap:anywhere}
section{display:grid;grid-template-columns:1fr 1fr;gap:1em}article{background:white;padding:1em;border-radius:12px}
img{width:100%}h2{font-size:19px;margin-top:2em}small{color:#426078}</style>
<small>MERIDIAN / STUDIO &nbsp; · &nbsp; SYNTHETIC BOOKING LAB</small>
<h1>12A · Lost reply and rewind</h1>"""
    if not live:
        html += f'<p>{escape(report["status"])} · <a href="parity.json">Parity and replay inputs</a></p>'
    for m in (report["inputs"][-1:] if live else report["inputs"]):
        seq = m["sequence"]
        row = next((r for r in report["frames"] if r["message"] == m), None)
        status = f'{row["stage"]} · {row["operation"] or "no effect"}' if row else "Paused"
        html += f'<h2>{seq} / Generation {m["generation"]} · {LABELS[m["action"]]} → {status}</h2><section>'
        for key, name in (("swift", report["native"]), ("web", "Chromium / WASM")):
            image = f"{seq}-{key}.png"
            html += f'<article><small>{name}</small>'
            if (out / image).exists():
                data = base64.b64encode((out / image).read_bytes()).decode("ascii")
                html += f'<img alt="{key} frame {seq}" src="data:image/png;base64,{data}">'
            elif key == "swift" and row:
                html += f'<h3>12A · {row["stage"]}</h3><p>Primary action · {row["primary"] or "None"}</p>'
                html += f'<p>Authority · {row["authority"] or "No order"}</p><small>No SwiftUI capture</small>'
            html += "</article>"
        html += "</section>"
    return html


def controlled(page, messages, out, report, interactive):
    # The only inbound signal is the next button. Frames cannot become commands.
    for message in messages:
        page.bring_to_front()
        page.set_content(render(out, report, live=True) +
                         f'<p><button onclick="this.disabled=true">{LABELS[message["action"]]}</button></p>')
        if not interactive:
            page.locator("button").click()
        page.locator("button:disabled").wait_for(state="attached", timeout=300000)
        yield message
    page.bring_to_front()
    page.set_content(render(out, report, live=True) + "<p>Story complete · Saved for offline review</p>")
    if interactive:
        page.wait_for_timeout(2000)


def run(device=None):
    session = uuid4().hex
    out = ROOT / "target/studio" / session
    out.mkdir(parents=True)
    report = dict(version=1, story=STORY, inputs=[], frames=[], status="Incomplete",
                  native="SwiftUI / TCA" if device else "Swift / SQLite · host only")
    print(out / "index.html")
    try:
        interactive = os.getenv("STUDIO_INTERACTIVE") == "1"
        with browser_page(headless=not interactive) as page, tempfile.TemporaryDirectory() as directory:
            controller = page.context.new_page()
            messages = controlled(controller, script(session), out, report, interactive)

            def capture(message):
                page.bring_to_front()
                if message["action"] == "restore":
                    page.reload()
                    page.wait_for_function("performance.getEntriesByName('lab-ready').length > 0")
                page.evaluate("document.querySelector('#seat').hidden = true; document.querySelector('#checkout').hidden = false")
                frame = web(page, session, message)
                seq = message["sequence"]
                if frame and frame.get("message") == message:
                    generation = message["generation"]
                    tag = f'[data-session="{session}"][data-generation="{generation}"][data-sequence="{seq}"]'
                    card = page.locator("#booking" + tag)
                    if card.count() != 1:
                        raise ValueError(f"frame {seq}: stale DOM")
                    card.locator("..").screenshot(path=out / f"{seq}-web.png")
                return frame

            if device:
                with simulator(device, session, out) as advance:
                    drive(messages, advance, capture, report)
            else:
                drive(messages, lambda m: host(directory, session, m), capture, report)
        report["status"] = "Eight matching semantic frames"
    except ValueError as error:
        report["status"] = f"Paused · {error}"
        raise
    finally:
        (out / "parity.json").write_text(json.dumps(report, indent=2) + "\n")
        (out / "index.html").write_text(render(out, report))
    print(report["status"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--simulator", help="Disposable Booking Lab simulator UDID")
    run(parser.parse_args().simulator)
