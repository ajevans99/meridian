"""Enforce direct workspace edges and reject unreviewed runtime dependencies."""
import json
import subprocess
from pathlib import Path

allowed = {
    "runtime": {"meridian-airline", "meridian-domain", "sha2", "serde_json", "anyhow", "clap", "tokio", "axum", "prost"},
    "domain": set(),
    "core": {"meridian-domain", "serde_json"},
    "client": {"meridian-core", "serde_json", "wasm-bindgen", "uniffi"},
    "lab": {"meridian-core", "meridian-world", "serde_json", "wasm-bindgen", "uniffi"},
    "airline": {"meridian-domain"},
    "world": {"meridian-domain", "meridian-core", "meridian-airline", "sha2", "serde_json", "anyhow"},
    "cli": {"meridian-world", "serde_json", "anyhow", "sha2", "clap", "parquet", "arrow-array"},
}


def violations(name, deps):
    return set(deps) - allowed[name] - {"serde"}


assert violations("core", ["meridian-airline", "tokio"]) == {"meridian-airline", "tokio"}
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"]))
for package in meta["packages"]:
    name = package["name"].removeprefix("meridian-")
    dev = {"criterion", "proptest"} if name == "world" else set()
    bad = violations(name, [
        d["name"] for d in package["dependencies"]
        if d["kind"] != "dev" or d["name"] not in dev
    ])
    if bad:
        raise SystemExit(f"{name}: forbidden dependencies {bad}")
    if name not in {"cli", "runtime"}:
        for path in (Path(package["manifest_path"]).parent / "src").rglob("*.rs"):
            for symbol in ("SystemTime", "Instant::now", "std::fs", "std::net", "thread_rng"):
                if symbol in path.read_text():
                    raise SystemExit(f"{path}: {symbol} belongs in the host")
print("Workspace edges and deterministic source checks passed")
