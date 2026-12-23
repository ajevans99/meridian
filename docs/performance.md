# What can Meridian sustain?

**The DTW prototype can recover a sale in the local drill. It has no demonstrated global capacity.** The same in-memory writer exceeded 300,000 commands/s in short representative tests and dropped to 798/s in the last five seconds of a growing workload. Commit batching helped the durable paths. Delayed inventory caused failed purchases even when search was fast.

All tests used synthetic data. No cloud infrastructure was provisioned. Results were collected in a shared Linux development environment, separate from the self-hosted CI machines. The inputs in [Architecture §18](../ARCHITECTURE.md#18-capacity-and-reliability-budgets) are proposed targets. The regional tests used one thousandth of the specified mix on loopback.

## Gate review

| Target | Result | Evidence |
|---|---|---|
| In-memory writer 100,000 commands/s | Met briefly, missed over time | 453,699/s burst, 332,247/s skewed sale, 330,727/s storm. 1,861/s across the 30-second soak. The opt-in [indexed shadow writer](profiles.md#indexed-writer-comparison) held 2.6–3.0 million/s over a 60,000-command growing run on a shared Mac. With the owner's projection, due-hold check and effect walk added, scanning fell to 1,547–1,963/s and the [indexed views](profiles.md#owner-work-around-each-command) held 183,575–190,712/s. The P7 path still scans. |
| In-memory application p99 under 100 μs | Met briefly, missed over time | Burst 5.79 μs, sale 9.87 μs, storm 10.63 μs. Soak 3,680 μs. Indexed shadow p99 1.29–1.38 μs on the Mac, 7.25–8.08 μs with the owner's reads. |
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

## Operational triage

* If demand outruns service, compare admission losses, business reasons and time waiting with per-batch commit and application times. Preserve checkout lookups and effect reconciliation. Stop increasing traffic when the queue or launch lag grows.
* If claim processing degrades without queueing, compare live and retained bookings and the five-second windows. Keep the input trace for an indexed replay comparison.
* If one market becomes stale, suppress expired responses, isolate that key, route to a current view and recheck at the authority. Follow the [regional recovery procedure](regional.md).
* If quorum or capture state is uncertain, follow the [restoration drill](recovery.md) and [operator atlas](atlas.md). Preserve original identities. Never create a new payment request to resolve a lost reply.
