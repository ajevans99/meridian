"""Compare the V2 peak ceiling alone against published V1 and V2 paired runs."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument("--binary", type=Path, default=Path("target/release/meridian"))
args = parser.parse_args()
evidence = Path("docs/evidence")
v1 = json.loads((evidence / "history.json").read_text())
v2 = json.loads((evidence / "refit.json").read_text())
controls = []
for seed in [42, 143, 271]:
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "peak"
        subprocess.run(
            [
                args.binary,
                "history",
                "run",
                "--out",
                out,
                "--workers",
                "1",
                "--agents",
                "10000",
                "--seed",
                str(seed),
                "--demand-bps",
                "6250",
                "--profile-v2",
                "10000,10000",
                "--wall-seconds",
                "180",
                "--memory-mib",
                "512",
                "--storage-mib",
                "1024",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        run = json.loads((out / "manifest.json").read_text())
        assert len(run["days"]) == 366 and run["warmup_days"] == 365
        q = run["quality"]
        assert q["missing_or_thin"] == 0 and q["tolerance_bps"] == 1000
        base, adjusted = (
            [v1["annual"], v2["annual"]]
            if seed == 42
            else [r for r in v2["replications"] if r["seed"] == seed]
        )
        assert (
            base["quality"]["reference_mae_bps"]
            == q["reference_mae_bps"]
            == adjusted["quality"]["reference_mae_bps"]
        )
        stages = [base["quality"], q, adjusted["quality"]]
        controls.append(
            dict(
                seed=seed,
                control_digest=run["canonical_digest"],
                mae_bps=[s["simulated_mae_bps"] for s in stages],
                misses=[s["critical_misses"] for s in stages],
            )
        )
print(
    json.dumps(
        {"order": ["v1", "peak_ceiling_only", "v2"], "paired": controls}, indent=2
    )
)
