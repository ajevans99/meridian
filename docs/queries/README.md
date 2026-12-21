# Week facts

Build with Rust 1.90 and run from the repository root. Each output path must be new.

```sh
cargo build --release --locked -p meridian-cli
M=target/release/meridian
"$M" week run --out runs/storm
"$M" week resume --checkpoint runs/storm/checkpoint.json --out runs/child
"$M" week explain --checkpoint runs/storm/checkpoint.json --traveler 1 --day 3
"$M" week run --no-storm --out runs/control
python3 scripts/week.py
```

The script profiles the first 10,000-agent run using wall time and child peak RSS, then checks a repeat, restore and no-storm control. Use `--agents 32` for a quick check. With Python DuckDB installed, add `--sql` to verify totals independently against Parquet. To inspect data interactively, run `duckdb < ../../docs/queries/week.sql` inside the published run directory.

## Reading one run

Treat a missing `manifest.json` as an incomplete run. The manifest identifies the synthetic input, policy, model source fingerprint and hashes. A child names its parent's checkpoint ID. The checkpoint records state after the weather intervention and before passenger recovery. Its offset counts committed facts. Resume validates version, engine, offset and content checksum. It requires a compatible build. These checks detect accidental changes. They provide no authentication of untrusted files.

Read the manifest's files in any order and sort by `seq` to reconstruct the ledger. The first sequence is zero. Each directory is one synthetic week, partitioned by event family and UTC scheduled departure date where available, otherwise by opportunity date. The `day` field remains the original service day or opportunity day, indexed from 2026-10-29. Scheduled and actual departure columns count UTC minutes from midnight on that date. Cancelled services have no actual departure.

Use `opportunity` to follow the party from initial search through settlement. The lead represents shared decisions once. Boardings and loyalty use individual traveler IDs. The explanation command follows the selected traveler's history, including shared events, so it can include the lead's ID. Traveler and opportunity zero identify supply rows. Their detail field is the operative seat count. Monetary entries are positive USD cents and the event kind determines the account. Quote and hold amounts are informational. Count only purchases as fares.

Week v1 materializes the small simulation and creates one Arrow batch per nonempty partition. The Parquet files and JSON snapshot are local artifacts. No full-year memory or distributed durability claim follows from this fixture.
