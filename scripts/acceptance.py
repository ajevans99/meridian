"""Run from the repository root after cargo build --locked."""
import json
import subprocess
import sys
import tempfile
from pathlib import Path

lab = Path("fixtures/seat-12a")
fixture = lab / "scenario.json"
data = json.loads(fixture.read_text())


def cli(*args, fail=False):
    p = subprocess.run(["target/debug/meridian", *map(str, args)], capture_output=True, text=True)
    if (p.returncode != 0) != fail or "panicked" in p.stderr:
        raise AssertionError((args, p.stdout, p.stderr))


def files(root):
    return {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}


with tempfile.TemporaryDirectory() as d:
    root = Path(d)
    for case in data["cases"]:
        cid = case["id"]
        base = root / cid
        cli("run", "--scenario", fixture, "--case", cid, "--out", base)
        subprocess.run([sys.executable, lab / "verify_run.py", cid, base], check=True)
        before = files(base)
        cli("replay", "--verify", "--run", base)
        for i in range(6):
            new = root / f"{cid}-{i}"
            cli("resume", "--run", base, "--after-frame", i, "--out", new)
            for path, content in files(new).items():
                if path.name != "manifest.json":
                    assert before[path] == content
        if cid == "h300-r330":
            cli("fork", "--run", base, "--before-frame", 1, "--hold-s", 420, "--out", root / "branch")
            subprocess.run([sys.executable, lab / "verify_run.py", "h420-r330", root / "branch"], check=True)
            cli("resume", "--run", base, "--after-frame", 2, "--out", base, fail=True)
        assert files(base) == before
    for path in ["checkpoints/2.json", "journal.ndjson", "manifest.json"]:
        p = base / path
        original = p.read_text()
        if path.endswith("ndjson"):
            p.write_text("\n".join(original.splitlines()[1:]))
        else:
            obj = json.loads(original)
            obj["step" if path.startswith("check") else "schema_version"] = 99
            p.write_text(json.dumps(obj))
        cli("replay", "--run", base, "--verify", fail=True)
        p.write_text(original)
    data["inputs"]["flight"]["seat"] = "18F"
    data["cases"] = [{"id":"custom","hold_s":287,"reply_s":286}]
    custom = root / "custom.json"
    custom.write_text(json.dumps(data))
    cli("run", "--scenario", custom, "--case", "custom", "--out", root / "custom")
    assert json.loads((root / "custom/summary.json").read_text())["captures"] == ["maya"]
print("54 restores, fork, tamper checks, immutability and custom timing passed")
