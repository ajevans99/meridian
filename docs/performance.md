# What can Meridian sustain?

**The DTW prototype can recover a sale in the local drill. It has no demonstrated global capacity.** The same in-memory writer exceeded 300,000 commands/s in short representative tests and dropped to 798/s in the last five seconds of a growing workload. Commit batching helped the durable paths. Delayed inventory caused failed purchases even when search was fast.

All tests used synthetic data. No cloud infrastructure was provisioned. Results were collected in a shared Linux development environment, separate from the self-hosted CI machines. The inputs in [Architecture §18](../ARCHITECTURE.md#18-capacity-and-reliability-budgets) are proposed targets. The regional tests used one thousandth of the specified mix on loopback.

## Gate review

| Target | Result | Evidence |
|---|---|---|
| In-memory writer 100,000 commands/s | Met briefly, missed over time | 453,699/s burst, 332,247/s skewed sale, 330,727/s storm. 1,861/s across the 30-second soak. The opt-in [indexed shadow writer](profiles.md#indexed-writer-comparison) held 2.6–3.0 million/s over a 60,000-command growing run on a shared Mac. The P7 path still scans. |
| In-memory application p99 under 100 μs | Met briefly, missed over time | Burst 5.79 μs, sale 9.87 μs, storm 10.63 μs. Soak 3,680 μs. Indexed shadow p99 1.29–1.38 μs on the Mac. |
| 250,000 timetable searches/s on 3.65 million legs | Untested | Snapshot lookup and JSON encoding reached 29,032/s on two keys. No full timetable or route enumeration. |
| Mixed 250,000 searches, 10,000 holds and 2,000 checkouts per second | Untested at scale | Two 60-second runs at 250, 10 and 2 per second with simulated origin delays. |
| Search p99 under 120 ms per origin | Inconsistent at reduced rate | Missed at all origins in trial one. Met at all three in the repeat with lower launch lag. |
| Hold and checkout p99 under 500 ms per origin | Met at reduced rate | Both runs passed. Only four successful checkouts per run. Most attempts were business rejections. |
| Operational errors at most 0.1% per endpoint per origin | Missed for London search | 6.44% then 6.60% from suppressed offers. Other search and write endpoints met the reduced-rate budget. |
| Availability lag p99 under two seconds | Missed on the hot key | About 28 s during a forced feed pause. The other route stayed below 300 ms. |
| Suppress offers older than 30 seconds | Met in both trials | The oldest delivered hot-route view was under 30 seconds. |
| Single-node recovery, fenced quorum and current reads | Met for injected cases | Lost replies, restarts, incomplete transfer, minority partition and simulated disk exhaustion. No acknowledged losses, duplicate captures or duplicate seat assignments. |
| Reference airline, 100 million people, 20 billion events, five nines | Untested | The history benchmark measures repeated 10,000-person synthetic weeks. No year-long availability or geography claim. |

See [component timing and distributions](profiles.md), [regional failures and repeat](regional.md), [the failure timeline and restoration drill](recovery.md) and [the decision and rollback conditions](decisions/0008-capacity.md).

## What does durability cost?

The [commit evidence](evidence/commit.json) compares a memory baseline, a local synced journal and three local process voters. All modes use the same two-leg claim and release sequence. The isolated component profiles above use different workloads. Compare within this table only.

| Storage | Commands per commit | Admission limit | Completed/s | Response p99 ms | Queue p99 ms | Commit p99 ms per batch |
|---|---:|---:|---:|---:|---:|---:|
| Memory | 1 | 64 | 352,572 | 1.31 | 1.30 | 0.002 |
| Memory | 8 | 64 | 244,152 | 1.72 | 1.64 | 0.13 |
| Local | 1 | 64 | 241 | 328.94 | 320.87 | 13.83 |
| Local | 8 | 64 | 2,012 | 47.84 | 45.82 | 19.68 |
| Quorum | 1 | 64 | 46 | 1,997.33 | 1,971.09 | 69.65 |
| Quorum | 8 | 64 | 404 | 242.81 | 168.41 | 59.54 |
| Local | 1 | 16 | 426 | 44.75 | 42.12 | 5.50 |
| Local | 8 | 16 | 2,613 | 12.89 | 8.38 | 9.88 |
| Quorum | 1 | 16 | 75 | 275.42 | 258.22 | 35.30 |
| Quorum | 8 | 16 | 529 | 100.57 | 62.50 | 62.42 |

**The shallow queue shed 75% of offered commands.** Each configuration receives 32 simultaneous 64-command waves after one unmeasured warm-up wave. At depth 64 all 2,048 complete, including 768 business rejections. Depth 16 admits and completes 512, including 192 business rejections. The other 1,536 are shed before the timed service loop. There is no retry amplification in this experiment. Each wave resets state. The harness compares every terminal writer with independent replay of the admitted prefix and checks equivalence across storage modes and batch sizes.

Queue time starts when the wave arrives and stops at batch start. Commit includes preparing inputs, plus the selected persistence path. The quorum path serially checks the current ballot, sends a full replacement prefix over private pipes and waits for all reachable responses. It requires two acknowledgments. Local storage writes only the new batch. The comparison therefore includes different write volumes and IPC, and cannot isolate the cost of consensus alone. Command time includes queueing through applied batch. Setup, election, fixture construction, validation, process teardown, external network and provider work are excluded. Percentiles use nearest rank and cannot be added. The JSON contains all twelve configurations, p50/p95/p99/p99.9, duration and logical bytes.

The same [profile host](profiles.md) ran these trials in release mode on CPUs 0–5. No cgroup limits were visible. Calibration and local compilation could contend for resources. The test stores one fresh 64-command wave at a time. Limit the experiment to the supplied fixtures and use a fresh directory.

```sh
cargo build --locked --release -p meridian-runtime --bin quorum
mkdir -p runs
taskset -c 0-5 target/release/quorum load runs/commit-01 > runs/commit-01.json
```

## Does group commit hold under continuous demand?

**On a local synced journal, groups of up to eight kept up with four times the single-record rate and shed nothing.** Committing one command per record shed 35–82% of offered commands once demand exceeded about 125 per second. The [continuous trials](evidence/group-commit.json) and [decision 0010](decisions/0010-group-commit.md) answer the open question from the wave tests above.

`quorum group` first times 200 single-command records on the target storage. It then offers seeded Poisson arrivals at 0.5, 2, 4 and 8 times that rate for five seconds each. Arrivals never wait for replies. One committer drains a 64-command queue into synced records through the same `Store` as the P7 host. A command that arrives when the queue is full is shed. A release whose hold was shed is withdrawn rather than offered. Latency runs from the scheduled arrival until the record is durable and applied, so a stalled committer cannot hide delay. Three rounds rotate the policy order on identical arrivals:

- **Single commit.** One command per record.
- **Group ≤8, no wait.** Take up to eight queued commands as soon as the committer is free.
- **Group ≤8, 1 ms wait.** When idle, wait up to 1 ms for a full batch.

| Offered | Policy | Shed | Completed/s | Batch p50 | p50 ms | p99 ms |
|---|---|---:|---:|---:|---:|---:|
| 0.5× · 62/s | Single commit | 0% | 58–65 | 1 | 7.9–11.1 | 26.5–44.7 |
| | Group ≤8, no wait | 0% | 58–65 | 1 | 8.0–9.8 | 15.5–20.8 |
| | Group ≤8, 1 ms wait | 0% | 58–65 | 1 | 9.0–9.3 | 16.2–48.1 |
| 2× · 250/s | Single commit | 35–40% | 124–130 | 1 | 488–511 | 535–585 |
| | Group ≤8, no wait | 0% | 242–258 | 2 | 11.0–11.7 | 15.8–18.8 |
| | Group ≤8, 1 ms wait | 0% | 242–258 | 2 | 11.0–11.6 | 16.3–24.2 |
| 4× · 500/s | Single commit | 65–69% | 119–132 | 1 | 484–513 | 521–699 |
| | Group ≤8, no wait | 0% | 496–510 | 4 | 11.5–12.2 | 18.8–77.0 |
| | Group ≤8, 1 ms wait | 0% | 496–510 | 4 | 11.0–11.7 | 16.8–23.0 |
| 8× · 999/s | Single commit | 80–82% | 126–140 | 1 | 479–511 | 514–535 |
| | Group ≤8, no wait | 0–2.5% | 962–998 | 8 | 14.2–55.6 | 46.9–80.3 |
| | Group ≤8, 1 ms wait | 0–1.7% | 958–998 | 8 | 15.1–31.4 | 48.7–101.0 |

- **Commit cost did not grow with the batch.** Records took 7.1–8.3 ms at the median from one command to eight, at 201–257 bytes per command. The limit therefore sets the ceiling, about eight times the single-record rate on this disk. At 8×, 453–595 of 621–698 batches were full and queue p99 reached 40–90 ms.
- **The 1 ms wait did not form larger batches.** Commands that arrived during the previous sync did. At the lowest load the wait raised median latency by 0.7 and 1.3 ms in two rounds. In the contended round, the no-wait trial was slower.
- **Grouping helped even below capacity.** Clustered arrivals queued behind a sync, and grouping cut p99 at 0.5× from 26.5–44.7 ms to 15.5–20.8 ms.
- **Decisions matched.** In all 36 trials the journal read back from disk equaled the acknowledged log, and online decisions from the indexed writer equaled a scanning replay. In 10 pairings where two or more policies admitted every arrival, their journals and decisions were identical. These covered 23 runs and 17,262 scheduled commands. After any shedding, logs differ by design. A withdrawn release leaves its seat held, so business rejections are not comparable between policies. At 8× the group trials recorded 1,841 to 3,106.
- **The committer met its deadlines.** At p99, batches started within 50 µs of their deadline in 33 of 36 trials. Three trials in one round started 0.4–9.9 ms late during host contention. The harness sleeps half the remaining time and yields for the last 400 µs. Plain sleeps on this Mac overshot by about a quarter of the requested time, which inflated the low-load latency of every policy in a discarded first run.

Apple M5 Max, 18 logical CPUs, 64 GiB, macOS 27.3, internal APFS SSD at 95% use, Rust 1.90.0 release. `Store` syncs each record and its directory, which uses `F_FULLFSYNC` on macOS. A single-command record took 8.01 ms at p50 and 14.51 ms at p99. The machine was shared: load average 7.1–8.8, three booted simulators and 27 of 28 GiB swap in use. Peak RSS was 20 MiB. The trials exclude network, HTTP and JSON responses, feed publication, provider effects, the owner's projection and idempotency history, and replication. Quorum remains untested under continuous demand, because the voters install the full prefix on every commit. There is no Linux run yet.

```sh
cargo build --locked --release -p meridian-runtime --bin quorum
mkdir -p runs
target/release/quorum group runs/group-01 > runs/group-01.json
```

Two optional arguments after the directory set the seconds of arrivals per trial and the number of rounds. The defaults are 5 and 3.

## Does reserved admission protect cleanup?

**Keeping 16 of 64 queue slots for cleanup shed no releases in 18 trials. A shared queue shed up to 81% of them and left every seat in the market held.** These [admission trials](evidence/admission.json) answer the third item in [decision 0008](decisions/0008-capacity.md), and [decision 0011](decisions/0011-admission.md) records the result.

`quorum admission` reuses the committer, calibration and Poisson arrivals from the group trial above. The market has a hot SEA–DTW–JFK departure with two seats and an unrelated MSP–DTW leg with one. In every ten arrivals, four hold a hot seat, two per seat, and one holds the other seat. The next five release those holds in the same order. Every hold that wins a seat therefore gives it back unless its release is shed. A shed release strands the seat until its hold expires, which is after the trial ends. The same arrivals at 2, 4 and 8 times the single-record rate reach two queues:

- **Shared.** One first-come queue of 64 commands.
- **Reserved.** A hold joins only while fewer than 48 commands are queued. A hot-departure hold also needs fewer than 16 hot holds queued. A release joins whenever the queue has room.

Each queue runs with single-record commits and with groups of up to eight without a deliberate wait. Three rounds rotate the order. A shed command is an overload error and never reaches the writer. Accepted holds count seats won in five seconds of arrivals.

| Offered | Commit | Queue | Releases shed | Hot holds shed | Other holds shed | Stranded seats | Accepted hot · other | p99 ms |
|---|---|---|---:|---:|---:|---:|---:|---:|
| 2× · 250/s | Single | Shared | 26.4–34.7% | 31.3–33.7% | 36.4–42.6% | 3 | 28–32 · 13–22 | 515–551 |
| | | Reserved | 0% | 50.9–53.0% | 13.1–15.1% | 0 | 162–172 · 106–112 | 394–408 |
| | Group ≤8 | Shared | 0% | 0% | 0% | 0 | 245–258 · 122–129 | 16.1–16.5 |
| | | Reserved | 0% | 0% | 0% | 0 | 245–258 · 122–129 | 17.1–20.0 |
| 4× · 501/s | Single | Shared | 51.8–58.0% | 58.4–61.0% | 69.3–71.7% | 3 | 18–20 · 9–12 | 513–566 |
| | | Reserved | 0% | 75.7–77.7% | 50.2–54.3% | 0 | 194–203 · 116–125 | 379–422 |
| | Group ≤8 | Shared | 0% | 0% | 0% | 0 | 502–508 · 251–254 | 16.4–21.4 |
| | | Reserved | 0% | 0% | 0% | 0 | 502–508 · 251–254 | 17.1–24.1 |
| 8× · 1,001/s | Single | Shared | 75.9–81.4% | 73.1–75.3% | 85.2–88.1% | 3 | 16–17 · 8 | 509–565 |
| | | Reserved | 0% | 88.4–88.9% | 76.3–77.0% | 0 | 207–216 · 116–118 | 399–421 |
| | Group ≤8 | Shared | 0–1.2% | 0–1.8% | 0–1.2% | 0–3 | 336–1,000 · 143–500 | 36.0–120.8 |
| | | Reserved | 0% | 0.2–4.4% | 0% | 0 | 985–995 · 497–505 | 44.4–58.3 |

- **A shed release cost more than one command.** With single-record commits, the shared queue stranded all three seats in every trial. Both markets then rejected every later hold. At 8× with groups, one shared round shed 29 of 2,480 releases and accepted 336 hot and 143 other holds. Every other 8× group trial accepted 985–1,000 and 497–505.
- **The cap moved shedding to the hot departure.** With single-record commits, the reserved queue shed more hot holds and fewer holds in the other market. Capping shopping at 48 slots also cut p99 from 509–566 ms to 379–422 ms, because fewer commands could wait ahead. At 8× with groups the cap shed 3, 18 and 88 hot holds, including 3 in a round where the shared queue shed nothing. That is the price of the reserve.
- **Groups removed most of the difference.** At 2× and 4× neither queue shed anything, and both admitted the same commands. Releases stayed within the 0.1% error budget in all 18 reserved trials and in 8 of 18 shared trials.
- **Decisions matched.** All 36 journals read back from disk matched the acknowledged logs, and every online decision matched a scanning replay. Six pairings where both queues admitted every arrival had identical journals and decisions, covering 12 runs and 11,343 scheduled commands. At p99, every batch started within 20 µs of its deadline.

The [group trial's](#does-group-commit-hold-under-continuous-demand) Mac ran these trials. A single-command record took 7.99 ms at p50 and 11.60 ms at p99, about 125/s. The load average was 4.6–6.5, two simulators were booted, about 26 of 27 GiB swap was in use and the data volume was 96% full. The run took 192 seconds with a 20 MiB peak RSS. The market has only three seats, so one stranded seat removes a third of the inventory. Count stranded seats rather than accepted holds when transferring this result. The workload has no expiry, provider callbacks or retries.

```sh
cargo build --locked --release -p meridian-runtime --bin quorum
mkdir -p runs
target/release/quorum admission runs/admission-01 > runs/admission-01.json
```

The optional seconds and rounds arguments match `quorum group`.

## Operational triage

* If demand outruns service, compare admission losses, business reasons and time waiting with per-batch commit and application times. Preserve checkout lookups and effect reconciliation. Stop increasing traffic when the queue or launch lag grows.
* If claim processing degrades without queueing, compare live and retained bookings and the five-second windows. Keep the input trace for an indexed replay comparison.
* If one market becomes stale, suppress expired responses, isolate that key, route to a current view and recheck at the authority. Follow the [regional recovery procedure](regional.md).
* If quorum or capture state is uncertain, follow the [restoration drill](recovery.md) and [operator atlas](atlas.md). Preserve original identities. Never create a new payment request to resolve a lost reply.
