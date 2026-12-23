# P8.3 · Losing a search region during a Detroit sale

This experiment asks whether an available route can stay usable while the popular route goes stale. The harness never sends traffic outside loopback. The [evidence](evidence/regional.json) contains aggregate measurements only.

## Repeat on Linux or macOS

Use Python 3.11 or newer with aiohttp 3.14.5. Run the release binary without concurrent benchmarks. Capture stdout to a fresh file to compare against the recorded run.

```sh
cargo build --release --locked -p meridian-runtime --bin meridian-runtime
python3 scripts/regional.py --smoke
taskset -c 0-5 python3 scripts/regional.py > target/regional.json
```

Without `taskset`, as on macOS, run the script directly. There the host details come from `sysctl`, and the runtime's peak memory is read after it exits. The six-second smoke test shortens fault windows and skips the long expiration check. The full trial uses one machine, one Rust authority with a local journal and fake provider, and one Python process for three independent read-only HTTP listeners and the load generator. Each listener owns its own in-memory projections. These are test caches of P7 seat availability. They share the generator's event loop. The test excludes timetable search, itinerary ranking, TLS, actual WAN paths and replicated commits.

**Budget.** Spend $0 externally. Limit the client pool to 64 connections and the writer queue to 64 entries. Stop at 23,000 total HTTP attempts or 75 seconds including warm-up and drain. Reject a run with more than 16 MiB of authority files. A temporary directory removes the journal and fake receipts on exit. The evidence lists the observed memory high-water marks, CPU affinity, visible memory, quota availability and toolchain. The recorded run shares a development machine with possible calibration work. The driver and runtime were pinned to CPUs 0 through 5. Adapt that set to the available host. The release binary predates the P8 module visibility refactor and retains the P7 HTTP paths. Its digest is in the results. The reduced-scale test cannot establish a production capacity or availability claim.

## Workload and failure injection

* Warm four holds on seats 12B and 12C across DTW–SEA and DTW–MSP. Prime each search cache, verify all six snapshots and refresh London's Detroit–Seattle view immediately before starting the clock.
* Drive independent arrival schedules for 60 seconds at one thousandth of the [§18](../ARCHITECTURE.md#18-capacity-and-reliability-budgets) burst mix. Offer 250 searches, 10 holds and two checkout commands per second. Split each endpoint evenly among DTW, SEA and LHR. Ninety percent of searches and holds target DTW–SEA. Every accepted 12A hold schedules a separate release after 600 ms so both routes see repeated turnover.
* The first four checkout commands purchase the four warm holds. The remaining 116 commands use new IDs on the same four bookings to test the one-order constraint. This yields limited capture samples. An independent observer polls for confirmation locally. Elapsed confirmation time starts at scheduled submission and includes the modeled outbound trip and polling delay. The script requires four confirmations and four durable capture receipts.
* Inject fixed writer RTTs of 4, 70 and 95 ms respectively using sleeps split across request and reply. Local search uses 4 ms, with 70 ms for SEA fallback to DTW. Each cache refreshes its keys independently via actual HTTP reads from the authority with the corresponding region RTT and 200 ms between polls.
* At 15 seconds close Seattle's listener and discard its cache. Immediately redirect new searches to Detroit. At 35 seconds start an empty Seattle replica and require both snapshots before resuming local traffic. In-flight connections can fail. Detection delay, DNS and real infrastructure recovery are excluded.
* Separately freeze London's DTW–SEA feed from the initial snapshot until second 34. Its other key keeps refreshing. The listener suppresses data older than 30 seconds with 503 and no seats. The simulated client also discards snapshots aging out in transit. Both guards use the refresh start timestamp. A request without a current offer can still deliberately race the writer for 12A. The harness counts those blind attempts separately.

## How to read the numbers

Latency starts at scheduled arrival, including generator backlog and all responses, including errors. The driver does not wait for completion before issuing the next operation. Tail values use nearest ranks. With only 40 checkout commands per origin, even p99 is the maximum. The trip metric covers the observed local HTTP interval, including client queue and processing but excluding injected sleeps. Launch lag measures host interference. Queue depth is sampled from the authority gauge about every 250 ms and can miss brief peaks.

Admitted work counts visible decisions and requests processed by a replica's freshness guard. Completed work counts successful responses and durable business rejections (422). A rejected sale is distinct from an infrastructure error. Status 0 means no HTTP result reached the driver. Rates use the scheduled interval as denominator. The SEA window report also counts successful deliveries by actual response time within each window. Warm-up, projection refreshes, monitoring, releases and confirmation polls appear in HTTP totals only.

Availability lag is the age of the oldest missed route revision at delivery, using local observation of acknowledged hold and release responses as the comparison clock. Fresh results contribute zero. Suppressed and failed requests have no observed view and count against the endpoint error budget. Repeated changes can restore the same seat map. The report distinguishes a behind revision from a visibly wrong offer or sellout. For a hold, a stale-offer conflict requires both an older projection advertising 12A at dispatch and an actual SeatTaken response. Other shoppers may also act in transit.

## Measured results

This one 60-second run offered 15,720 operations. All reached a service, 15,398 completed and 322 were suppressed. The counts include 455 SeatTaken rejections and 116 InvalidState rejections. The 145 successful holds all released, and the four purchases each captured exactly once. Median time to observe confirmation was 12.39 ms, maximum 76.36 ms. With monitoring and background traffic included, the run made 17,250 HTTP attempts. Warm-up took 219 ms. The drain added 599 ms.

| Origin | Search p99 | Hold p99 | Checkout p99 | Hold loopback p99 | Search error | View lag p99 |
|---|---:|---:|---:|---:|---:|---:|
| DTW | 145.19 ms | 115.40 ms | 311.28 ms | 29.51 ms | 0% | 183 ms |
| SEA | 166.25 ms | 203.21 ms | 112.02 ms | 35.99 ms | 0% | 275 ms |
| LHR | 142.18 ms | 194.94 ms | 219.42 ms | 21.81 ms | 6.44% | 29,261 ms |

**Missed** the 120 ms scheduled search target at every origin. The driver started requests 104.49 ms late at p99, and reached 41 requests in flight. Local search HTTP p99 stayed below 27 ms at each origin. Queue sampling observed no waiting work, though short queues can escape sampling. Isolate the generator and repeat before attributing a latency miss to the authority. **Met** the 500 ms write response target and 0.1% write error budget at each origin in this reduced trial. Few successful purchases mean the result describes rejection-heavy traffic. **Untested** at full §18 scale.

### Regional loss and recovery

Seattle stopped at 15.006 s. All 1,667 searches scheduled from Seattle in the outage window used Detroit. Seattle started recovery at 35.002 s and was ready at 35.084 s. Seven additional searches in the recovery window used Detroit. The first successful local delivery came at 35.102 s, about 101 ms after starting recovery. Successful deliveries per second were 83.33 before failure, 83.00 during fallback and 83.56 during recovery, with zero search errors from Seattle.

### Customer impact and route isolation

**Missed** the two-second freshness target for DTW–SEA. Across all origins that route's p99 lag was 28.13 s. The projection wrongly showed an open seat 3,429 times and wrongly showed a sellout 1,134 times. Of 136 hold attempts based on stale positive offers, 124 lost the seat. London's 322 suppressed results exceeded its error budget. The maximum lag of a delivered hot-route view was 29.89 s. **Met** the 30-second suppression check.

**Met** the freshness target on DTW–MSP with 293 ms p99 lag and zero suppressions. All 60 hold attempts succeeded. Rapid turnover still produced 249 false offers and 236 false sellouts. The fault stayed isolated for freshness, though this route also missed the search latency target.

On a similarly stale feed, stop routing that key to the affected cache. Refresh from the authority, inspect the key and watermark, and restore local traffic only after convergence. Use a fresh offer before retrying a rejected seat request. Preserve existing checkout IDs during uncertainty. Test earlier rerouting against the same schedule in shadow mode before considering any change to live behavior.

## Repeat after background work finished

We repeated the same 60-second trial on CPUs 0–5 after calibration and the storage benchmark ended. The [second capture](evidence/regional-repeat.json) uses the rebuilt P8 release binary. The feed and storage modules moved into the runtime library. There was no change to request semantics. Because host load and the build changed together, the repeat cannot attribute the improvement to a single cause.

| Origin | Search p99 | Hold p99 | Checkout p99 | Search errors |
|---|---:|---:|---:|---:|
| DTW | 36.26 ms | 24.14 ms | 18.67 ms | 0% |
| SEA | 79.31 ms | 91.94 ms | 101.35 ms | 0% |
| LHR | 34.84 ms | 133.90 ms | 154.62 ms | 6.60% |

All 15,720 scheduled requests were admitted. Of these, 15,390 completed, including 455 hold rejections and 116 checkout rejections. Driver launch lag fell from 104.49 to 16.77 ms p99. The second run met the scaled search latency threshold. London's hot route still suppressed 330 searches. DTW–SEA p99 lag reached 28.14 seconds and 122 of 135 hold attempts based on stale offers failed. DTW–MSP had zero suppressions, 291 ms p99 lag and 60 successful holds. Seattle delivered 83.05 searches/s through Detroit during the outage and 83.56/s during recovery. The first restored delivery came 87 ms after restart began.

The consistent problem is old inventory. Before the next load trial, compare early per-route rerouting with the existing suppression rule in shadow mode. Keep collecting generator delay and separate the generator from the serving host.

## Divert stale routes before suppressing

**In shadow, diverting a stale key to a current replica kept London's hot-route lag under 330 ms at p99 and removed every suppressed search. It cost London about 90 ms of extra search latency while the feed was frozen.** This answers the fourth item in [decision 0008](decisions/0008-capacity.md). [Decision 0012](decisions/0012-regional-diversion.md) records the result, and the [comparison](evidence/regional-divert.json) has every trial.

`--policy divert` changes one rule. When a shopper's local snapshot of a key is more than one second old, the search goes to Detroit's replica if that replica's snapshot is current. It pays the origin's injected trip, as Seattle's outage fallback does. The local view returns once it refreshes. A hold always goes to the writer, so a fresh hold decision stays authoritative. The 30-second suppression remains the last guard if no replica is current. `--compare 3` alternates the existing suppression policy and diversion for three rounds on the same schedule and faults, each against a fresh runtime.

| DTW–SEA, three rounds each | Suppress after 30 s | Divert after 1 s |
|---|---:|---:|
| Lag p99, all origins | 28,130–28,131 ms | 262–265 ms |
| Lag p99 and max, London | 29,331 · 29,882–29,883 ms | 325–326 · 889–890 ms |
| London searches suppressed (error rate) | 317–319 (6.34–6.38%) | 0 (0%) |
| London searches diverted | 0 | 2,492–2,493 of 4,500 |
| London hot-route search p99 | 8.8–9.2 ms | 98.3–99.1 ms |
| False offers, London · all | 2,161–2,197 · 3,126–3,224 | 608–666 · 1,594–1,842 |
| False sellouts, London · all | 271–279 · 1,293–1,305 | 585–603 · 1,585–1,660 |
| Holds on a stale offer that lost the seat | 125–131 of 139–145 | All 61–69 |
| Holds granted | 84 | 84 |

- **Diversion met the two-second freshness target for the hot route.** The lag that remained came from ordinary 200 ms refreshes at every origin, plus up to one second at London before diversion began. London's hot-route lag p99 fell from 29.3 s to 0.33 s. Surprise sellouts, holds placed on a stale offer that lost the seat, fell by about half. London's share fell from 87–88 to 21–23.
- **False sellouts at London doubled.** The frozen view always showed 12A open. It produced false offers, but it hid turnover that would have shown the seat sold. With a current view, London's 585–603 were close to Seattle's 553–590 and Detroit's 447–469 under the same policy. Both kinds of error come from the 200 ms refresh, not from the fault.
- **The cost was latency.** London search p50 rose from 5.1–5.2 ms to 10.3–10.6 ms and p99 from 8.6–9.2 ms to 98.1–98.5 ms. It stayed under the scaled 120 ms target. Peak requests in flight rose from 11 to 18.
- **Nothing else moved.** DTW–MSP was never diverted. It kept 275–276 ms lag p99, no suppression and 60 of 60 holds granted. Seattle's outage used Detroit for all 1,667 searches in both policies. Each trial captured all four purchases exactly once, with confirmation observed in 59.0–61.2 ms at p50 and 96.6–98.1 ms at most. Every trial admitted all 15,720 scheduled operations. Diversion completed all of them, and suppression completed 15,401–15,403.
- **Sales are not a measure here.** Simulated shoppers attempt holds on a fixed schedule whatever they see, so 84 holds were granted under both policies. The trial measures misleading displays and conflicts, not conversion or lost sales.

This was the first run of the harness on macOS: an Apple M5 Max with 18 logical CPUs and 64 GiB, macOS 27.3, Python 3.15.3, aiohttp 3.14.5 and Rust 1.90.0. The release runtime was built from main `e43fcc9` and has the digest in the evidence. There was no CPU pinning. The load average was 4.2–5.6, and driver launch lag stayed at 1.6–1.8 ms p99. The six trials took 366 seconds. The runtime's peak RSS was 7.5 MiB, and the driver's was 55 MiB. The suppression rounds closely reproduced the Linux results above: 28.13 s lag p99, 6.34–6.38% London search errors and 125–131 conflicts on stale offers.

```sh
cargo build --release --locked -p meridian-runtime --bin meridian-runtime
python3 scripts/regional.py --smoke --policy divert
python3 scripts/regional.py --compare 3 > target/regional-divert.json
```

The threshold is untuned. Diverting a key moves its whole search load to the writer region, which this reduced-rate trial cannot stress. Snapshot age catches a stalled feed but not a feed that refreshes promptly from a lagging source.
