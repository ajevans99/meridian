# 0009 · Index expiry and live claims as a shadow candidate

**Decision.** Add an opt-in index to the airline Writer. It keeps an expiry queue of holds that can lapse and the live booking IDs for each leg. `Writer::with_index` rebuilds it from the current bookings. It follows only the booking named by each input and any holds that fall due. Bookings, receipts and the journal stay authoritative. The index is never journaled and is excluded from Writer equality. `Writer::new` keeps the original scans. The P7 connected owner continues to use them, as [decision 0008](0008-capacity.md) requires until review.

The index removes the two scans that grew with retained bookings in `Writer::apply`. One expired holds on every event. The other found claims during validation, stopped-leg changes, `used` and `displaced`. The remaining scans are `pending`, `confirmations`, `alerts` and the P7 owner's `project` and `expire` checks. They run outside `apply` but still visit every booking. Moving the owner to the indexed writer would therefore not remove growth on the connected path. Indexed views for availability projection, next expiry and pending effects must come first. Retained bookings and receipts still grow memory. Compaction is a separate change.

## Evidence

The paired property test drives random traces through both writers and enables the index at a random step. Traces include reserves on all three fares, releases, checkouts, authorization and capture reports, voids, timers, lapsed holds, rebooking and stopped legs. Every step must produce the same decision, equal state, identical `used`, `deficit` and `displaced` values and an index equal to a rebuild. Four deliberate defects all failed the test:

- skipping expiry
- not reindexing after rebooking
- not clearing stopped-leg claims
- not indexing new holds

The [shadow and growth comparison](../evidence/writer-index.json) replays burst, sale, storm, 20,000 lapsing holds and the 60,000-command soak sequence through both writers. All 91,167 decisions and final states matched, and 19,925 holds lapsed through the queue. On the same growing sequence, the scanning writer fell from about 100,000 commands/s in the first 10,000-command window to 4,306–7,159 in the last. The indexed writer stayed at 2.6–3.0 million in every window, with p99 near 1.3 µs. Peak process memory was 42.7–42.9 MiB for both. See [the profile notes](../profiles.md#indexed-writer-comparison) for conditions and limits.

## Release and rollback

The connected switch is still not approved. Before it, index the owner's remaining scans and repeat the paired comparison with connected replay and recovery. Run the held-out performance test with an external client generator and complete the safety review from decision 0008. Rollback is to construct the Writer without `with_index`. No record, snapshot or protocol changes, and replay rebuilds identical state either way.
