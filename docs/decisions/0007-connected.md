# 0007 · One connected writer with local recovery

The connected host owns one instance of the existing airline Writer. An exclusive file lock protects the authority directory. The Tokio runtime handles transport. A dedicated thread takes requests from a bounded channel in order, advances authority time and rechecks claims. Independent projection readers hold immutable snapshots. They have no command path to the provider. The server does not depend on World.

Use a 4 KiB body limit, 128 concurrent HTTP requests, 64 active streams, 64 queued messages by default and a one-shot reply per admitted request. A two-second response timeout leaves admitted work intact. The outer five-second deadline includes body extraction. Expiry uses a periodic wake and an additional check before every authoritative request. Time never goes backwards past the latest logged event.

## Commit and recovery

1. Record the sequence, authority time, version, input, caller identity and command where applicable. Include an opaque diagnostic trace for outbox correlation. Stage the checksummed record on the same filesystem, sync it, rename it to the next revision and sync the directory. A write error stops the authority.
2. Apply the committed event synchronously and reconstruct the response, hold ownership and pending effects through the same transitions used during recovery. Update the indicative view before replying. An exit between commit and reply can leave a durable intent without a visible result on the client.
3. On startup, replay contiguous committed records in order before admitting clients. Reject invalid checksums, gaps and unsupported versions. Ignore staging files. Rebuild receipts and pending effects, expire overdue holds and start a new feed epoch.
4. A separate worker receives committed effects over an eight-slot queue. The synthetic provider persists results keyed by booking number and effect kind. It returns the same result on retry. Its callbacks enter the writer queue. A duplicate terminal callback leaves the decision intact. An inaccessible provider produces Unknown and keeps the obligation pending. Process loss clears only the in-flight dispatch set.

The test assumes a local filesystem with advisory locks, atomic rename and directory sync. Keep the directory and its provider files together. Checksums detect accidental corruption. They cannot detect removal of the final record. Never edit the journal or run different authorities against copies of it. Version any change to the fixture catalogue, journal or transition semantics that would alter replay, then migrate or reject earlier records.

There is no compaction, disaster recovery, replication or external payment processor. Replay and in-memory intent retention grow with the journal. Several projections scan all bookings. Measure those costs in P8 before choosing indexes, checkpoint intervals, admission budgets or a quorum protocol.
