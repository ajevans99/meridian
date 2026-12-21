# 0002 · Itinerary authority and recoverable effects

Accepted for P2. Keep Seat 12A as the versioned P1 replay fixture. New scenarios use the synchronous itinerary writer in meridian-airline. World supplies an explicit network, synthetic identities, time and provider outcomes. Only the CLI opens files.

## Commit one itinerary

The reserve intent key becomes the booking ID. A command key identifies the input independently of delivery time. Reuse returns the original decision or rejects a changed payload. New commands advance virtual time and expire unconsumed holds before evaluation, including at the deadline. A rejection can therefore coincide with an independent expiry.

An approved sequence of dated operations and cabins identifies a fare. Validate the entire proposed itinerary, current fare and assignments before installing one booking. Derive resource usage from live bookings. This costs a scan but avoids partial counter updates. A confirmed replacement excludes only its own existing claims during validation and must preserve the party, endpoints and amount. A layout change stops sales and removes obsolete assignments. Every affected live traveler remains on the assistance list until resolved, even if some could fit. Deficit counts only the shortfall. P2 supports manual, same-price alternate journeys. Automatic reseating, reopening sales and disruption policy belong to the network simulation.

## Recover an effect

The pending action and hold phase on each booking form a recoverable outbox. Stable keys pair the order with authorize, capture or void. A pending capture retains capacity through review. A late authorization triggers a void. Contradictory terminal callbacks enter the conflict set. Each successful capture exposes one confirmation keyed by order with its synthetic payment reference.

The CLI holds an exclusive file lock. A versioned, sequenced, hash-linked newline record is synced before in-memory application or acknowledgement. The input reconstructs the receipt and intent. Reopening replays complete records, truncates an unterminated tail and rejects an invalid complete record. An append failure requires reopening. Change the journal version whenever the fixture, framing or transition semantics would change replay.

The fake bank and writer share the local file with separate records and separate state. A bank record can survive without an airline callback. The worker queries by stable key before dispatch and reconciles the original result. Historical reconstruction performs no external I/O beyond journal access. The chain detects accidental edits but cannot detect deletion of a complete suffix without an independent head. No production durability, tamper resistance or distributed payment guarantees are assumed.
