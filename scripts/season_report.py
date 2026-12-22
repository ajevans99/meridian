"""Compact paired V3 evidence. Run after the three seasonal trials."""

import argparse
import json
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument(
    "root", type=Path, help="Directory containing the three trial trees"
)
args = parser.parse_args()
previous = json.loads(Path("docs/evidence/refit.json").read_text())
source = previous["annual"]


def summary(config, digest, quality):
    assert quality["missing_or_thin"] == 0
    assert quality["tolerance_bps"] == 1000 and quality["minimum_seats"] == 100
    assert quality["reference_mae_bps"] == 700 and quality["exploratory"]
    return dict(
        seed=config["seed"],
        digest=digest,
        mae_bps=quality["simulated_mae_bps"],
        misses=quality["critical_misses"],
    )


def by_spoke(quality):
    spokes = {}
    for spoke in ("SEA", "MSP", "JFK"):
        errors = [
            cell["absolute_error_bps"]
            for cell in quality["cells"]
            if spoke in cell["route"]
        ]
        assert len(errors) == 24
        spokes[spoke] = dict(
            mae_bps=sum(errors) // 24,
            misses=sum(e > quality["tolerance_bps"] for e in errors),
        )
    return spokes


def original(run):
    return dict(
        **summary(run["config"], run["canonical_digest"], run["quality"]),
        spokes=by_spoke(run["quality"]),
    )


def replication(run):
    return dict(**summary(run, run["digest"], run["quality"]), spokes=run["spokes"])


report = {"version": 1}
for label, proxy in (
    ("duration", "Msp"),
    ("catchment", "Sea"),
    ("transfer-only", "Sea"),
):
    data = json.loads((args.root / label / "evidence.json").read_text())
    annual = data["annual"]
    config = annual["config"]
    assert config["proxy_v3"] == proxy and config["seed"] == 42
    assert config["profile_v2"] == source["config"]["profile_v2"]
    assert config["seasons_v3"] == data["seasons"]["selected"]
    assert config["demand_bps"] == source["config"]["demand_bps"]
    assert annual["references"] == json.loads(
        Path("fixtures/history/v1/manifest.json").read_text()
    )
    assert report.setdefault("engine", annual["engine"]) == annual["engine"]
    pair = data["replications"]
    assert [r["seed"] for r in pair] == [811, 811, 923, 923]
    assert [r["seasons_v3"] for r in pair] == [None, config["seasons_v3"]] * 2
    controls = [original(source), replication(pair[0]), replication(pair[2])]
    assert report.setdefault("v2", controls) == controls
    report[label] = dict(
        config=config,
        training=data["seasons"],
        audit=data["annual_audit"],
        february_digest=data["measurements"]["annual-rebuilt"]["canonical_digest"],
        evaluated=[original(annual), replication(pair[1]), replication(pair[3])],
    )
print(json.dumps(report, indent=2))
