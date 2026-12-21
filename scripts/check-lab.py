"""Run after build-lab.sh with Playwright, Chromium and its ffmpeg helper installed."""
import functools
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import os
import subprocess
import sys
import threading
from playwright.sync_api import sync_playwright, expect

root = Path(__file__).resolve().parents[1]
web = root / "clients/web"
out = root / "target/evidence"
out.mkdir(exist_ok=True)
native = json.loads(subprocess.check_output(
    ["target/debug/trace"], cwd=root))
cases = json.loads((root / "fixtures/seat-12a/scenario.json").read_text())["cases"]
server = ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(SimpleHTTPRequestHandler, directory=str(web)))
threading.Thread(target=server.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{server.server_port}/"
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM"))
    page = browser.new_page(viewport={"width": 1200, "height": 960})
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.goto(url)
    page.wait_for_selector("#steps button", timeout=10000)
    page.screenshot(path=out / "lab.png")
    stats = page.evaluate("""async () => {
        const {transition} = await import('./wasm/meridian_client.js');
        const payload = JSON.stringify({version:1,intent:'select'});
        const reply = transition('',payload);
        const start = performance.now();
        for(let i=0; i<10000; ++i) transition('',payload);
        return {ready_ms:performance.getEntriesByName('lab-ready')[0].startTime,
        render_ms:performance.getEntriesByName('first-contentful-paint')[0]?.startTime,
        roundTrip_us:(performance.now()-start)/10,bytes:payload.length+reply.length};
    }""")
    stats["wasm_bytes"] = {f.name: f.stat().st_size for f in (web / "wasm").glob("*.wasm")}
    print(stats, flush=True)
    traces = page.evaluate("async () => (await import('./dist/booking.test.js')).runTests()")
    (out / "web.json").write_text(json.dumps(traces["trace"]))
    assert traces.pop("trace") == native
    print("Rust/WASM parity", traces, flush=True)
    for case in cases:
        got = page.evaluate("""async ([h,r]) => JSON.parse((await import('./wasm/meridian_lab.js')).timeline(h,r))
            .map(({frame:f})=>[f.elapsed_s,f.outcome])""", [case["hold_s"], case["reply_s"]])
        assert got == case["expected_frames"]
    page.locator("#play").click()
    expect(page.locator("#play")).to_have_text("Pause")
    page.locator("#play").click()
    page.locator("#next").press("Enter")
    expect(page.locator("[aria-current=step]")).to_contain_text("checkout")
    page.locator("#rewind").click()
    page.locator("#hold").select_option("420")
    page.locator("#steps button").last.click()
    expect(page.locator("#assignment")).to_contain_text("Maya")
    page.locator("#share").click()
    expect(page.locator("#assignment")).to_contain_text("Maya")
    page.locator("#diff").click()
    expect(page.locator("#comparison")).to_contain_text("First change")
    page.set_viewport_size({"width": 375, "height": 812})
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    if len(sys.argv) > 1:
        path = Path(sys.argv[1])
        day = json.loads(path.read_text())
        page.goto(url + "?view=explorer")
        page.locator("#day").set_input_files(path)
        expect(page.locator("#events li")).to_have_count(len(day["events"]))
        assert len(day["events"]) > 0
        print("Explorer", len(day["events"]), "events")
    context = browser.new_context(viewport={"width": 1024, "height": 640},
        record_video_dir=out, record_video_size={"width": 1024, "height": 640})
    checkout = context.new_page()
    checkout.on("pageerror", lambda e: errors.append(str(e)))
    checkout.goto(url + "?view=checkout")
    for label in ["Select 12A", "Buy · lose reply"]:
        checkout.get_by_text(label, exact=True).wait_for(timeout=8000)
        checkout.wait_for_timeout(900)
        checkout.get_by_text(label, exact=True).click()
    expect(checkout.locator(".booking-status")).to_have_text("Reply lost")
    checkout.wait_for_timeout(1600)
    checkout.reload()
    expect(checkout.locator(".booking-status")).to_have_text("12A confirmed")
    checkout.wait_for_timeout(1600)
    checkout.get_by_text("Simulate data loss").click()
    expect(checkout.locator(".booking-status")).to_have_text("Sign in to recover")
    checkout.wait_for_timeout(1200)
    checkout.get_by_text("Sign in again").click()
    expect(checkout.locator(".booking-status")).to_have_text("12A confirmed")
    checkout.wait_for_timeout(1300)
    context.close()
    Path(checkout.video.path()).replace(out / "checkout.webm")
    browser.close()
    assert not errors, errors
server.shutdown()
print("Checkout, recovery, nine frame traces, navigation and mobile width passed.")
