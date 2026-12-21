# Follow a disrupted connection

From the repository root, build the CLI and choose unused output directories.

```sh
cargo build --release --locked -p meridian-cli
M=target/release/meridian
"$M" week run --out runs/storm
"$M" week run --no-storm --out runs/control
"$M" week resume --checkpoint runs/storm/checkpoint.json --out runs/resumed
"$M" week explain --checkpoint runs/storm/checkpoint.json --traveler 1 --day 3 > runs/traveler.json
```

Open the JSON in P3's development Explorer when available, or read it directly. Day 3 is Sunday, November 1. Traveler 1 and a companion buy SEA–DTW–JFK. The storm delays flight 3101 by an hour and breaks the connection to 3302. Their party fits the two protected seats on 3701. Repeat with traveler 3 to see what the next party faces. A traveler who shares the booking sees the same commercial decisions and their own boardings.

Use `--agents 300` for a short experiment. Keep `--seed 42` and vary `--price-bps` from 8000 to 13000 to compare demand at 80% and 130% of list prices. The synthetic model is described in [decision 0004](decisions/0004-network-week.md).

Run `python3 scripts/week.py --sql` with DuckDB installed in Python. This runs the release binary repeatedly, restores the checkpoint, compares the control, validates published files and checks the [query catalog](queries/week.sql). Omit the SQL flag for a standard library check without DuckDB. To explore the facts directly, run those statements in DuckDB from the output directory. All amount columns use USD cents.
