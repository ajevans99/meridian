# Availability projections for Detroit

P7 exposes indicative seats and a fixed fare for two direct resources, `DTW-SEA` and `DTW-MSP`. The writer validates each reservation against its current state, including the quoted version, amount and seat. Another shopper can take a seat after a search.

## Follow a resource

1. Authenticate with a synthetic bearer on each request and each WebSocket upgrade. Fetch `GET /v2/feed/DTW-SEA` or open `/v2/stream/DTW-SEA`. Each connection binds one resource. Discard cached data on revoked access or a change of identity.
2. The initial snapshot includes the resource key, epoch, revision, prices in USD cents, and an array of available seats. The schema 1 manifest names the latest committed revision for this resource (`watermark`), the oldest retained predecessor (`floor`), and the number of available seats. Snapshot and manifest refer to one immutable view.
3. Save the view and cursor together. Resume with both query parameters, for example `?epoch=12&after=7`. The first response always arrives, even if the client is current. A delta contains an ordered array of zero to eight changes. Each change replaces the seat list for this single resource. Unrelated activity can skip revision numbers. For example, revision 7 can lead to 11 and then 14. Match each change's `base` to the applied revision before advancing. Verify the final revision against the manifest.
4. Ignore duplicate revisions in the same epoch. On a gap, fetch a fresh snapshot without a cursor. Replace the entire view for any snapshot response. The server automatically returns a snapshot if a cursor is absent (`initial`), belongs to an old epoch (`epoch`), exceeds the local watermark (`ahead`) or cannot be resumed from the retained history (`gap`). Revisions alone cannot disambiguate restarts.

## Delivery limits

The [binary stream](../contracts/availability.proto) wraps the same JSON payload as HTTP. Decode one Protobuf envelope per binary message. Validate version 2, resource and epoch. For a delta, verify the envelope's base and final revision before committing the batch. Snapshots have base zero. Preserve unsigned 64-bit integers losslessly, including inside the JSON payload. JavaScript clients need a lossless integer parser for values beyond their safe integer range.

The stream checks for a changed revision every 100 ms. A subscriber has at most one application write in flight. A blocked send gets two seconds before disconnection. Reconnect with the last applied cursor. There is no private queue to accumulate missed changes. The feed retains at most eight changes per resource and shares immutable seat lists. A reader pins an index entry briefly under a shared lock and serializes outside it. No network write holds the lock. Incoming application messages end the stream.

## Swap measurement

Run this test alone on Linux to isolate the test process high-water mark.

```sh
cargo test --locked -p meridian-runtime measure_index_swap_rss -- --ignored --nocapture
```

The debug test filled both routes with 180 synthetic seat labels and eight changes per route. It pinned both old views while replacing the index entries 10,000 times. Linux reported the following process memory in one development run.

| Stage | Resident KiB | Peak KiB |
|---|---:|---:|
| Start | 2,212 | 2,212 |
| Warm, old views pinned | 2,736 | 2,736 |
| After swaps | 2,916 | 2,916 |

The high-water mark rose 180 KiB after warm-up. These figures include allocator and test overhead. They exclude server traffic, booking state, network buffers and production timetable data. Repeat on the intended workload before sizing replicas.

## When to separate search

Today the writer and read projection share a host. The two-route fixture has no measured need for another deployment. If search traffic degrades writer admission or requires regional reads, move the projection behind a read-only process. Bootstrap each key from a manifest and snapshot, apply committed changes after that watermark, and resnapshot on discontinuity. Gate readiness on catch-up. Route all reservations and reconciliation back to the authority. A reader can serve indicative inventory but has no mutation rights.
