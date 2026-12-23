# Meridian progress · 2026-12-23

## P8 · Reserved admission in shadow

Stacked on the group-commit trial below, the `quorum` test binary has an admission trial for the third item in [decision 0008](decisions/0008-capacity.md). [Decision 0011](decisions/0011-admission.md) records the result. The P7 owner, its channel, its journal and every record format are unchanged.

**Demonstration** — `target/release/quorum admission runs/admission-02` timed single-command records at 7.99 ms p50, about 125/s. It then offered the same Poisson arrivals at 2, 4 and 8 times that rate to a shared 64-command queue and to one that keeps 16 slots for releases and caps queued holds on the hot departure at 16. The market had a two-seat hot departure and a one-seat unrelated leg. Each hold was later released.

- **With single-record commits** the shared queue shed 26.4–81.4% of releases and stranded all three seats in all nine trials. Only 16–32 hot and 8–22 other holds then won seats. The reserved queue shed no releases, stranded nothing and accepted 162–216 hot and 106–125 other holds. The cap moved shedding onto the hot departure: 50.9–88.9% of its holds, against 31.3–75.3% shared.
- **With groups of up to eight** neither queue shed anything at 2× and 4×. At 8× one shared round shed 29 releases (1.17%) and stranded all three seats. It accepted 336 hot and 143 other holds, against at least 985 and 497 in every other 8× group trial. The reserved queue shed no releases, but its cap shed 3–88 hot holds per round.

All 36 journals read back from disk matched the acknowledged logs, and every online decision matched a scanning replay. Six pairings where both queues admitted every arrival were identical: 12 runs and 11,343 scheduled commands. See [the table and conditions](performance.md#does-reserved-admission-protect-cleanup).

**Checks** — On macOS 27.3 with Rust 1.90.0, `sh scripts/check.sh` exited 0, covering 73 Rust tests, WASM, the CLI build and 54 restores. A simulated-clock burst matches an independent Python model of both queues exactly. Further tests cover sustained overload, agreement when nothing is shed and a real-disk smoke trial. Each of three deliberate admission defects failed at least one test: confining releases to the shopping slots, ignoring the hot cap and never releasing the hot count. The group-commit tests still pass after the trial was generalized over workloads.

**Limits** — The market has three seats, so accepted-hold counts overstate the effect of one stranded seat. Holds outlast each trial. The workload has no expiry, provider callbacks, capture reconciliation or client retries. It ran on one shared Mac and its internal SSD, without Linux, quorum or HTTP. The reserve and cap of 16 are untuned.

Next, merge group commit ([#20](https://github.com/ajevans99/meridian/pull/20)) and retarget this trial to main. Then version a batch journal entry in the host, with the reader shipped before the writer and kill tests around the rename. Class-aware admission in the host follows from the checklist in decision 0011. A connected replay of P7 journals through indexed owner views and regional stale-resource diversion (decision 0008 item 4) remain unblocked.

## P8 · Group commit in shadow

Starting at main `e43fcc9`, the `quorum` test binary has a continuous-demand group-commit trial for the second item in [decision 0008](decisions/0008-capacity.md). [Decision 0010](decisions/0010-group-commit.md) records the result. The P7 owner, its journal and every record format are unchanged.

**Demonstration** — `target/release/quorum group runs/group-01` timed single-command records on this Mac at 8.01 ms p50, about 125/s. It then offered Poisson arrivals at 0.5, 2, 4 and 8 times that rate to three policies over three rounds:

- **Single-record commits** shed 35–40% of offered commands at 2×, 65–69% at 4× and 80–82% at 8×. Admitted commands waited about half a second.
- **Groups of up to eight** shed nothing at 2× and 4× and completed 242–510 commands/s with p99 at 15.8–24.2 ms. One 4× trial reached 77 ms during host contention. At 8× the limit became the ceiling: about 1,000/s, 0–2.5% shed and p99 47–101 ms.
- **A 1 ms maximum wait** did not form larger batches. At low load it raised median latency by 0.7–1.3 ms in two of three rounds.

All 36 journals read back from disk matched the acknowledged logs, and every online decision matched a scanning replay. Policies that admitted every arrival produced identical journals and decisions in 10 pairings: 23 runs and 17,262 scheduled commands. See [the table and conditions](performance.md#does-group-commit-hold-under-continuous-demand).

**Checks** — On macOS 27.3 with Rust 1.90.0, `sh scripts/check.sh` exited 0, covering 69 Rust tests, WASM, the CLI build and 54 restores. Simulated-clock tests fix batch sizes, deadline and backlog closes, shedding, dependent-release withdrawal and paired decisions. A real-disk smoke trial is part of `cargo test`. Each of five deliberate scheduler defects failed at least one test: ignoring the wait, ignoring the limit, never shedding, never withdrawing releases and filling one arrival late.

**Limits** — One shared Mac and its internal SSD. There is no Linux or intended-host run. Quorum is untested under continuous demand, because the voters install a full prefix on every commit. The workload omits HTTP, feed publication, provider effects and the owner's idempotency history.

Next, add a batch journal entry to the host that still reads existing single-entry records, with kill tests before and after the rename. Keep it in shadow until review. Admission reservation for release, expiry and reconciliation (decision 0008 item 3) and indexed owner views remain unblocked.

## P8 · Indexed writer in shadow

Starting at main `165c2f4`, the airline Writer has an opt-in index from [decision 0009](decisions/0009-writer-index.md). `Writer::with_index` keeps an expiry queue and live claims by leg instead of visiting every retained booking on each event. `Writer::new`, the P7 owner, the journal and every record format are unchanged.

**Demonstration** — `target/release/profile shadow` fed the following workloads to both writers with identical decisions and final state:

| Workload | Decisions |
|---|---:|
| Burst | 1,050 |
| Sale | 2,250 |
| Storm | 1,201 |
| Lapse (19,925 lapsed holds) | 26,666 |
| 60,000-command growth sequence | 60,000 |

`python3 scripts/writer_index.py --out runs/writer-index.json` then alternated the [growth comparison](profiles.md#indexed-writer-comparison) for three rounds. The scanning writer fell from 91,716–102,556 commands/s in the first window to 4,306–7,159 in the last. The indexed writer stayed between 2.6 and 3.0 million in every window, with p99 at 1.29–1.38 µs. Peak RSS was 42.7–42.9 MiB for both. This was a shared M5 Max with two simulators booted and swap nearly full, so treat the rates as a paired comparison only.

**Checks** — On macOS 27.3 with Rust 1.90.0, `sh scripts/check.sh` exited 0:

- Fixtures, boundaries, formatting and Clippy.
- 64 Rust tests, WASM and the CLI build.
- 54 restores with fork, tamper, immutability and timing checks.

The new paired property test enables the index at a random step and checks decisions, state, `used`, `deficit`, `displaced` and an index rebuild after every event. It passed with 1,024 cases. Each of four deliberate index defects failed it: skipped expiry, no reindex after rebooking, uncleared stopped-leg claims and unindexed holds.

**Limits** — The timed workload has one leg and one live hold. Wide inventories are covered only by the shadow and property tests, without timing. Retained bookings and receipts still grow memory. The P7 owner still scans every booking to project availability, find due holds and dispatch effects, so switching it is not yet useful or approved.

Bounded group commit is now measured (above). Separately, give the owner indexed projection, next-expiry and pending-effect views before any connected comparison.

## Planned after P8 · Meridian Studio

The [P9 plan](../IMPLEMENTATION_PLAN.md#11-p9--meridian-studio) starts with a disposable simulator on Ithaca. Compare stock and slim profiles with and without streaming before choosing a pool size. The intended demo rewinds a lost checkout across native iOS and web. The first Mac acceptance evidence is below. Capacity measurements still need Ithaca.

## P9 · First Mac evidence

Starting at main `0af925c`, a shared developer Mac ran the P9.1, P9.2 and P9.3 acceptance paths against real iOS simulators. It was an M5 Max with 64 GB, macOS 27.3 and Xcode 27.1 RC (27A9275). Up to five unrelated simulators were booted and swap was nearly full, so these timings are not capacity evidence. Xcode 27 needed two fixes:

- [#15](https://github.com/ajevans99/meridian/pull/15) bumps TCA to 1.27.1, because 1.22.3 fails with `cannot form key path to main actor-isolated subscript`.
- [#16](https://github.com/ajevans99/meridian/pull/16) captures screenshots to a temporary file, because `simctl io … screenshot --type=png -` now writes a file named `-` instead of stdout. Before #16, Focus deleted the device and stayed in Screenshot mode with no frame and no error.

**Demonstration** — With #15, `bash clients/apple/simulator.sh` exited 0 on iOS 27.3. Swift and Rust traces agreed, the build succeeded, and the lost reply reached `unknown`. Termination and relaunch reached `confirmed`, the recovery video was written and MeridianCI was deleted. `STUDIO_LINK=1` printed eight matching semantic frames between SwiftUI and the web Lab. The clients use different copy (“Check order” and “Check purchase”), but semantic parity holds.

**P9.1** — `studio-host measure` on iOS 27.0 finished in 44 s. Boot took 20.7 s, the lost reply 4.46 s and confirmation 2.09 s, then the device was deleted. `recover` refused a live run with `studio-host: Benchmark still running`. After SIGKILL, it deleted the orphaned device. The matrix did not run because no qualified slim runtime, SimSlim or Appium was available.

**P9.2** — With #15 and #16 in Screenshot mode on iOS 27.0, the helper digest was deliberately unapproved. A headless driver paired a controller. A reused pairing link showed Disconnected, and a second tab became a read-only observer.

- Lost and recover each started on a fresh device and deleted the previous one.
- Idle release came after 121 s. The checkpoint held session `confirmed` with draft 12A and world `{"remote": false, "decision": "confirmed"}`. Focus restored it on a new device at `confirmed`.
- Stop exited 0 with no `MeridianStudio-*` devices left, and pre-existing devices were untouched.
- After SIGKILL, the booted device and `owned.json` survived, and the next start deleted both.
- `swift test` passed, as did eight host tests.

`probe_browser.py` reached Live over loopback, delivered a key and recovered from a killed helper, then failed after reload in all six runs. The new socket paired before the old one closed, `pair` refused the grant still held by the old viewer, and the page showed “Pair again from the Mac menu”. A reconnect now waits up to three seconds for the previous holder to leave. With that change the probe passed six of six runs, and nine host tests passed, including a duplicated grant that is still refused while the original stays open. The Screenshot-mode reload test also passes.

**Missing evidence** — These runs did not cover:

- Simulator video, HID input and rotation through the reviewed helper.
- StudioMenu startup.
- The SimSlim and Appium matrix.
- Dedicated-host timings.

The hosted `simulator` job for #15 built TCA 1.27.1 with Xcode 16.4.

Next, on Ithaca, run the stock and slim matrix before choosing a profile or pool size. The P8 [expiry and claim indexes](decisions/0009-writer-index.md) are now a shadow candidate (above).

## P8 · Resilience and performance

Starting from merged main 9550064, the [capacity review](performance.md) measures the writer, search and World separately, contrasts durable batches and admission limits, and repeats a scaled regional outage. The [restoration exercise](recovery.md) preserved nine acknowledged decisions through process loss, old-leader fencing, a torn transfer and injected storage failure. The runtime library exposes the same feed and store to the test binaries. The connected contract and P7 storage format are unchanged. No real traffic or provider dispatch was enabled.

Local Linux verification passed 61 Rust tests, formatting, Clippy, workspace edges, WASM check, 54 restores and the connected process suite including live metric validation. The release profile, regional, drill and load commands in the linked reports all exited successfully. These experiments record aggregate distributions and event counts without passenger data. External regions, production-scale hardware and registered Meridian runners were unavailable. [Runner setup](runners.md) covers the two dedicated destinations.

Next, [index expiry and active seat claims](decisions/0008-capacity.md), then repeat the growing workload and measure bounded group commit in shadow mode. Require fresh replicas and independent-host recovery before raising the traffic budget.

## P9.3 · Linked Booking Lab inspectors

Starting at `d46e155`, added [Studio v1 and the linked demonstration](studio-inspector.md) in the Lab, Swift and web clients. Run `python3 scripts/studio_link.py` after both Lab builds. The [Linux results](evidence/studio.json) show the same eight frames in Swift/SQLite and Chromium/WASM. After reply loss the original purchase was queried once. Rewind restored the selected seat and empty authority, then a new branch confirmed on direct delivery.

Linux passed `bash scripts/check.sh` (56 Rust tests, one ignored standalone memory measurement, 54 restores), the Lab builds, `scripts/check-lab.py`, contract mutations, the original five-frame comparison, five existing inspector tests and five linked tests. An old response with the right purchase key failed after both restore and rewind. The first divergent snapshot stopped the run before purchase. Performance remains unmeasured.

Next, run `STUDIO_LINK=1 bash clients/apple/simulator.sh` on a self-hosted Mac for P9.3. The debug simulator source passed syntax parsing only. TCA build, paired SwiftUI captures, iOS termination, stock comparison and simulator cleanup after expiry remain unverified. P9.1 and P9.2 still own host measurement and lease expiry.

## P7 · Connected checkout

[Reproduce a lost checkout](connected.md) using the [single writer](decisions/0007-connected.md) and a fresh Swift session. The Linux run passed 54 Rust tests, 54 restores, four Swift tests and the connected fault suite. The separate [index swap measurement](search-index.md) peaked at 2,916 KiB. We checked dashboard queries against a live scrape without launching Grafana. The connected Swift package ran on Linux. The iOS simulator workflow covers the separate Booking Lab app.

Next, measure P8 writer, search and simulation workloads independently. Include queue pressure, journal growth and cold replay before distributing writes.

## P6 · Policy Lab

[Follow the displaced party](experiments.md) and compare three synthetic policy pairs. Workspace checks passed with 39 Rust tests. Chromium matched native reports, imported 64 pricing seeds and passed the existing gallery checks. The upgrade and pricing candidates missed guardrails. [Decision](decisions/0006-paired-experiments.md).

Next, exercise the P7 connected host separately. Keep annual comparisons gated on history quality.

## P3 · Shared clients and Booking Lab

[Run the demos](booking-lab.md) and [review the decision](decisions/0003-client-lab.md). The same lost-response trace reached selected → pending → unknown → pending → confirmed with identical state and effect payloads across native Rust, Swift 6 with SQLite and UniFFI on Linux, and Chromium with IndexedDB and WASM. Each client exercised ten interruption points, a competing purchase and session loss. A temporary verification-required stage failed Swift and TypeScript exhaustiveness and both coverage checks. The browser matched all 45 P1 frames and loaded 15 events from P4’s traveler 1 on day index 3.

A local headless Chromium 141 run on a shared Linux host measured first contentful paint at 428 ms and Lab readiness at 604 ms. Release WASM was 177,662 bytes for the passenger core and 478,409 bytes for the simulator. Across 10,000 calls a 222-byte combined request and response averaged 34.81 µs per round trip including copying, serialization and transition work. These are local observations. The [browser recording](evidence/checkout.mp4) covers the lost reply, relaunch and account recovery. SwiftUI simulator verification needs macOS. P4 can feed the local Explorer and P7 can replace the isolated transport after integration.

## P0 and P1

P0 workspace and P1 Seat 12A are implemented locally. Run `sh scripts/check.sh` with Python 3 and rustup. Linux x86_64, Rust 1.90.0. Cargo formatting, Clippy with warnings denied, workspace checks and tests, direct dependency checks and the portable core WASM check passed. No iOS build or browser integration attempted.

The independent Python checker matched nine cases and 45 frames. Four wins for Maya and five for Leo. Nine captures and five voids. Changing the deadline comparison to allow equality caused the strict-expiry test to fail. The mutation was reversed. All 54 checkpoint continuations reproduced the same artifacts excluding manifest metadata. Edited checkpoint, schema and missing journal row tests all rejected invalid input.

## Example

- Five minutes, reply at 330s. At 300s Maya expires. At 310s Leo captures. At 330s Maya voids.
- Seven minutes, same reply. Leo is blocked at 310s. Maya captures at 330s.
- A local debug run took about 1.3 ms of compute and 6,836 bytes of checkpoints for five frames. This is a single illustrative measurement with no production significance.

## P1 limits

The deterministic bank is part of the in-process model. Replay recomputes these fixed simulated inputs and checks the saved journal, without external dispatch. Resume verifies the entire short run before loading a checkpoint. The schema supports one seat, two roles and an immediate successful capture. There is no crash-safe storage, live payment integration or server.

## P2 · Booking integrity

Run `PROPTEST_CASES=1024 sh scripts/check.sh` then `target/debug/meridian recovery --dir runs/connecting`. Two travelers hold 12A and 12B on DTW–SEA and unassigned capacity on SEA–HND. The seven and two free units drop to five and zero. Capture succeeds but its reply is lost. At expiry both units on the second leg remain committed in PAYMENT_REVIEW. Restart recovers CONFIRMED with reference 41. A second invocation leaves the eight-record journal unchanged.

Linux x86_64 with Rust 1.90.0 passed the complete check script including 14 Rust tests, Clippy, formatting, WASM compilation, the P1 oracle and 54 restores. The property test ran 1,024 traces of up to 119 operations with retry and invariant checks after each step. No failing seeds. All nine prefixes of the recovery trace converge. A subprocess exited after sync and before application at each of eight writes. Each restart produced one confirmation. The suite also covers an unfinished tail, metadata corruption, version rejection, exclusive locking, provider conflicts, repricing, three legs, a downgrade, cancellation and an atomic replacement.

### Local Criterion baseline

Run `cargo bench --locked -p meridian-world --bench booking`. Ten samples per workload, 500 ms warmup and two-second target. These measurements include fixture construction in memory and exclude journal I/O, networks and service concurrency.

| Workload | Events and queue | Estimate and interval |
|---|---|---|
| World Seat 12A, first case | Five scheduled frames, queue drains from five to zero | 60.53 µs per run (58.28–65.24), 82.6k frames/s |
| Isolated two-leg writer | 10,000 distinct requests then 20 winning retries, delivered one at a time with no backlog or expiry | 12.65 ms per batch (10.90–14.64), 790k initial attempts/s including retry cost |
| Lost reply | Six airline commands and two bank records, peak one pending effect | Recovery tested separately |

`target/debug/meridian contention` returned 20 distinct wins, 20 replayed receipts and 20 allocations on each leg. The first exploratory batch measured 9.54 ms. Host variability and the small active set preclude a capacity prediction. The writer scans bookings and retains receipts without compaction.

Untested failure modes include host power loss, filesystem or controller failure, missing complete suffixes, independent bank outages, split brain and distributed failover. No live payments, mobile builds or browser runtime tests. See [decision 0002](decisions/0002-itinerary-journal.md).

Next, P3 can bind the shared reducer to native and browser clients. P4 can independently build the synthetic network week and disruption policy.

## P4 · A synthetic operating week

[Follow a connection](week.md) and inspect [the measurement](evidence/week.json). Seed 42 produced 10,000 persistent travelers across 8,021 household opportunities. They made 10,624 searches, 4,011 purchases and 4,010 missed opportunities. The 60-departure schedule includes a date-line crossing, an overnight flight and the November clock change. Search matched exhaustive enumeration across 420 queries.

| Metric | No storm | DTW closure |
|---|---:|---:|
| Managed seat supply | 9,226 | 9,074 |
| Boardings | 6,906 | 6,876 |
| Fare receipts | $1,069,080 | $1,069,080 |
| Refunds | $0 | $0 |
| Loyalty points | 690,600 | 687,600 |
| Rebooked travelers | 0 | 140 |
| Unresolved travelers | 0 | 30 |
| Hotels and service | $0 | $16,490 |
| Fact rows | 71,436 | 72,016 |

The storm follows advance sales. All 81 travelers in 64 parties on cancelled departures were rebooked. The 30 unresolved travelers had already started journeys and missed connections. Traveler 1’s party takes flight 3701. Traveler 3’s party stays overnight and takes 4302. Both parties stay together. These are synthetic model outcomes, with [assumptions documented here](decisions/0004-network-week.md).

The Linux release CLI took 0.732 s for the storm run including export. Peak resident memory was 42,180,608 bytes. The mid-storm checkpoint used 11,439,640 bytes. Thirty Parquet files comprised demand (1,568,111 bytes), operations (189,615), outcomes (242,344), recovery (14,424) and sales (288,642). This is one measurement on a shared host.

All 24 Rust tests passed, including price sensitivity, restart and compensation paths. The full check script also passed Clippy, WASM compilation and 54 P1 restores. The crash tests now exclude process creation while sibling tests reopen a journal. With DuckDB enabled, scripts/week.py reproduced the manifest, resumed from the checkpoint to identical partitions, checked hashes, compared the control and reconciled ledger totals using the exported files. P3 Explorer displayed the same 15 events for the lead and companion with their respective individual boarding records.

Next, P5 can begin source normalization and calibration. The small synthetic week alone cannot support annual forecasts.

## P5 · DTW history

Reproduce the [annual trial](data-calibration.md#annual-results) or [rebuild February](history-data.md). Workspace checks passed, including 39 Rust tests. Independent DuckDB audits checked capacity, rotations, 10,341 connections and ledger totals. The resource interruption tests resumed under larger limits. Serial and two-worker years matched. [Decision](decisions/0005-dtw-history.md).

The follow-up passed 41 Rust tests, the workspace checks and all 54 legacy restores. The [market refit](data-calibration.md#market-refit) improved overall occupancy MAE from 7.26 to 5.82 percentage points and reduced critical misses from 21 to 14. The unseen JFK market regressed. Independent market observations are still needed for validation. Controlled studies can proceed independently. Keep annual policy claims blocked.

The opt-in [seasonal transfer trial](data-calibration.md#seasonal-transfer) reduced seed 42 occupancy MAE from 5.82 to 4.18 percentage points and misses from 14 to two. Both additional seeds improved. Catchment transfer helped, while duration transfer worsened all three comparisons. The [decision](decisions/0005c-season-transfer.md) keeps both profiles exploratory. Workspace checks passed, including 42 Rust tests and 54 restores. The annual comparisons reproduced February exactly. Next, validate the proxy on additional markets and collect independent season-specific traffic.

## P9.1 · Studio Host matrix

Starting at 1a79c27, the single stock smoke run now also supports a [serial matrix](../tools/studio-host/README.md) via `studio-host matrix CONFIG NEW_DIRECTORY`. Version 1 requires an explicitly qualified runtime for slim. The original measure and lease recovery commands still work. No client protocol or database migration is involved. To roll back, recover any outstanding cell with its own lease and use the stock command.

For synthetic 12A, compare the lost reply, terminated app, restored confirmation and subsequent warm recovery across fresh devices. The harness retains stock references, timestamps and sample counts, and halts on missing evidence or parity drift. Live PNG overhead includes local browser automation. The experiment excludes WebRTC and hosted runners.

Linux x86_64, Swift 6.0.3 and Rust 1.90.0, all exit 0:

- In tools/studio-host, `swift build -c release`, `swift test` (11 tests including profile order, incomplete browser evidence, probe failure, interrupted create and ownership), `STUDIO_CHROMIUM=/usr/bin/chromium python3 -m unittest -v` (6 tests including synthetic browser paint, SQLite observation and sample aggregation).
- At the root, `bash scripts/check.sh` (56 Rust tests passed, 1 ignored, 54 restores, fixture, boundaries, formatting, Clippy and WASM), `SQLITE_PREFIX=/workspace/sqlite/usr clients/apple/test-host.sh` (Swift/Rust trace agreement, SQLite restart and exhaustiveness mutation).

Next P9.1 evidence requires an isolated Mac. No Xcode, SimSlim, Appium simulator session, Mac timings, real parity comparison or post-crash device inventory was available here. Publish the redacted stock and slim results and remaining gaps before choosing a profile or capacity. P9.2 can separately probe live transport.

## P9.2 · One local Studio session

Starting at PR #12 head `21cde11`, [Studio Stream](studio-stream.md) now
connects the existing v3 Swift adapter to a SwiftUI menu, a local signaling
service and a browser. The debug simulator launch path acknowledges a story
revision. No Rust, connected host, workflow or public booking contract changed.
See [decision 0008](decisions/0008-studio-stream.md).

**Demo** — Pair locally and choose **Restore · recover**. The controller
starts a disposable stock simulator and the observer can watch. The script
buys 12A with a lost reply, terminates and resumes. A mismatched helper digest
keeps the scripted controls available in Screenshot mode. After idle release,
select a saved image and focus it to restore the checkpoint. This is the Mac
acceptance procedure. The Linux test pattern does not establish an iOS result.

**Recovery and limits** — A new display handshake invalidates the old peer.
The browser checks the launch revision and decoded size. A fresh attachment
rejects queued input. Client and world SQLite files stay outside Git under a
build/runtime/device/environment/story/revision key. Roll back by stopping
the service and using the adapter alone. No booking schema migration is
required. Observer labels, device, mode and per-process usage are local.
No credentials, SDP, raw input or images belong in logs. Performance and
stock/slim overhead are unmeasured.

**Linux checks** — From `tools/studio-stream`, `swift test` passed four
adapter tests and `swift build -c release` passed with Swift 6.1.2. Only
the non-macOS entry point and the real bridge compiled on Linux. Swift
frontend parsing of the macOS menu and debug simulator app passed. From
`host`, `node --check studio.js` passed.
`python -m unittest -v` passed seven synthetic tests on Python 3.12. The
aiortc receiver decoded 320×640 H.264 through the Swift bridge before and
after killing the child, hiding all viewers and reconnecting. Tests also
covered replay, stale input, key and gesture mapping, rotation, Stop during
boot, cache restoration and cleanup ownership. Chromium verified a second
read-only viewer, reload and [screenshot controls](studio-fallback.png)
using an FFmpeg pattern.

From the root, `bash scripts/check.sh` exited 0. Seat 12A fixtures,
package boundaries, formatting, Clippy, 56 Rust tests, WebAssembly and
54 restores plus fork, tamper, immutability and timing checks passed.
`SQLITE_PREFIX=/workspace/sqlite/usr bash clients/apple/test-host.sh`
exited 0 with matching Swift/Rust traces, SQLite interruption recovery
and expected rejection of a new unhandled stage. The prefix points to a
local extraction of Debian's SQLite development package.

**Missing evidence** — `python probe_browser.py` exited 1 waiting for Live
after 30 seconds. Managed Chromium disables non-proxied UDP and yielded
no ICE candidates. No protection was changed. Next for P9.2, run the
browser probe and [Mac matrix](studio-stream.md#required-mac-verification)
on a trusted host. Menu startup, Xcode capture and HID, actual frame timing,
checkpoint restore and simulator deletion still need Mac evidence. P9.1
measurements and P9.3 parity remain separate.
