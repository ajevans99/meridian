"""Explicit promotion trials. Only --annual enables a warm year. Run from repo root."""
import argparse
from collections import Counter
from datetime import date, timedelta
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess

import duckdb

parser = argparse.ArgumentParser()
parser.add_argument("--out", type=Path, required=True)
parser.add_argument("--annual", action="store_true")
parser.add_argument("--refit", action="store_true",
                    help="Fit V2 market weights and bound peaks at the summer level")
parser.add_argument("--seasons", action="store_true",
                    help="Extend V2 with nearest-spoke transfer and two seasonal rates")
parser.add_argument("--fixed-calendar", action="store_true",
                    help="Isolate market transfer by preserving V2 intensity levels")
parser.add_argument("--duration-proxy", action="store_true",
                    help="Use the alternative nearest-duration transfer with --seasons")
parser.add_argument("--replicate", action="store_true",
                    help="Compare the refit with its predecessor on two additional seeds")
parser.add_argument("--binary", type=Path, default=Path("target/release/meridian"))
args = parser.parse_args()
if args.fixed_calendar and not args.seasons:
    parser.error("--fixed-calendar requires --seasons")
if args.duration_proxy and not args.seasons:
    parser.error("--duration-proxy requires --seasons")
if args.seasons and not args.refit:
    parser.error("--seasons requires --refit")
if args.replicate and not (args.annual and args.refit):
    parser.error("--replicate requires --annual --refit")
args.out.mkdir(parents=True, exist_ok=False)
results = {"profile": "dtw-v1", "measurements": {}}
demand_bps = 10000
profile_v2 = None
seasons_v3 = None
limits = {"wall-seconds": 180, "memory-mib": 512, "storage-mib": 1024}


def read(file):
    return json.loads(file.read_bytes())


def verify(folder, manifest):
    assert manifest["flagship"] == "DTW"
    for item in manifest["checkpoints"]:
        buf = (folder / item["path"]).read_bytes()
        assert len(buf) == item["bytes"] and sha256(buf).hexdigest() == item["sha256"]
    totals = Counter()
    start = max(date(2024, 1, 1), date.fromisoformat(manifest["start"]))
    assert len(manifest["days"]) == max(0, (date.fromisoformat(manifest["end"]) - start).days)
    for i, row in enumerate(manifest["days"]):
        assert row["date"] == (start + timedelta(days=i)).isoformat()
        assert sum(f["rows"] for f in row["files"]) == row["events"]
        assert row["kinds"]["departure"] + row["kinds"].get("cancel", 0) == 12
        totals.update(row["kinds"])
        for f in row["files"]:
            buf = (folder / f["path"]).read_bytes()
            assert len(buf) == f["bytes"] and sha256(buf).hexdigest() == f["sha256"]
    assert sum(totals.values()) == manifest["events"]
    return totals


def trial(name, start, end, agents=10000, workers=2, checkpoint=None, storm=True, fault=None, seed=42):
    folder = args.out / name
    mode = ["resume", "--checkpoint", checkpoint] if checkpoint else [
        "run", "--start", start, "--agents", str(agents), "--demand-bps", str(demand_bps), *([] if storm else ["--no-storm"])]
    if not checkpoint:
        mode += ["--seed", str(seed)]
        if profile_v2:
            mode += ["--profile-v2", ",".join(map(str, profile_v2))]
    if not checkpoint and seasons_v3:
        mode += ["--seasons-v3", ",".join(map(str, seasons_v3))]
        if args.duration_proxy:
            mode.append("--duration-proxy")
    budget = dict(limits)
    if fault:
        budget.update(fault)
    command = [args.binary, "history", *mode, "--workers", str(workers), "--out", folder, "--end", end]
    for key, value in budget.items():
        command.extend(["--" + key, str(value)])
    p = subprocess.run(command, capture_output=True, text=True)
    if fault:
        assert p.returncode and not (folder / "manifest.json").exists(), p.stdout
        partial = read(folder / "progress.json")
        assert "budget" in partial["reason"] and not (folder / ".staging").exists(), partial
        saved = folder / partial["last_checkpoint"]
        assert sha256(saved.read_bytes()).hexdigest() == partial["sha256"]
        return saved
    if p.returncode:
        raise RuntimeError(f"{name}: {p.stderr}")
    m = read(folder / "manifest.json")
    assert results.setdefault("engine", m["engine"]) == m["engine"], "engine changed during trials"
    counts = verify(folder, m)
    summary = json.loads(p.stdout)
    print(name, summary, flush=True)
    results["measurements"][name] = {**summary, "workers": workers,
                                     "agents": m["config"]["agents"], "kinds": dict(counts)}
    return m


def cold_copy(name, boundary):
    folder = args.out / name
    copy = args.out / (name + "-cold.json")
    shutil.copyfile(folder / "checkpoints" / (boundary + ".json"), copy)
    return copy


def check_month(name, m, boundary, end):
    saved = cold_copy(name, boundary)
    month = trial(name + "-rebuilt", None, end, workers=1, checkpoint=saved)
    assert month["parent_checkpoint"] == sha256(saved.read_bytes()).hexdigest()
    assert month["origin"] == "regenerated" and month["baseline_id"] == m["baseline_id"]
    original = [d for d in m["days"] if boundary <= d["date"] < end]
    assert month["days"] == original and len(original) == 29
    assert month["checkpoints"][-1]["sha256"] == next(
        x["sha256"] for x in m["checkpoints"] if x["date"] == end)


def sql_check(name, m):
    db = duckdb.connect(config={"threads": "2", "memory_limit": "384MB"})
    # Materialize a narrow projection once, without trusting manifest aggregates.
    src = str(args.out / name / "facts/segment=*/date=*/family=*/*.parquet")
    db.execute("CREATE TABLE facts AS SELECT seq,day,kind,flight,traveler,opportunity,route,"
               "units,cents,detail FROM read_parquet(?, hive_partitioning=false)", [src])
    def one(query):
        return db.execute(query).fetchone()[0]
    assert one("SELECT count(DISTINCT seq) FROM facts") == m["events"]
    assert one("""SELECT count(*) FROM (
       SELECT flight FROM facts WHERE kind IN ('departure','board','cancel') GROUP BY flight
       HAVING sum(IF(kind='board',units,0)) > sum(IF(kind='departure',units,0))
          OR count(*) FILTER(kind IN ('departure','cancel')) <> 1)""") == 0
    db.execute("""CREATE VIEW flights AS SELECT f.flight, f.route, f.day,
        f.detail::JSON->>'tail' AS tail,
        f.day*1440+(f.detail::JSON->>'scheduled')::INT+coalesce(d.units::INT,0) AS dep,
        f.day*1440+(f.detail::JSON->>'arrival')::INT+coalesce(d.units::INT,0) AS arr
        FROM facts f LEFT JOIN facts d ON d.kind='delay' AND f.flight=d.flight WHERE f.kind='departure'""")
    assert one("""SELECT count(*) FROM (SELECT *, lag(arr) OVER w AS prev,
        lag(right(route,3)) OVER w AS prev_station FROM flights
        WINDOW w AS (PARTITION BY tail ORDER BY dep))
        WHERE dep<prev+45 OR left(route,3)<>prev_station""") == 0
    connections, errors = db.execute("""SELECT count(*),count(*) FILTER (
        WHERE right(a.route,3)<>'DTW' OR left(b.route,3)<>'DTW' OR a.arr+45>b.dep)
        FROM facts x JOIN facts y ON x.opportunity=y.opportunity AND x.seq<y.seq
        JOIN flights a ON a.flight=x.flight JOIN flights b ON b.flight=y.flight
        WHERE x.kind='board' AND y.kind='board'""").fetchone()
    assert connections > 0 and not errors
    counts = {}
    for label, kind, field in [("fares","book","cents"),("refunds","refund","cents"),
                               ("points","loyalty","units"),("boardings","board","units"),
                               ("seats","departure","units")]:
        total = one(f"SELECT coalesce(sum({field}),0) FROM facts WHERE kind='{kind}'")
        assert total == sum(x[label] for x in m["months"])
        counts[label] = total
    assert counts["points"] == 100 * counts["boardings"]
    results[name + "_audit"] = {**counts,"connections":connections}
    db.close()


def forecast(source, factor, name):
    base = results["measurements"][source]
    forecast = {k: int(base[k] * factor) for k in ("wall_ms", "events", "bytes")}
    forecast["kinds"] = {k: round(v * factor) for k, v in base["kinds"].items()}
    forecast["peak_rss_bytes"] = max(base["peak_rss_bytes"], results["measurements"]["small"]["peak_rss_bytes"])
    # Twofold margin on the planning projection. The host also enforces hard run limits.
    assert forecast["wall_ms"] * 2 < limits["wall-seconds"] * 1000
    assert forecast["peak_rss_bytes"] * 2 < limits["memory-mib"] * 2**20
    assert forecast["bytes"] * 2 < min(shutil.disk_usage(args.out).free, limits["storage-mib"] * 2**20)
    results[name + "_forecast"] = forecast


def fit():
    # July 2023 is fully preceded by 30 simulated days (max lead 28).
    # Train only on the four segment directions with July history. Keep JFK unseen.
    targets = {}
    for line in Path("fixtures/history/v1/t100.jsonl").read_text().splitlines():
        r = json.loads(line)
        key = r["origin"] + "-" + r["destination"]
        if r["year"] == 2023 and r["month"] == 7 and "JFK" not in key:
            targets["2023-07/" + key] = r["boardings"] * 10000 // r["seats"]
    assert len(targets) == 4
    scores = {}
    global demand_bps
    for demand_bps in (2500, 3750, 5000, 6250, 7500, 8750, 10000, 11250, 12500):
        run = trial("fit-" + str(demand_bps), "2023-06-01", "2023-08-01", workers=1)
        train = run["training_seats_boardings"]
        assert all(train[k][0] >= 100 for k in targets)
        scores[demand_bps] = sum(abs(train[k][1]*10000//train[k][0]-target)
                                 for k, target in targets.items()) / len(targets)
    demand_bps = min(scores, key=lambda k: (scores[k], k))
    results["fit"] = {"mae_bps_by_multiplier": scores, "selected_bps": demand_bps,
                      "target_bps": targets, "training_month": "2023-07"}
    print("DTW demand fit", results["fit"], flush=True)


def fit_markets(targets):
    # Fit on the same 2023 markets as V1, with independent training populations.
    # Vary a single elasticity instead of selecting separate knobs per spoke.
    global profile_v2
    seeds = (11, 23, 37)

    def observations(power):
        samples = {}
        for seed in seeds:
            run = trial(f"market-{power}-{seed}", "2023-06-01", "2023-08-01",
                        workers=1, seed=seed)
            train = run["training_seats_boardings"]
            assert all(train[k][0] >= 100 for k in targets)
            samples[seed] = {k: train[k][1] * 10000 // train[k][0] for k in targets}
        return samples

    initial = observations(0)
    ratios = []
    for spoke in ("SEA", "MSP"):
        keys = [k for k in targets if spoke in k]
        assert len(keys) == 2
        observed = sum(row[k] for row in initial.values() for k in keys)
        if observed == 0:
            raise ValueError(f"cannot fit {spoke} without training boardings")
        ratios.append((sum(targets[k] for k in keys) * len(seeds), observed))
    candidates = []
    for power in range(5):
        profile_v2 = [max(1, min(20000, 10000 * (a**power) // (b**power)))
                      for a, b in ratios]
        samples = observations(power) if power else initial
        error = sum(abs(row[k] - targets[k]) for row in samples.values() for k in targets)
        candidates.append(dict(power=power, weights=profile_v2, samples=samples,
                               total_absolute_error_bps=error))
    best = min(candidates, key=lambda c: (c["total_absolute_error_bps"], c["power"]))
    profile_v2 = best["weights"]
    results["profile"] = "dtw-v2"
    results["markets"] = dict(candidates=candidates, selected_power=best["power"],
                              spoke_order=["SEA", "MSP"], weights=profile_v2)
    print("DTW market fit", profile_v2, flush=True)


def fit_seasons():
    # January 2023 has no preceding simulated December. October is a 31-day
    # ordinary period with 30 days of burn-in, free of holiday and summer lifts.
    global seasons_v3
    targets = {1: {}, 7: {}}
    for line in Path("fixtures/history/v1/t100.jsonl").read_text().splitlines():
        row = json.loads(line)
        route = row["origin"] + "-" + row["destination"]
        if row["year"] == 2023 and row["month"] in targets and "JFK" not in route:
            group = targets[row["month"]]
            assert route not in group and row["seats"] >= 100
            group[route] = row["boardings"] * 10000 // row["seats"]

    selected = [100, 135]
    scores = {}
    for i, (reference, month, grid) in enumerate([
        (1, 10, range(90, 111, 5)), (7, 7, range(115, 136, 5))
    ]):
        assert len(targets[reference]) == 4
        errors = {}
        for level in grid:
            seasons_v3 = selected.copy()
            seasons_v3[i] = level
            errors[level] = 0
            for seed in (11, 23, 37):
                run = trial(f"season-{month}-{level}-{seed}",
                            f"2023-{month-1:02}-01", f"2023-{month+1:02}-01",
                            workers=1, seed=seed)
                for route, target in targets[reference].items():
                    seats, boarded = run["training_seats_boardings"][f"2023-{month:02}/{route}"]
                    assert seats >= 100
                    errors[level] += abs(boarded * 10000 // seats - target)
        selected[i] = min(errors, key=lambda level: (errors[level], level))
        scores[reference] = dict(simulated_month=month, total_absolute_error_bps=errors)

    seasons_v3 = selected
    results["profile"] = "dtw-v3"
    results["seasons"] = dict(targets=targets, scores=scores, selected=selected,
                              seeds=[11, 23, 37], transferred_from=run["config"]["proxy_v3"].upper())
    print("DTW season fit", results["seasons"], flush=True)


fit()
if args.refit:
    fit_markets(results["fit"]["target_bps"])
if args.fixed_calendar:
    seasons_v3 = [100, 135]
    results["profile"] = "dtw-v3-transfer-only"
    results["seasons"] = dict(selected=seasons_v3)
elif args.seasons:
    fit_seasons()
week = trial("storm", "2024-01-08", "2024-01-15")
normal = trial("normal", "2024-01-08", "2024-01-15", storm=False)
parallel = trial("serial", "2024-01-08", "2024-01-15", workers=1)
assert week["days"] == parallel["days"] and week["days"] != normal["days"]
trial("small", "2024-01-08", "2024-01-15", agents=2500)
forecast("storm", 31/7, "month")
month = trial("month", "2024-01-01", "2024-02-01")
sql_check("month", month)
forecast("month", 91/31, "quarter")
quarter = trial("quarter", "2024-01-01", "2024-04-01")
sql_check("quarter", quarter)
check_month("quarter", quarter, "2024-02-01", "2024-03-01")
for key, value in [("wall-seconds",0), ("memory-mib",1), ("storage-mib",2)]:
    checkpoint = trial("cut-" + key, "2024-01-01", "2024-04-01", agents=1000, fault={key:value})
    resumed = trial("recover-" + key, None, "2024-04-01", checkpoint=checkpoint)
    if key == "wall-seconds":
        uncut = trial("uncut", "2024-01-01", "2024-04-01", agents=1000)
    assert resumed["days"] == [d for d in uncut["days"] if d["date"] >= resumed["start"]]
peak = trial("peak", "2024-11-01", "2025-01-01")
high, ordinary = [], []
for d in peak["days"]:
    s = d["date"][5:]
    group = high if "11-21" <= s <= "11-29" or s >= "12-15" else ordinary
    group.append(d["kinds"].get("intent",0))
assert sum(high)/len(high) > sum(ordinary)/len(ordinary)
results["holiday_intents_per_day"] = [sum(high)/len(high), sum(ordinary)/len(ordinary)]
results["quarter_quality"] = quarter["quality"]
# Scale including annual warm-up and checkpoint overhead for planning.
forecast("quarter", 366/91, "annual")
projection = results["annual_forecast"]
projection["wall_ms"] *= 2
projection["bytes"] += 12 * max(c["bytes"] for c in quarter["checkpoints"])
assert projection["bytes"] * 2 < min(shutil.disk_usage(args.out).free, limits["storage-mib"] * 2**20)
assert projection["wall_ms"] * 2 < limits["wall-seconds"] * 1000
if args.annual:
    baseline = trial("annual", "2023-01-01", "2025-01-01")
    assert baseline["warmup_days"] == 365 and len(baseline["days"]) == 366
    assert len(baseline["months"]) == 12 and baseline["classification"] == "exploratory"
    sql_check("annual", baseline)
    check_month("annual", baseline, "2024-02-01", "2024-03-01")
    edges = [x for x in baseline["checkpoints"] if x["date"] in {"2024-01-01","2025-01-01"}]
    assert len(edges)==2 and all(x["future_bookings"] and x["repeat_travelers"] for x in edges)
    assert edges[1]["points"] - edges[0]["points"] == results["annual_audit"]["points"]
    results["annual"] = {key:baseline[key] for key in (
        "baseline_id","canonical_digest","engine","config","international","classification",
        "quality","months","references","limits","warmup_days")}
    results["annual"]["boundaries"] = edges

def by_spoke(run):
    result = {}
    for spoke in ("SEA", "MSP", "JFK"):
        q = run["quality"]
        errors = [r["absolute_error_bps"] for r in q["cells"] if spoke in r["route"]]
        assert len(errors) == 24
        result[spoke] = dict(mae_bps=sum(errors)//24,
                             misses=sum(e > q["tolerance_bps"] for e in errors))
    return result


if args.replicate:
    selected = (profile_v2, seasons_v3)
    control = (profile_v2 if args.seasons else None, None)
    results["replications"] = []
    for seed in ((811, 923) if args.seasons else (143, 271)):
        for profile_v2, seasons_v3 in (control, selected):
            name = f"replicate-{seed}-v{3 if seasons_v3 else 2 if profile_v2 else 1}"
            run = trial(name, "2023-01-01", "2025-01-01", seed=seed)
            assert len(run["days"]) == 366 and run["warmup_days"] == 365
            results["replications"].append({
                "seed": seed, "profile_v2": profile_v2, "digest": run["canonical_digest"],
                "quality": {k: v for k, v in run["quality"].items() if k != "cells"},
                **({"seasons_v3": seasons_v3, "spokes": by_spoke(run)} if args.seasons else {}),
            })
(results_path := args.out / "evidence.json").write_text(json.dumps(results, indent=2)+"\n")
print("Verified", results_path)
