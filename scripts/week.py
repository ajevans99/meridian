"""Measure a local synthetic week, repeat it, restore it and run the control.

Run after cargo build --release --locked -p meridian-cli. Add --sql to run
the independent Parquet checks with the optional duckdb Python package.
"""
import argparse
import hashlib
import json
import resource
import subprocess
import sys
import tempfile
import time
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--binary", type=Path, default=Path("target/release/meridian"))
parser.add_argument("--agents", type=int, default=10_000)
parser.add_argument("--sql", action="store_true")
args = parser.parse_args()


def execute(*cmd):
    return json.loads(subprocess.check_output([args.binary, "week", *cmd]))


def verify(root):
    manifest = json.loads((root / "manifest.json").read_bytes())
    sizes = {}
    assert sum(p["rows"] for p in manifest["files"]) == manifest["rows"]
    for part in [*manifest["files"], manifest["checkpoint"]]:
        path = root / part["path"]
        assert hashlib.sha256(path.read_bytes()).hexdigest() == part["sha256"]
        if "bytes" in part:
            assert path.stat().st_size == part["bytes"]
            family = path.parent.name.removeprefix("family=")
            sizes[family] = sizes.get(family, 0) + part["bytes"]
    assert sizes == manifest["bytes_by_family"]
    if args.sql:
        import duckdb

        sql = Path("docs/queries/week.sql").read_text().replace("'facts/", f"'{root}/facts/")
        db = duckdb.connect()
        statements = db.extract_statements(sql)
        for index, statement in enumerate(statements):
            query = db.execute(statement)
            if index == 2:
                names = [c[0] for c in query.description]
                assert query.fetchone() == tuple(manifest["totals"][key] for key in names)
            if index == 3:
                assert not query.fetchall(), "unexplained cancellation"
        assert len(statements) == 4
        db.close()
    return manifest


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    run = ["run", "--agents", str(args.agents), "--out"]
    start = time.perf_counter()
    baseline = execute(*run, root / "storm")
    elapsed = time.perf_counter() - start
    rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    peak_bytes = rss if sys.platform == "darwin" else 1024 * rss
    original = verify(root / "storm")
    assert execute(*run, root / "repeat") == baseline
    assert verify(root / "repeat") == original
    checkpoint = root / "storm/checkpoint.json"
    assert execute("resume", "--checkpoint", checkpoint, "--out", root / "child") == baseline
    child = verify(root / "child")
    assert child["parent_checkpoint"] == original["checkpoint"]["id"]
    assert child["files"] == original["files"]
    control = execute(*run, root / "control", "--no-storm")
    verify(root / "control")
    assert baseline["facts_sha256"] != control["facts_sha256"]
    assert baseline["totals"]["fares"] == control["totals"]["fares"]
    assert baseline["totals"]["rebooked"] > control["totals"]["rebooked"] == 0
    print(json.dumps(dict(
        config=original["config"], storm=baseline, control=control,
        wall_seconds=round(elapsed, 3), peak_rss_bytes=peak_bytes,
        checkpoint_bytes=checkpoint.stat().st_size,
        parquet_files=len(original["files"]), sql_verified=args.sql,
    ), indent=2))
