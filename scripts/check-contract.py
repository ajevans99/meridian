"""Negative compilation checks on isolated copies. First prove the same sources compile."""
from pathlib import Path
import shutil
import subprocess
import tempfile


def run(args, errors=()):
    proc = subprocess.run(args, capture_output=True, text=True)
    output = proc.stdout + proc.stderr
    if bool(proc.returncode) != bool(errors) or not all(e in output for e in errors):
        raise SystemExit(f"Unexpected result from {args}: {output}")
    if errors:
        print(f"{args[0]} rejected mutation ({', '.join(errors)})")


base = Path(__file__).resolve().parents[1]
web = base / "clients/web"
generator = ["python3", base / "scripts/contract.py"]
run(generator + ["--check"])
run(generator + ["--check", "--mutate"], ["stages fixture coverage", "restoration fixture coverage", "stories fixture coverage", "verificationRequired"])
with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    dest = root / "clients/web"
    dest.mkdir(parents=True)
    for path in [*web.glob("*.ts"), *web.glob("tsconfig*.json")]:
        shutil.copy2(path, dest)
    shutil.copytree(web / "wasm", dest / "wasm")
    swift = root / "clients/apple/Contract.swift"
    swift.parent.mkdir()
    shutil.copy2(base / "clients/apple/Contract.swift", swift)
    commands = [
        (["swiftc", "-typecheck", swift, base / "clients/apple/Host/Presentation.swift"], ["switch must be exhaustive", "verificationRequired"]),
        ([web / "node_modules/.bin/tsc", "--noEmit", "-p", dest / "tsconfig.studio.json"], ["booking.ts", "never"]),
    ]
    for command, _ in commands:
        run(command)
    run(generator + ["--mutate", "--out", root])
    for command, messages in commands:
        run(command, messages)
