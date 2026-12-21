# Detroit reference data and validation v1

**Exploratory synthetic reconstruction.** The five excerpts exercise offline import, fitting and scoring. No government files were downloaded. Each source name identifies the format it models. The records, dates, sample weights, coverage and permission statement describe fictional inputs only. These examples provide no evidence about any real airline or passenger.

## Rebuild and inspect

`history run` embeds [the v1 manifest](../fixtures/history/v1/manifest.json) and its five UTF-8 JSON Lines files. Supply `--inputs fixtures/history/v1` to read the same files through the CLI. A bounded January smoke test uses a cold start and excludes February 1.

```sh
cargo test --locked -p meridian-world --test calibration
cargo run --locked -p meridian-cli -- history run --inputs fixtures/history/v1 \
  --out runs/january-reference --start 2024-01-01 --end 2024-02-01 \
  --agents 1000 --wall-seconds 120 --memory-mib 256 --storage-mib 128
```

Use a new output directory for each invocation. The run manifest includes the source pins under `references`, fitted fare under `config.fare_cents`, and scoring results under `quality`. Check the missing cell count before interpreting a comparison. A January run cannot establish annual quality.

The reader accepts only the five named excerpts, the v1 synthetic terms, geography, as-of date, vintage and transform identifiers. V1 permits variations in the records and their pins for fixture tests. It verifies each SHA-256 over the file bytes, including newlines. A file can have up to 100,000 rows. Unknown fields, malformed JSON and invalid keys quarantine the line. The first valid record per key wins. The report retains one-based line numbers and reasons, excluding raw payloads. Unexpected raw or accepted counts, an empty source, missing training or incomplete target coverage reject the import. Input changes require explicit pin changes and alter the baseline ID. Keep original archives separate from normalized excerpts and derived runs. A real release needs a new provenance and permissions review.

## Normalized excerpts

| Source | Accepted / supplied | Meaning and limits |
| --- | ---: | --- |
| BTS performance | 5 / 7 | Synthetic carrier MN, unique flight ID and airport codes. Local departure uses one-based 2024 service day, minute since midnight and signed UTC offset minutes. Standard offsets are −300 at DTW/JFK, −360 at MSP and −480 at SEA. V1 advances clocks at 02:00 standard on day 70 and rolls back at 02:00 daylight on day 308. The sample rejects a spring gap and a duplicate, distinguishes both fall folds and carries a SEA departure into 2025 UTC. Null landing counts a cancellation. A different landing airport counts a diversion. |
| BTS T-100 | 80 / 80 | Each directed route-month has performed departures, total offered seats on those departures and boardings. Divide once by the reported seats. There are eight training cells and 72 targets. |
| BTS DB1B | 5 / 5 | Quarter, purchase ID, one-way path, USD cents and positive expansion weight. A weighted SEA–DTW–MSP purchase contributes one journey and two coupons per represented traveler. Join adjacent airport pairs to the network. Never count a connecting sale as two journey fares or infer boardings from coupons. The excerpt represents 60 journeys and 70 coupons. |
| NOAA hourly | 3 / 4 | K plus the airport code identifies the station. Observation and release are UTC minutes from 2024-01-01 00:00Z, the same epoch used for normalized departures. Only observations released by the requested instant are visible. Latest missing wind stays missing. One stale station is quarantined. Only DTW and SEA have observations. |
| Census population | 4 / 4 | Exclusive synthetic catchments assign one county key each to DTW (26163), SEA (53033), MSP (27053) and JFK (36081). Counts represent people in a fictional 2023 snapshot. No cross-county travel or overlapping catchments are modeled. |

Performance, weather and population are coverage checks. Only the fitted fare enters shopping. Weather exposure, catchment demand, conversion, rejected offers, willingness to pay, international demand and real-world predictive accuracy remain unvalidated. A search can repeat within one opportunity. Neither is a passenger count.

## Fixed scoring protocol 1

1. Reserve all 2024 observations and both JFK directions before fitting. Train on synthetic 2023 DTW–SEA and DTW–MSP in both directions. The DB1B direct fare is the integer weighted mean of the direct purchases, (10 × 20,000 + 20 × 17,000) / 30 = **18,000 cents**. Connecting fares do not enter this estimate.
2. Use one constant reference predictor across every cell. Pool January and July 2023 T-100 boardings and seats on training markets, then truncate 10,000 times their ratio to **6,796 basis points**. No 2024 outcomes or JFK observations enter either estimate. The synthetic generator deliberately shares assumptions across years, so this split tests data flow only.
3. Score each 2024 directed route-month separately. The 24 JFK cells test an unseen market and a later period together. The other 48 test a later period. Compare actual simulated boarding units divided by operated seat units with that cell's T-100 ratio. Both ratios truncate to basis points before subtraction. Each side requires at least 100 seats. Missing, repeated, invalid or undersized groups have no simulated score.
4. Any absolute error above 1,000 basis points (10 percentage points) is a critical miss. The comparison uses equal cell weights and unrounded error sums. The two displayed mean absolute errors truncate to integer basis points on the same supported subset. They are null if the subset is empty. The simulation must cover all 72 cells to beat or tie the reference. An aggregate win cannot excuse a critical miss. Even perfect synthetic scores retain the exploratory label.

Version threshold, sample, split or transform changes explicitly. The regression tests change training and reserved rows independently and check both sides of the tolerance boundary.

## Cold-start check

The 1,000-agent January command above at seed 42 produced 2,094 events. Embedded and directory inputs produced the same canonical digest in the same build. All six January cells exceeded the tolerance. Mean absolute error was 3,877 basis points versus 649 for the reference. The other 66 cells were missing by design. With no advance bookings at the cold start, this smoke run checks the failure path. Use the warmed run's own report to assess the annual simulation.

## Annual results

Rebuild from the repository root with Python 3 and DuckDB installed. Use a fresh directory. Omit the last flag to stop before warm-up and the full year.

```sh
cargo build --release --locked -p meridian-cli
python3 scripts/history.py --out runs/validation --annual
```

The first pilot at the CLI default of 10,000 demand basis points filled 74,531 of 78,912 seats. It missed 70 of 72 route-months. We saw that result before introducing the fit, so this evaluation is exploratory even though the search uses only training data. Reserve fresh data before making any predictive claims.

The script tries nine intensity multipliers from 25% to 125% in 12.5 percentage point steps. Each run starts June 1, 2023 and scores July occupancy in both directions between DTW and SEA or MSP. Minimum mean absolute error wins, then the smaller multiplier. The winner at 62.5% scored 561.75 basis points. This rescales the probability of forming an intent. It leaves the validation criteria unchanged.

After a full 2023 warm-up, 10,000 synthetic people generated 264,516 events in 366 days. There were 57,109 boardings across 78,912 seats (72.4%). **21 of 72** supported route-months missed tolerance. Mean error was 7.26 percentage points versus 7.00 for the constant predictor. Keep the dataset exploratory and investigate seasonal and market errors before expanding geography.

[Evidence](evidence/history.json) includes each cell, inputs, opening and closing obligations, monthly totals, forecasts and measurements. The quarter projected 187,367 events and 50.9 MB. The year used 56.1 MB and took 12.04 s with two workers on this host, including warm-up. Peak RSS was 10.8 MB. The forecast underestimated volume. Retain recovery headroom and remeasure at larger sizes. A second run with one worker reproduced every daily digest and checkpoint. A cold February rebuild matched all 29 days and the closing checkpoint.

### Follow two travelers

Filter the [Parquet facts](history-data.md) by opportunity and order by sequence.

* On January 1 traveler 2324 resumed opportunity 365002324 from the prior year and paid $261 for SEA–JFK. On January 6 they boarded 37106 into Detroit and 37111 onward, earning 200 points. Count one sale and two boardings.
* On January 7 traveler 275 bought MSP–DTW for $180 under opportunity 372000275. The January 14 disruption on 37908 generated a $180 refund. The sale contributed zero net revenue.
