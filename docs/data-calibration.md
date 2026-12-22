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

## Market refit

The V2 profile is an opt-in experiment on the existing four-airport network. The original CLI behavior and [P5 measurements](evidence/history.json) remain available. To reproduce the complete comparison, use the release build and Python environment above.

```sh
python3 scripts/history.py --out runs/refit --refit --annual --replicate
```

Omit `--replicate` to skip four extra annual runs. Omit both `--annual` and `--replicate` for the staged trials alone. To replay the selected parameters directly, add `--profile-v2 12464,8578` alongside `--demand-bps 6250` in the [annual command](history-data.md#rebuild-a-month-from-a-cold-copy). Resume uses the checkpoint's configuration.

### Training procedure

Keep the first-stage demand multiplier at the optimum from the original grid. For the second stage simulate June and July 2023 using seeds 11, 23 and 37. For each of SEA and MSP, divide the mean July target occupancy by the mean simulated occupancy over those seeds and both directions. Exclude JFK and every 2024 observation. For each common exponent from zero through four, raise both ratios to that power, multiply by 10,000, truncate and bound to [1, 20,000]. Choose the smallest summed absolute error across all twelve seed and route pairs, breaking ties toward lower exponents. DTW and JFK stay at 10,000. The [design decision](decisions/0005b-market-fit.md) explains the separate holiday assumption.

### Evaluation

Seed 42 remains the original reporting population. The table groups its 72 directed route-months by spoke. Absolute errors are truncated to whole basis points after averaging. A miss exceeds 1,000 basis points.

| Spoke | V1 MAE | V2 MAE | V1 misses | V2 misses |
|---|---:|---:|---:|---:|
| SEA | 515 | 492 | 3 | 5 |
| MSP | 902 | 401 | 12 | 0 |
| JFK | 761 | 852 | 6 | 9 |
| All | 726 | 582 | 21 | 14 |

V2 improves aggregate error beyond the 700 basis point reference. All of the reduction in critical misses comes from MSP. The number of misses increased at SEA and JFK. JFK is the only spoke absent from fitting. This regression is one reason to retain the default profile and keep both datasets exploratory.

### Replication

The selected exponent was two. On the twelve training comparisons, summed absolute error fell from 8,203 to 3,008 basis points. The warmed V2 reporting year contained 247,716 events with 54,848 boardings and 10,041 connections. The cold February rebuild reproduced all 29 days and the closing checkpoint. Running the default V1 configuration in the new engine also reproduced the original annual canonical digest, monthly summaries and quality scores.

Two additional seeds reran both models with the same initial population within each pair. No settings were changed between seeds.

| Seed | V1 MAE | V2 MAE | V1 misses | V2 misses |
|---|---:|---:|---:|---:|
| 143 | 755 | 688 | 22 | 18 |
| 271 | 796 | 672 | 25 | 18 |

Fresh seeds test population sensitivity only. These runs share the synthetic reference data and we saw the 2024 errors before developing V2. New observations are needed for a blind evaluation. The [refit evidence](evidence/refit.json) retains the fit, all original-seed cells, replication summaries, event digests and config from the generated evidence file.

### Separate peak demand from destination choice

Run `python3 scripts/peak_control.py` after building the release CLI. This keeps V2's peak ceiling and restores equal destination weights for the same three annual runs. The [paired results](evidence/peak-control.json) show mean absolute error in basis points.

| Seed | V1 | Ceiling only | Ceiling and fitted weights |
|---|---:|---:|---:|
| 42 | 726 | 605 | 582 |
| 143 | 755 | 696 | 688 |
| 271 | 796 | 736 | 672 |

For seed 42, lowering the holiday ceiling alone accounts for 121 of the 144 basis points of improvement. Destination weighting adds 23 basis points of improvement with that ceiling in place. The split changes materially with seed. In particular, the ceiling alone still trails the reference for seed 271. The largest apparent gain in the original population therefore depends on an unmeasured holiday assumption. Prioritize independent peak-period observations before adopting a default. These runs do not isolate interactions with the original, higher ceiling.

## Seasonal transfer

The optional V3 model transfers a destination weight to the previously unobserved market and refits two demand levels. The [decision](decisions/0005c-season-transfer.md) explains why the first transfer used scheduled duration, how its failure led us to test synthetic catchment size, and why the comparison remains exploratory. We had seen the 2024 errors before choosing these models. No JFK boarding observations or 2024 traffic rows entered the fitting grid. Fresh seeds measure sensitivity to synthetic household draws only.

### Reproduce the three comparisons

Use the same release build and DuckDB setup as the annual trial. Use fresh output paths. The comparison script checks adjacent control digests and emits the [compact evidence](evidence/seasonal.json). Each directory also contains its own 72-cell detail and monthly summaries.

```sh
python3 scripts/history.py --out runs/duration --refit --annual --replicate --seasons --duration-proxy
python3 scripts/history.py --out runs/catchment --refit --annual --replicate --seasons
python3 scripts/history.py --out runs/transfer-only --refit --annual --replicate --seasons --fixed-calendar
python3 scripts/season_report.py runs
```

The original demand multiplier of 6,250 basis points and fitted SEA and MSP destination weights of 12,464 and 8,578 are unchanged. After the market transfer, search ordinary intensity from 90% to 110% and peak intensity from 115% to 135%, each in five-point increments. Minimize the summed absolute occupancy error across the four directed training routes and three training population seeds (11, 23, 37), preferring the lower level on ties. The January 2023 reference uses a simulated October after a September burn-in. The July 2023 comparison uses July after a June burn-in. Both grids selected the upper endpoints. These are bounded sensitivity trials, with no evidence of an interior optimum.

To reproduce the catchment profile directly, add `--seasons-v3 110,135` to the V2 annual command. The duration control takes the same flags plus `--duration-proxy`. The fixed-calendar control takes `--seasons-v3 100,135`. Each trial warmed for 365 days, simulated 366 days and reproduced February from its opening checkpoint. The new build reproduced the original seed 42 V1 and V2 canonical event digests and quality reports.

### What changed

Mean absolute errors below are in basis points. Counts after the slash show critical misses among 72 cells under the same 1,000 basis point tolerance. The constant reference scored 700 basis points.

| Population seed | V2 | Duration and seasons | Catchment only | Catchment and seasons |
|---|---:|---:|---:|---:|
| 42 | 582 / 14 | 828 / 26 | 409 / 2 | 418 / 2 |
| 811 | 648 / 15 | 850 / 27 | 486 / 8 | 426 / 3 |
| 923 | 676 / 17 | 950 / 31 | 414 / 3 | 432 / 2 |

Reject duration as a transfer rule on this fixture. Catchment size improved all three paired runs. The extra seasonal fit reduced the total number of misses but gave slightly higher average errors than catchment transfer alone for seeds 42 and 923. Keep both results visible.

For seed 42 the full catchment model improved JFK from 852 to 348 basis points with zero misses across 24 cells. MSP improved from 401 to 328. SEA worsened from 492 to 579, although its miss count fell from five to two. Both remaining misses were SEA–DTW, in June and September. Keep the profile opt-in. The largest improvement comes from a proxy choice made after inspecting failures in the same synthetic series. New markets and independent observations are needed before any claim of real-world accuracy or annual policy effect.
