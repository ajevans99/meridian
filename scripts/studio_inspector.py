"""Run the P3 lost-response story against two isolated persistent hosts."""
from contextlib import contextmanager
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from itertools import zip_longest
import json
import os
from pathlib import Path
import subprocess
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
STORY = "booking.checkout.lost-response"
STEPS = [
    dict(intent="select", dropReply=False, restart=False),
    dict(intent="buy", dropReply=True, restart=False),
    dict(intent="resume", dropReply=False, restart=True),
]
# Independent expectations never enter either host.
EXPECTED = [
    ("selected", None, "buy"),
    ("pending", "purchase", "resume"),
    ("unknown", None, "resume"),
    ("pending", "query", "resume"),
    ("confirmed", None, None),
]


def project(frame):
    screen = frame["screen"]
    effect = screen.get("effect") or {}
    return {
        "stage": screen["stage"], "draft": screen["draft"],
        "operation": effect.get("operation"), "id": effect.get("id"),
        "primary": frame.get("primary"), "snapshot": json.loads(screen["snapshot"]),
    }


def compare(swift, web, expectations=EXPECTED):
    """Stop at the first different transition. Keep private snapshots out of logs."""
    key = None
    rows = []
    for seq, (a, b, expected) in enumerate(zip_longest(swift, web, expectations), 1):
        at = f"{STORY} frame {seq}"
        if a is None or b is None or expected is None:
            raise ValueError(f"{at}: frame count Swift={len(swift)} web={len(web)} expected={len(expectations)}")
        left, right = project(a), project(b)
        for field, value in left.items():
            if value != right[field]:
                details = "" if field == "snapshot" else f" Swift={value!r} web={right[field]!r}"
                raise ValueError(f"{at}: {field} differs{details}")
        if (left["stage"], left["operation"], left["primary"]) != expected or left["draft"] != "12A":
            raise ValueError(f"{at}: both hosts violated expected stage, operation, primary {expected} for 12A")
        if left["operation"] == "purchase":
            key = left["id"]
            if not isinstance(key, str) or not key:
                raise ValueError(f"{at}: expected a string purchase key")
        if left["operation"] == "query" and left["id"] != key:
            raise ValueError(f"{at}: recovery changed the purchase key")
        rows.append({k: left[k] for k in ("stage", "draft", "operation", "primary")})
    return rows


@contextmanager
def browser_page(headless=True):
    from playwright.sync_api import sync_playwright

    handler = partial(SimpleHTTPRequestHandler, directory=str(ROOT / "clients/web"))
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server, sync_playwright() as pw:
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM"), headless=headless)
            page = browser.new_context().new_page()
            page.goto(f"http://127.0.0.1:{server.server_port}/")
            page.wait_for_function("performance.getEntriesByName('lab-ready').length > 0")
            yield page
        finally:
            server.shutdown()


def browser_trace():
    with browser_page() as page:
        return page.evaluate("""async steps =>
                (await import('./dist/booking.test.js')).inspectStory(steps)""", STEPS)


def swift_trace():
    result = subprocess.check_output([ROOT / "target/apple/host-tests", "--studio"],
                                     input=json.dumps(STEPS), text=True, timeout=30)
    return [json.loads(row) for row in result.splitlines()]


if __name__ == "__main__":
    try:
        frames = compare(swift_trace(), browser_trace())
    except ValueError as error:
        raise SystemExit(str(error))
    print(json.dumps({"version": 1, "story": STORY, "frames": frames}, indent=2))
