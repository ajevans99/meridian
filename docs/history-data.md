# DTW history · V1 data dictionary and sampling guide

The default is an exploratory, fully synthetic domestic reconstruction. It links household decisions to individual flight legs and includes explicitly unvalidated international demand assumptions. Training samples and holdouts are artificial. Reproducible output does not establish a match to a real carrier.

## Try a small cold start

From the project root use a new output directory for each command. The upper date bound is exclusive. A cold start has no carry-in sales or balances. Use it only to test mechanics or estimate resources.

```sh
cargo build --release --locked -p meridian-cli
M=target/release/meridian
"$M" history run --start 2024-01-01 --end 2024-01-08 --agents 1000 \
  --workers 2 --seed 42 --out runs/sample \
  --wall-seconds 120 --memory-mib 512 --storage-mib 128
```

Use `--no-storm` to disable the scheduled closures. Use `--inputs fixtures/history/v1` to load a pinned normalized release from disk. The embedded copies are the default. Changing a file requires refreshing its checksum and documenting its transformation. No downloader or personal data is required.

## Rebuild a month from a cold copy

Run the year only after resource estimates and stage checks. The following ceilings are explicit examples. Adjust to the host and population. Default warm-up starts at 2023-01-01 UTC. The first reported date is 2024-01-01 and the closing checkpoint is 2025-01-01, including open commitments beyond the year.

```sh
"$M" history run --agents 10000 --demand-bps 6250 --seed 42 --workers 2 --out runs/base \
  --wall-seconds 1200 --memory-mib 1024 --storage-mib 2048
cp runs/base/checkpoints/2024-02-01.json runs/feb-opening.json
"$M" history resume --checkpoint runs/feb-opening.json --end 2024-03-01 \
  --workers 1 --out runs/feb --wall-seconds 180 --memory-mib 512 --storage-mib 256
python3 - <<'PY'
from pathlib import Path
import json
def read(name):
    return json.loads(Path("runs", name, "manifest.json").read_bytes())
year, child = read("base"), read("feb")
expected = [(d["date"], d["digest"]) for d in year["days"] if d["date"].startswith("2024-02")]
assert len(expected) == 29
assert year["baseline_id"] == child["baseline_id"]
assert expected == [(d["date"], d["digest"]) for d in child["days"]]
PY
```

The checkpoint alone is enough with a compatible build and the pinned reference inputs. Each file names a state at midnight **before** that date's events. A segment ends at a month boundary or the requested end. Never union original and regenerated copies of the same days.

## Publication contract

- Only `manifest.json` marks a complete run. The baseline ID binds the initialization date, source manifest, configuration and engine fingerprint. Origin distinguishes original from regenerated rows through their containing manifest. Parent checkpoint hashes identify regenerated segments.
- The checkpoint catalog includes byte count, checksum, next date, pending opportunities, future bookings, total points and repeat travelers. Warm-up affects all of these. The output omits pre-2024 facts.
- Days list the ordered-fact digest, counts by kind and Parquet paths, byte lengths, family, row counts and file checksums. The canonical digest covers ordered day/digest pairs. Compare those pairs across runs, independent of metadata, encoding or worker count.
- Months summarize the reported days, including partial first or last months. The quality report evaluates only complete route-months. A missing or thin holdout stays visible. A partial or cold trial cannot establish full-year quality.
- On budget exhaustion, read `progress.json` and use its `last_checkpoint` relative to the failed output as input to `history resume` with a fresh destination. The unfinished segment is discarded. Raise limits if the segment cannot fit. Storage must cover the opening checkpoint plus a 16 KiB recovery allowance. If even that is impossible, no simulation begins.
- Limits are cooperative safeguards. The host checks elapsed time and resident memory between simulated days and partition writes. Linux records process high-water RSS. Other platforms sample RSS via `ps`. A single allocation, day or file synchronization may exceed a limit before the next check. Storage counts serialized bytes, excluding filesystem overhead. Provision free space separately. A hard process kill may leave a private staging directory. Never interpret it as published data.

## Read one run

Use DuckDB from a complete output directory. Read the listed partitions only. All families have the same schema. This example samples every hundredth household lead with a reproducible offset, then retrieves all of those households’ decisions. For unbiased research, vary offsets and stratify by market, season and purpose.

```sql
CREATE VIEW history AS
SELECT * FROM read_parquet('facts/segment=*/date=*/family=*/*.parquet', hive_partitioning=true);
SELECT seq, day, traveler, opportunity, kind, flight, route, units, cents
FROM history WHERE traveler > 0 AND traveler % 100 = 17
ORDER BY seq;
```

| Field | Meaning |
|---|---|
| `seq` | Unsigned global event index. Warm-up consumes sequence numbers. Sort on this after scanning partitions. |
| `day` | Signed UTC day index relative to 2024-01-01. Bookings and boardings can occur on different dates. |
| `kind` | Event name in the table below. |
| `traveler` | Synthetic party lead. A two-person household occupies consecutive IDs starting at the lead. Zero denotes a flight-only event. |
| `opportunity` | Intent key preserved across repeat searches, booking, boarded legs and settlement. Zero denotes an operational record. |
| `flight` | Dated operating leg key. Zero when the record is for an itinerary or demand. Use the flight list in book detail for segment joins. |
| `route` | Origin-destination market for shopping or purchases, direct leg for flight-specific rows. |
| `cents` | USD cents for the whole party. Only book and refund enter fare accounting. |
| `units` | Kind-dependent quantity. Never sum across unrelated kinds. |
| `detail` | JSON object carrying context such as offer weights, selected candidate, timing or disruption reason. |

| Family | Kinds and interpretation |
|---|---|
| demand | intent, search, wait, competitor, abandon. Units count party members. Search alternatives are first bank, second bank, competitor, wait and abandon in that order. |
| sales | book. One receipt per purchased opportunity, even on two flights. Units count people. |
| operations | departure gives offered seats, cancel gives withdrawn seats, board gives people on one leg, delay gives minutes. |
| outcomes | refund gives affected people and the positive amount to subtract. Loyalty units are total points earned by the party on that leg. |

Measure occupancy as boarding units divided by departure units. Count a connection twice for boardings but once for purchases. A traveler sampling frame excludes households without events unless reconstructed from the opening checkpoint. Joining only on in-year purchases drops carry-in passengers. Classify those separately, along with year-end bookings awaiting flights. Keep unserved demand and rejected offers labeled as modeled. Neither the holdout nor the simulation identifies true willingness to pay or retention effects.
