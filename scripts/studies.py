"""Exercise native worker reproducibility, the compiled WASM engine and the web view."""
import functools
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json
import os
import subprocess
import tempfile
import threading

from playwright.sync_api import sync_playwright, expect

root = Path(__file__).resolve().parents[1]
evidence = root / "target/evidence"
evidence.mkdir(exist_ok=True)


class Quiet(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def batch(folder, name, design, n):
    spec = folder / (name + ".json")
    spec.write_text(json.dumps(design))
    dest = folder / (name + "-result.json")
    subprocess.run([root / "target/debug/meridian", "experiment", "--manifest", spec,
                    "--out", dest, "--workers", str(n)], check=True)
    return dest


with sync_playwright() as pw, tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    server = ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(root / "clients/web")))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    browser = pw.chromium.launch(executable_path=os.getenv("CHROMIUM"))
    page = browser.new_page(viewport={"width":1280, "height":1000})
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.goto(f"http://127.0.0.1:{server.server_port}/?view=studies")
    page.set_default_timeout(5000)
    expect(page.locator("#report")).to_be_visible()
    summary = {}
    for study in ("rebooking", "upgrades", "pricing"):
        source = root / "fixtures" / (study + ".json")
        raw = source.read_bytes()
        spec = json.loads(raw)
        first = batch(work, study, spec, 1)
        assert first.read_bytes() == batch(work, study+"-again", spec, 4).read_bytes()
        assert raw == source.read_bytes()
        native = json.loads(first.read_bytes())
        identity = json.loads(batch(work, study+"-identity", {**spec,"candidate":spec["baseline"]}, 2).read_bytes())
        assert identity["semantic_differences"] == 0
        assert all(r["difference"] == 0 for r in identity["metrics"])
        page.locator(f'[data-study="{study}"]').click()
        expect(page.locator("#study-error")).to_be_empty()
        with page.expect_download() as info:
            page.locator("#export-study").click()
        web = json.loads(info.value.path().read_bytes())
        assert web == native, study
        summary[study] = {k:native[k] for k in ("manifest_sha256","metrics","semantic_differences")}
        summary[study]["changed_ids_first_pair"] = native["replications"][0]["changed_ids"]
        page.locator("#measures button").last.click()
        page.locator("#seed").select_option(index=2)
        for key in ["route","cabin","cohort"]:
            page.locator("#"+key).select_option(index=1)
        page.locator("#travelers button").first.click()
        expect(page.locator("#journey section")).to_have_count(2)
        page.locator("#raw summary").click()
        expect(page.locator("#records")).to_contain_text("evidence")
        page.locator("#raw summary").click()
        page.screenshot(path=evidence/(study+".png"),full_page=True)
        if study == "pricing":
            expect(page.locator("#sensitivities button")).to_have_count(3)
            page.locator("#sensitivities button").last.click()
            expect(page.locator("#numbers")).to_contain_text("+")
        page.locator("#policy").select_option(json.dumps(spec["baseline"],separators=(",",":")))
        page.locator("#repeat").click()
        expect(page.locator("#numbers strong").last).to_have_text("0 min" if study=="rebooking" else "$0" if study=="pricing" else "0")
    large = batch(work, "large", {**spec, "seeds":list(range(1,65))}, 4)
    page.locator("#open-study").set_input_files(large)
    expect(page.locator("#pairs")).to_contain_text("64 paired runs")
    page.locator("#repeat").click()
    expect(page.locator("#study-error")).to_contain_text("batch runner")
    page.locator("#open-study").set_input_files(source)
    expect(page.locator("#study-error")).to_contain_text("version 1")
    page.locator('[data-study="rebooking"]').click()
    page.set_viewport_size({"width":375,"height":812})
    page.screenshot(path=evidence/"mobile.png", full_page=True)
    assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
    assert not errors, errors
    (evidence / "studies.json").write_text(json.dumps(summary,indent=2)+"\n")
    browser.close()
    server.shutdown()
    print("All three native and WASM reports match. Controls, filtering, batch import and mobile width passed.")
