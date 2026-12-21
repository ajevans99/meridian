# 0008 · Keep atomic itineraries and remove avoidable work first

**Decision.** Retain one logical mutation owner for the next prototype. There is no demonstrated production headroom. Do not approve global traffic, shard by flight or route real payments to the recovery drill.

The [measurements](../performance.md) separate four costs.

1. **CPU and state growth.** The in-memory soak slowed by 87% as released bookings accumulated. The current writer visits stored bookings for expiry and scans claims during validation. Maintain an expiry queue and indexes of live claims by leg, and keep the journal as the replay authority. Compare memory, tail latency and exact decisions under the same growing workload. Separate profiling is needed to assign causal shares to individual scans.
2. **Storage and consensus.** Local sync and three serial voter exchanges consumed most of the burst budget. Batching eight entries cut waiting, with no decision divergence. Validate a bounded group commit under continuous demand and a maximum wait before updating the host. The full prefix test intentionally overstates steady-state write volume compared with an incremental log.
3. **Admission.** A shallower queue discarded 75% of traffic. Prefer reserving capacity for release, expiry and capture reconciliation and limiting new shopping on the hot departure. Recheck the error budget with the same arrivals. Never count a rejected admission as a completed booking.
4. **Regional delivery.** The injected WAN delays and cache pause matter even with spare local processing capacity. Divert stale resources to a current replica before disabling display. A fresh hold decision remains authoritative. Track lost sales, surprise sellouts and real capture completion separately from rejection latency.

If those changes leave an observed CPU limit, compare colocated virtual partitions with one commit boundary, a transactional database with serializable itinerary updates and a deterministic scheduler over declared resource sets. Independent leg writers would need durable preparation, atomic visibility, recovery of undecided transactions and stable effect keys. The current evidence does not justify that operational risk.

## Release and rollback

Only shadow experiments on synthetic traffic are approved here. Require identical decisions on paired workloads, zero acknowledged loss, no duplicate capture or claim across repeated faults, a held-out performance run with measured headroom, representative successful purchases, an external client generator and a safety review before considering a connected change. Run an independent-host quorum test before enabling replicated authority. Until then keep the P7 path unchanged.

On any correctness failure, stop the experiment, fence effects and preserve the first failing directories. Reconcile original intents before resuming. If latency, freshness or rejection budgets regress, stop replaying the candidate, restore the prior routing and admission configuration and compare the same case IDs. The production switch does not exist in this phase. Rolling back the test binaries requires no conversion of P7 records. Do not load voter images into the connected store.
