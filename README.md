# Meridian Air

A fictional airline built in Rust. Meridian World runs a shared booking reducer and a single-writer booking authority under virtual time. Reproduce a sale, restore an interrupted checkout, or branch the hold policy and see who gets seat 12A.

## Performance and recovery

[Read the benchmark report](docs/performance.md), [exercise quorum recovery](docs/recovery.md) or [configure dedicated runners](docs/runners.md). Run the heavier trials separately from the fast workspace suite.

## Connected checkout

[Run the Rust authority and recover a lost checkout](docs/connected.md). Follow [live inventory](docs/search-index.md) or explore the [operator atlas](docs/atlas.md).

## Policy Lab

[Compare three Detroit policies](docs/experiments.md) and follow an individual party through the storm recovery decision. Run the same experiment in a browser or with native Rust workers.

## Booking Lab

[Watch the lost-response checkout](docs/evidence/checkout.mp4) or run the [development clients](docs/booking-lab.md). The browser gallery includes the five-step seat race, recovery after reload and a local traveler-day viewer.

## Run locally

Install rustup and Python 3. The workspace pins Rust 1.90.0. Run from the repository root with fresh output paths.

```sh
sh scripts/check.sh
M=./target/debug/meridian
"$M" run --scenario fixtures/seat-12a/scenario.json --case h300-r330 --out runs/base
"$M" explain --run runs/base
"$M" replay --run runs/base --verify
"$M" resume --run runs/base --after-frame 2 --out runs/resumed
"$M" fork --run runs/base --before-frame 1 --hold-s 420 --out runs/long
"$M" compare runs/base runs/long
```

The five-minute policy gives Leo the seat. A seven-minute hold lets Maya complete payment. All payments are simulated.

## Connecting trips and crash recovery

```sh
"$M" contention
"$M" recovery --dir runs/connecting
cargo bench --locked -p meridian-world --bench booking
```

The first command sends 10,000 requests for 20 places on two legs. The second books DTW–SEA–HND for two, loses the capture reply and shows the order in payment review at expiry. It reopens the journal and queries the synthetic bank. Repeat with the same directory to inspect the recovered confirmation. See the [journal decision](docs/decisions/0002-itinerary-journal.md) for guarantees and limits.

## Operate a synthetic week

[Follow a Detroit storm](docs/week.md) from advance sales to missed connections, recovery and a reconciled Parquet export. Start with `cargo run --locked --release -p meridian-cli -- week run --out runs/storm`.

## Reproduce the DTW flagship year

Start with the [history guide](docs/history-data.md). The [2024 report](docs/data-calibration.md#annual-results) covers Detroit, Seattle, Minneapolis and New York JFK. Its synthetic demand remains exploratory.

## Documentation

[Architecture](ARCHITECTURE.md) · [Implementation plan](IMPLEMENTATION_PLAN.md) · [Progress and limits](docs/progress.md) · [Blueprint PDF](docs/Meridian-Blueprint.pdf)

[First assignment](prompts/01-first-run.md) · [Test oracle](fixtures/seat-12a/README.md) · [Workspace decision](docs/decisions/0001-world-and-core.md) · [API draft](references/meridian-api.v0.1.yaml)

The [initial proposal](docs/archive/meridian-architecture.pdf) is historical. The Rust architecture supersedes its Java stack.
