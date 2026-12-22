# DTW historical model v1

The annual baseline is a synthetic domestic reconstruction for testing replay and experimental methods. The reference adapter supplies the direct fare. The validation script also fits a demand multiplier on July 2023 synthetic traffic. The following schedules, behavior, market mix, costs, weather and service rules are explicit fixture assumptions. International demand is unsupported. The P4 Tokyo date-line test does not provide demand evidence for this baseline.

For the optional V2 destination weights and seasonal ceiling, see the [market refit](data-calibration.md#market-refit). The [V3 trial](data-calibration.md#seasonal-transfer) uses separate ordinary and peak demand levels and uses either synthetic catchment size or flight duration to transfer one destination weight. The assumptions below describe the V1 default.

## Reporting window

The default run starts at 00:00 UTC on January 1, 2023. Day zero is January 1, 2024. A complete report covers days 0 through 365, including February 29. Advance sales continue through December 31. The January 1, 2025 checkpoint retains unflown purchases and searches due to resume. An explicit cold start omits preceding households’ trip histories and advance bookings. Never combine its totals with a warmed run.

A committed day settles that day's travel, offers the next search to households already waiting, then processes new intentions in lead-traveler order. Events are in processing order, with sequence numbers continuing through warm-up. Flight minute fields describe schedule time within each UTC day. They do not order the ledger.

## Operating model

- DTW is the hub. Seattle, Minneapolis and New York JFK each have two daily return rotations into Detroit. Inbound arrival banks are at 14:10 and 17:10 UTC. Outbound departures follow 80 minutes later. Booking options include both banks and at most one connection. The model uses a fixed UTC schedule across clock changes.
- Six aircraft each serve their own spoke and bank. Minimum turns and transfers are 45 minutes. A crew takes one return rotation, subject to a 12-hour duty ceiling and 10 hours of rest. Each aircraft needs four additional hours of maintenance after 14 legs. Location, readiness and counters survive the checkpoint. There are no gate constraints or reserve crews.
- Each departure offers a managed allotment of max(2, ceil(18 × population / 10,000)) places. The P2 writer starts each shopping day with that future date’s remaining inventory after earlier confirmations. It reserves the party on all segments, authorizes, captures and posts one confirmed purchase. The provider always approves inside this simulation. No unresolved payment or hold remains at the daily boundary.
- In 18% of banks, a shared minor shock delays the bank by 10–24 minutes. The storm switch adds a shock on January 14, July 4, November 1 and December 23. It delays inbounds by 65 minutes and outbounds by at least 30 minutes. Both legs of the second MSP rotation cancel before boarding. Any affected itinerary is refunded in full. This version does not reroute cancellations or model mid-trip disruption. The independent P4 disruption fixture covers those cases.

## Population and choices

Households contain one or two people. A quarter of leads draw a companion when available. Home weights are DTW 40% and each spoke 20%. A household shares location, trips and disruption experience. Points are tracked per person. At home, the daily opportunity rates are 2.5% for the frequent quarter and 1.15% for others. Away, the rate is 9.5% and the next opportunity is a trip home. Households cannot start a new opportunity while they have outstanding work.

The rate multiplier depends on the intent date. It is 1.35 during June through August and 2.6 during November 21–29 and December 15–31. Work probability is 75% for frequent households and 15% otherwise. A work or return trip has 2–6 days of lead time. Other trips have 3–28 days. Non-return destinations are uniform among the three other stations. The two banks have equal prior preference. A connection costs 145% of the direct fare, rounded down to cents.

The search detail contains parallel score and weight arrays in this order.

| Index | Alternative | Score in tenths |
|---|---|---|
| 0, 1 | First or second feasible bank | Work 55 or personal 40, less fare in whole $10 units, elapsed time in whole 45-minute units, transfer penalty 4, off-preference penalty 9 for work or 4 otherwise, and 3 per disruption up to four. Add 1 per 250 points up to five. |
| 2 | Competitor | Work 37 or personal 31, less competing fare in whole $10 units. Outside fare runs from $145.00 to $344.99 per person. |
| 3 | Wait one day | 5 on the first search only |
| 4 | Give up | −8 for work, 0 otherwise |

Unavailable alternatives have null score and zero weight. To approximate softmax deterministically, assign the best score 1,000,000 and multiply by 904,837 / 1,000,000 for each tenth below it, flooring after each multiplication. Each selected alternative is the first cumulative weight greater than the saved integer draw. A traveler earns 100 points per boarded leg. A cancelled trip or a delay of at least 30 minutes adds one disruption to household history. These loyalty and disruption effects are hypotheses.

## Reproduction and joins

The random address combines the run seed, day key, lead ID and purpose-specific stream through a fixed SplitMix64 finalizer. Household draws use day key zero. Other draws use the opportunity's original day index plus 366. Bank shocks use their own stream. Tests pin independent reference vectors. Parallel workers only propose intentions and merge in household order. One writer checks current capacity after earlier choices.

Join commercial and travel events by opportunity. Its key is (intent day + 366) × 1,000,000 + lead traveler ID. Party IDs start at the lead and are consecutive. Sum units on board rows for segment passengers, on loyalty rows for points, and on departure rows for operated supply. Sum cents on book or refund once per party. The route is origin to destination on shopping rows and the individual flight market on operational rows. Flight keys are (service day + 366) × 100 + zero-based leg index. The purchase detail lists all keys. A missing booking for a January boarding may be a valid carry-in. Check the sale day before classifying an orphan.

Use `cargo test --locked -p meridian-world --test history` for the calendar, checkpoint, worker equality, refund, connection, capacity, peak demand and draw checks.
