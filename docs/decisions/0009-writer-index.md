# 0009 · Index expiry and live claims as a shadow candidate

**Decision.** Add an opt-in index to the airline Writer. It keeps an expiry queue of holds that can lapse and the live booking IDs for each leg. `Writer::with_index` rebuilds it from the current bookings. It follows only the booking named by each input and any holds that fall due. Bookings, receipts and the journal stay authoritative. The index is never journaled and is excluded from Writer equality. `Writer::new` keeps the original scans. The P7 connected owner continues to use them, as [decision 0008](0008-capacity.md) requires until review.

The index removes the two scans that grew with retained bookings in `Writer::apply`. One expired holds on every event. The other found claims during validation, stopped-leg changes, `used` and `displaced`. The same index serves the reads outside `apply`: `pending`, `confirmations`, `alerts`, `next_expiry` and `open_seats`. It tracks outstanding effects, payment reviews and capture references as well, because only the booking an input names can change them. `next_expiry` and `open_seats` match the P7 owner's due-hold check and availability projection. The owner still computes both with its own scans, so switching it means calling these views on an indexed writer. Retained bookings and receipts still grow memory. Compaction is a separate change.

## Evidence

The paired property test drives random traces through both writers and enables the index at a random step. Traces include reserves on all three fares, releases, checkouts, authorization and capture reports, voids, timers, lapsed holds, rebooking and stopped legs. Every step must produce the same decision, equal state, identical `used`, `deficit` and `displaced` values and an index equal to a rebuild. Four deliberate defects all failed the test:

- skipping expiry
- not reindexing after rebooking
- not clearing stopped-leg claims
- not indexing new holds

The [shadow and growth comparison](../evidence/writer-index.json) replays burst, sale, storm, 20,000 lapsing holds and the 60,000-command soak sequence through both writers. All 91,167 decisions and final states matched, and 19,925 holds lapsed through the queue. On the same growing sequence, the scanning writer fell from about 100,000 commands/s in the first 10,000-command window to 4,306–7,159 in the last. The indexed writer stayed at 2.6–3.0 million in every window, with p99 near 1.3 µs. Peak process memory was 42.7–42.9 MiB for both. See [the profile notes](../profiles.md#indexed-writer-comparison) for conditions and limits.

A follow-up indexed the owner's reads. After every step, the property test compares each view with the scanning writer and with independent copies of the owner's projection and due-hold formulas. Six more deliberate defects failed it:

- unindexed pending effects
- unindexed reviews
- unindexed confirmations
- the latest instead of the earliest expiry
- open seats that ignore claims
- pending effects never removed

The [owner comparison](../evidence/owner-views.json) repeats the growth sequence and adds the owner's due-hold check, two-leg projection and effect walk to every command. The scanning views fell from 23,259–25,872 commands/s in the first window to 1,547–1,963 in the last. The indexed views held 178,026–196,174 in every window, with p99 under 11 µs. The shadow run matched 94 snapshots of every view as well as all decisions. See [the profile notes](../profiles.md#owner-work-around-each-command).

## Release and rollback

The connected switch is still not approved. The owner's views now exist. Before the switch, call them from the owner on an indexed writer and repeat the paired comparison with connected replay and recovery. Run the held-out performance test with an external client generator and complete the safety review from decision 0008. Rollback is to construct the Writer without `with_index`. No record, snapshot or protocol changes, and replay rebuilds identical state either way.
