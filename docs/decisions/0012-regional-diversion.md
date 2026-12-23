# 0012 · Divert a stale key to a current replica before suppressing it

**Decision.** In the next regional trial, a search replica that holds a key's snapshot for more than one second without a refresh routes searches for that key to a replica with a current snapshot. It serves locally again as soon as its own snapshot refreshes. The 30-second suppression stays as the last guard when no replica is current. Holds and checkouts keep going to the writer, so a fresh hold decision stays authoritative. This is a shadow result for the loopback harness. No deployed routing exists, and [decision 0008](0008-capacity.md) approves only shadow experiments.

## Evidence

`scripts/regional.py --compare 3` alternated the existing suppression policy and diversion for three rounds of the same 60-second schedule. Faults included London's frozen DTW–SEA feed and Seattle's outage. See [the regional notes](../regional.md#divert-stale-routes-before-suppressing) and [the evidence](../evidence/regional-divert.json).

- **Freshness.** DTW–SEA lag p99 fell from 28.13 s to 262–265 ms across origins and from 29.3 s to 325–326 ms at London. That meets the two-second target. London suppressed 317–319 searches (6.34–6.38%) without diversion and none with it.
- **Customer impact.** Holds placed on a stale offer that lost the seat fell from 125–131 to 61–69. False offers fell from 3,126–3,224 to 1,594–1,842. False sellouts rose from 1,293–1,305 to 1,585–1,660. The frozen London view always showed the seat open, which hid ordinary turnover. Under diversion, London's false sellouts were close to Seattle's.
- **Cost.** London search p99 rose from 8.6–9.2 ms to 98.1–98.5 ms, because diverted reads pay the 95 ms trip to Detroit. It stayed under the scaled 120 ms target.
- **Isolation and effects.** DTW–MSP was never diverted, and its lag, suppression and holds did not change. Seattle's outage fallback was identical. Every trial captured all four purchases exactly once, with confirmation p50 of 59.0–61.2 ms under both policies.

## Before a live change

- Bound the diverted load. One stale key moves its whole search traffic to the writer region. Cap diverted requests per key and region, and suppress beyond the cap rather than overload the current replica.
- Detect staleness from the source revision as well as snapshot age. Age catches a stalled feed but not one that refreshes promptly from a lagging projection.
- Expose diversion by key, origin and target as telemetry outside semantic hashes, with the oldest snapshot age per key.
- Choose the threshold from measured refresh intervals and trip times at each origin. One second was untuned. In this trial no live key was ever diverted.
- Measure conversion and lost sales with a shopper model that reacts to what it sees. The harness attempts holds on a fixed schedule, so both policies granted 84.
- Repeat at a higher rate with the generator on a separate host, and on Linux with CPU pinning.

## Release and rollback

No routing change is approved. The experiment adds a policy flag to the loopback harness, whose default is the existing suppression. Rollback is that default. On a correctness failure, such as a hold granted against a seat the writer did not free, stop the candidate and compare the same schedule under both policies.
