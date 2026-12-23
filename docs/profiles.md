# Isolated component measurements

Reproduce [the recorded trials](evidence/profiles.json) from the repository root on Linux with Python 3.11+, a fresh output path and the pinned Rust toolchain. Run the profiles sequentially. Adjust the affinity list to match the intended host. The script writes one week at a time inside a temporary directory under target. The simulator stops at the supplied 256 MiB memory, 32 MiB storage or 15-second budget per run. Keep free space for builds separately.

```sh
cargo test --locked -p meridian-runtime --bin profile
cargo build --locked --release -p meridian-runtime --bin profile
cargo build --locked --release -p meridian-cli
taskset -c 2-5 python3 scripts/profile.py --out runs/profiles.json
```

## Results

**The small writer trials cleared the stretch thresholds. The growing writer missed both.** After 30 seconds, the same writer retained 27,936 released bookings and 55,872 receipts with zero live claims. The final five-second window completed just 798 commands per second, down 87% from 6,129 in the opening window. Treat the small-fixture result as a best case.

Linux x86-64, Intel Xeon Platinum 8573C, 9.73 GiB visible memory, Rust 1.90.0 release, Python 3.12.16. CPU affinity allowed logical CPUs 2–5. The process had an unlimited address-space setting. Cgroup quota files were unavailable. This was a shared development host with calibration work in parallel. CPU contention and scheduling noise can inflate tails. The three short trials ranged from 403k to 503k commands/s for burst, 301k to 414k for sale and 263k to 372k for storm. The writer process used 29.25 CPU seconds and peaked at 39,872 KiB. Search used 9.19 CPU seconds and peaked at 12,928 KiB.

### Timings in microseconds

For every row offered = admitted = completed, queue depth zero, with zero overloads and errors. Percent rejected is the share of business rejections. The first four rows measure commands. Lookup measures JSON availability responses.

| Workload | Completed | Seconds | Operations/s | Rejected | p50 | p95 | p99 | p99.9 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Burst | 33,600 | 0.074 | 453,699 | 14.3% | 1.12 | 4.29 | 5.79 | 128.72 |
| Sale | 72,000 | 0.217 | 332,247 | 60.0% | 1.60 | 5.38 | 9.87 | 156.51 |
| Storm | 38,432 | 0.116 | 330,727 | 12.5% | 1.34 | 6.12 | 10.63 | 154.56 |
| Soak | 55,872 | 30.020 | 1,861 | 0% | 296.12 | 1,425.00 | 3,679.90 | 16,899.01 |
| Lookup | 100,000 | 3.445 | 29,032 | 0% | 14.27 | 39.32 | 305.44 | 3,217.93 |

**Writer target.** Each short trial exceeded 100,000 commands/s and stayed under 100 μs p99 in memory. Every five-second soak window missed both thresholds. The [authority](../crates/airline/src/booking.rs) visits all retained bookings when advancing time and scans for live claims when checking availability. The [indexed shadow candidate](#indexed-writer-comparison) removes both scans and stayed flat over the same growing sequence on another host. The writer path excludes disk and replication, so faster consensus alone cannot eliminate this slowdown. The changing passenger mix between short and long trials prevents using the ratio between those trials as a causal estimate of one particular cost.

**Search target.** One reader achieved 24,339 to 43,364 lookups/s, below the 250,000/s stress input even on two keys. A 60-second test across 3.65 million timetable entries remains untested. No per-origin latency or regional capacity claim follows from a local lookup.

### World timings in milliseconds per simulated week

All 20 offered runs per condition finished without rejection. Peak Linux wait4 RSS was 12,956 KiB in each condition. The simulator itself reported a peak of 9,031,680 bytes in each. The weekly digest matched across every repetition of each condition.

| Week | Seconds total | Weeks/s | Events/week | Events/s | p50 | p95 | p99 | p99.9 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Normal | 4.770 | 4.19 | 1,926 | 8,075 | 207.50 | 340.23 | 678.53 | 678.53 |
| Storm | 3.936 | 5.08 | 1,928 | 9,796 | 183.97 | 266.25 | 279.92 | 279.92 |

The storm condition ran second. File caching and other host work vary across launches. The timing difference cannot establish that disruption improves speed. These measurements include persistence and fall below the 100,000 events/s sizing example. The 100-million-agent envelope remains untested.

## Interpretation

Each profile uses one thread offering a new operation only after the prior one finishes. Queue depth is zero. Offered, admitted and completed counts coincide by design. A business rejection consumes capacity and counts as a completed operation. Report this separately from admission rejection, timeout and error counts. A failed assertion or process abort fails the experiment. Closed-loop figures understate what customers could experience during an open-loop overload.

Percentiles use nearest rank over individually timed operations. All three short repetitions appear in the evidence. For each short profile, the summary uses the entire trial with median throughput, including that trial's latency percentiles. Timing uses a monotonic clock. Throughput includes loop and sampling overhead but excludes percentile sorting and reporting. Process CPU and high-water memory from Linux wait4 include startup, warm-up, fixture generation, sample storage and measurement overhead. Short runs can inherit the Python launcher's memory high-water mark. World publishes its own peak estimate separately.

## Workload contracts

**Writer.** The isolated workload calls the actual airline Writer::apply on synthetic events. It excludes network, JSON, admission, storage, quorum, provider latency, feed publication and trace export. No money moves. Command latency starts after constructing the input. Actor work includes authority-time expiry checks, validation, receipt and effect state transitions. Assertions check final seat counts on all legs, confirmation count, rejection count, conflicts and pending effects.

* Burst fills 150 of 175 seats on DTW–JFK. Half the travelers connect from SEA. Each traveler reserves a seat, competes with a second shopper for the occupied seat, releases it, buys it again and supplies both successful provider reports. Seven commands include one SeatTaken. Each of three trials measures 32 back-to-back, independently initialized departure groups after four discarded warm-ups. Resetting the fixture and cloning inputs are outside measured time.
* Skewed sale directs nine competitors to each held seat in place of one. All journeys touch the same outbound flight. The 60% business rejection rate reflects the deliberately concentrated demand.
* Storm extends burst by cancelling the outbound flight and rebooking all 150 confirmed customers onto a substitute. The 75 two-leg orders retain the incoming leg. The measured cost includes application of the chosen alternative. It excludes route optimization.
* Soak repeatedly reserves and releases one direct seat on the same writer for six consecutive windows of at least five seconds each. Sequence IDs advance. Released bookings and receipts accumulate without reset. The first window starts empty after the three short writer profiles warm the process. Service time includes only apply. Throughput also includes event creation. The experiment stops if the guard of one million operations trips. It measures growth for 30 seconds, without extrapolation to a service lifetime.

**Search.** Two prebuilt indicative availability snapshots each contain 175 synthetic seat labels. Nine of every ten requests target DTW–JFK, the remainder SEA–DTW. One thread reads the real projection and encodes a JSON snapshot 100,000 times per trial following 10,000 warm-up requests. Timings include locking, lookup, response materialization, JSON serialization and buffer release. They exclude HTTP, authentication, timetable construction, connection enumeration, dynamic pricing, concurrent index replacement and network delivery.

**World.** Each command runs the real history CLI from a cold January 8, 2024 start through January 14, with 10,000 synthetic people, seed 42, 6,250 demand basis points, V1 market mix and one worker. Two discarded process launches precede 20 measured weekly runs per condition. The storm cancels the second MSP rotation on the final day. The normal condition disables storms. Each condition must reproduce one canonical event digest, and the two digests must differ. Wall time includes process startup, simulation, Parquet output and checkpoint writes. It excludes cleanup, downstream SQL verification and a prior-year warm-up. A completed operation is one entire simulation. Passenger choices do not count as rejected simulations. With 20 samples, p95 is the second slowest result and both tail percentiles are the maximum. Treat them as samples only.

## Indexed writer comparison

[Decision 0009](decisions/0009-writer-index.md) adds an opt-in expiry queue and live claims by leg. To compare it with the scanning writer on identical work, the soak's reserve-and-release sequence runs as six fixed windows of 10,000 commands. That retains 30,000 released bookings and 60,000 receipts, slightly more than the 30-second soak above. The sequence never lets a hold lapse. A separate shadow run covers lapses.

```sh
cargo build --locked --release -p meridian-runtime --bin profile
python3 scripts/writer_index.py --out runs/writer-index.json --parts shadow growth
```

The script first runs `profile shadow`, which feeds each event to both writers and stops on the first differing decision or final state. Then it alternates `profile growth baseline` and `profile growth indexed` for three rounds. The [recorded run](evidence/writer-index.json) is from an Apple M5 Max with 18 logical CPUs and 64 GiB, running macOS 27.3, Rust 1.90.0 release and Python 3.15.3. It was a shared developer machine. Two unrelated iOS simulators were booted, the load average was about 8 and swap was nearly full. No CPU affinity was available. The rates are only a paired comparison on that host, not capacity.

**Shadow.** Every decision and final state matched:

| Workload | Decisions |
|---|---:|
| Burst | 1,050 |
| Sale | 2,250 |
| Storm | 1,201 |
| Lapse | 26,666 |
| Growth | 60,000 |

In the lapse workload, 19,925 of 20,000 holds expired through the queue, and every third hold had checked out first.

**Growth.** Each row is one process. Completed/s covers all 60,000 commands.

| Writer | Round | Completed/s | First window/s | Last window/s | p50 µs | p99 µs | p99.9 µs | Last-window p99 µs | Peak RSS KiB | CPU s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Scanning | 1 | 10,088 | 91,716 | 4,306 | 73.00 | 434.54 | 758.29 | 639.96 | 42,848 | 5.83 |
| Scanning | 2 | 13,728 | 100,980 | 7,159 | 62.04 | 227.04 | 317.46 | 282.12 | 42,880 | 4.34 |
| Scanning | 3 | 13,934 | 102,556 | 6,827 | 57.83 | 232.62 | 339.92 | 290.46 | 42,864 | 4.28 |
| Indexed | 1 | 2,900,460 | 2,851,847 | 3,047,581 | 0.29 | 1.29 | 2.25 | 1.17 | 42,848 | 0.03 |
| Indexed | 2 | 2,827,421 | 2,725,105 | 2,962,816 | 0.29 | 1.33 | 4.00 | 1.17 | 42,784 | 0.03 |
| Indexed | 3 | 2,704,154 | 2,643,230 | 2,836,913 | 0.29 | 1.38 | 4.21 | 1.21 | 42,720 | 0.03 |

The scanning writer lost 93–95% of its throughput between the first and last windows. The indexed writer did not degrade. The opposite trend is within this host's noise. Peak memory was the same, because retained bookings and receipts dominate and the soak keeps at most one live claim. Memory still grows with history.

**Limits.**
- The macOS clock ticks every 41.67 ns, so sub-microsecond percentiles are quantized.
- Wall time includes the same discarded burst warm-up in every process.
- The workload exercises one leg and one live hold. Wide live inventories and many legs per booking are covered only by the shadow and property tests, without timing.
- The writer excludes disk, replication, admission and the P7 owner's own projection and expiry scans.
- These results do not assign separate costs to the expiry scan and the claim scan.

### Owner work around each command

The P7 owner does more than apply commands:

- Before each request, it checks for a due hold.
- After each commit, it projects open seats for both feed keys.
- After each message, it walks outstanding effects.

The index now serves those reads as `next_expiry`, `open_seats` and `pending`, plus `confirmations` and `alerts`. `profile owner` repeats the growth sequence and does this work after every command, using either the scanning or the indexed views. The owner itself is unchanged.

```sh
cargo build --locked --release -p meridian-runtime --bin profile
python3 scripts/writer_index.py --out runs/owner-views.json --parts shadow owner
```

The [recorded run](evidence/owner-views.json) used the same shared Mac, with a load average of 8–15. The shadow run fed the same 91,167 events to both writers. Every 1,000 events and at the end, it compared pending effects, confirmations, alerts, next expiry and open seats on all three legs. All 94 snapshots matched. The lapse workload ended with 6,666 outstanding authorizations on expired holds. Burst, sale and storm each ended with 150 confirmations.

| Views | Round | Completed/s | First window/s | Last window/s | p50 µs | p99 µs | p99.9 µs | Last-window p99 µs | Peak RSS KiB | CPU s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Scanning | 1 | 3,268 | 24,264 | 1,606 | 277.04 | 919.67 | 1,357.42 | 1,103.58 | 42,944 | 18.10 |
| Scanning | 2 | 3,912 | 25,872 | 1,963 | 230.33 | 687.71 | 972.38 | 837.42 | 42,912 | 15.13 |
| Scanning | 3 | 3,274 | 23,259 | 1,547 | 263.29 | 974.29 | 1,355.92 | 1,138.25 | 42,864 | 18.08 |
| Indexed | 1 | 190,712 | 191,523 | 189,530 | 5.04 | 7.75 | 16.29 | 8.21 | 42,720 | 0.33 |
| Indexed | 2 | 183,575 | 187,171 | 188,057 | 5.25 | 8.08 | 18.54 | 7.25 | 42,960 | 0.34 |
| Indexed | 3 | 187,326 | 185,272 | 193,093 | 5.17 | 7.25 | 15.29 | 6.67 | 42,832 | 0.33 |

With the owner's reads, the scanning views lost 92–93% of their throughput between the first and last windows. The indexed views stayed flat. They add about 5 µs per command over `apply` alone. That is consistent with copying two 175-seat layouts for projection, as the owner does today, but it was not profiled separately. The workload has no outstanding effects. The indexed effect walk therefore visits nothing, while the scan still visits every booking. It excludes the owner's feed publication, telemetry, idempotency history, HTTP and journal.
