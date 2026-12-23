# 0011 · Keep queue room for cleanup and cap each departure's holds

**Decision.** When the host gains a class-aware queue, admit cleanup ahead of new shopping. Releases, and later capture reconciliation and any queued expiry, may use the whole queue. New holds and other shopping may join only while fewer than 48 of 64 slots are taken, and holds for any one departure only while fewer than 16 of them are queued. Refuse everything else with the existing retryable 503 `overloaded`. A refused command never reaches the writer and never counts as a booking or a completed command. Keep group commits of up to eight from [decision 0010](0010-group-commit.md). This is a shadow result. The P7 owner keeps its single shared channel until the host change is reviewed, as [decision 0008](0008-capacity.md) requires.

## Evidence

`quorum admission` replayed the same seeded arrivals into a shared first-come queue and the reserved queue above. Demand was 2, 4 and 8 times this Mac's single-record rate, with single-record commits and with groups of up to eight. Three rounds rotated the order. A hot two-seat departure took four of every ten arrivals and a one-seat market took one. The other five released those holds in order, so a seat stays held only if its release is shed. See [the performance notes](../performance.md#does-reserved-admission-protect-cleanup) and [the evidence](../evidence/admission.json).

- **Releases.** Reserved admission shed none of the 16,194 releases offered across its 18 trials. With single-record commits the shared queue shed 26.4–81.4% of releases and stranded all three seats in each of its nine trials. After that, both markets could only reject. In five seconds, 16–32 hot and 8–22 other holds won seats, against 162–216 and 106–125 with the reserve.
- **The cost moved to the hot departure.** With single-record commits, the cap raised hot-hold shedding from 31.3–75.3% to 50.9–88.9% and lowered shedding in the other market from 36.4–88.1% to 13.1–77.0%. The shopping limit also cut p99 latency from 509–566 ms to 379–422 ms, because fewer commands could wait ahead.
- **With groups of up to eight.** At 2× and 4× neither queue shed anything, and both produced identical journals and decisions. At 8× the shared queue shed 29 releases (1.17%) in one round and stranded all three seats. That round accepted 336 hot and 143 other holds, against 985–1,000 and 497–505 in every other 8× trial. The reserved queue shed no releases. Its cap shed 3, 18 and 88 hot holds (0.2–4.4%), including 3 in the round where the shared queue shed nothing.
- **Correctness.** All 36 journals read back from disk matched the acknowledged logs, and every online decision matched a scanning replay. Six pairings where both admissions admitted every arrival were identical: 12 runs and 11,343 scheduled commands. A simulated-clock burst matches an independent Python model exactly. Separate tests cover sustained overload and agreement without shedding. Each of three deliberate admission defects failed them: confining cleanup to the shopping slots, ignoring the hot cap and never releasing the hot count.

## Choosing the numbers

The trial tested one setting. Sixteen of 64 slots is a quarter of the queue held for cleanup. A cap of 16 holds per departure leaves at least 32 shopping slots for other markets. Neither number was tuned. Derive them from measured release, callback and expiry rates per departure, then repeat this trial with that mix before changing the host.

## Before updating the host

- Classify each request before it is queued, from the request alone. A release or provider callback is cleanup. A hold counts against every departure it claims. Admission must not read writer state, and it stays outside the business transition and its journal.
- The P7 host queues every request through one bounded channel with `try_send`. A full channel returns 503 with `Retry-After: 1`. Provider callbacks use `blocking_send` on the same channel, so they wait rather than being shed. A class-aware queue replaces that channel. Callbacks should take cleanup slots, not block the provider worker.
- P7 already folds expiry into one `Timer` input before handling any message when a hold is due. A 200 ms wake covers idle periods and is dropped when the channel is full. Keep expiry coalesced. Never queue one timer per hold.
- Count queued holds per departure, not only for one hot key. Release a departure's count when its holds leave the queue.
- Export queue depth and refusals by class and departure as telemetry outside semantic hashes. The [connected contract](../connected.md) tells clients to respect `Retry-After` and reuse the original ID after a 503. Measure the resulting retry load, which this trial excludes.

## Limits

The market has three seats, so one stranded seat removes a third of the inventory. Accepted-hold counts therefore overstate the business effect. The number of stranded seats is the transferable measure. Holds outlast each five-second trial, so a stranded seat stays held for the rest of it. In the host it would stay held until its hold expires. The workload has no expiry, callbacks or capture reconciliation, so the reserve was exercised only by releases. There is one shared Mac and its internal SSD, with no quorum, HTTP or Linux run.

## Release and rollback

No host change is approved here. The experiment touches only the `quorum` test binary. A shared queue is the same policy with 64 shopping slots and a cap of 64, so rollback is a setting and needs no record conversion. On a correctness failure, stop the candidate, keep the failing directory and compare it with the same arrival seed.
