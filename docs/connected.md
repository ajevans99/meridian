# Connected checkout at Detroit

Start a local Axum server with synthetic inventory, a private data directory and a file for diagnostic spans. Use a separate data directory for each independent authority. Run only on a local development host.

```sh
mkdir -p runs/connected
cargo run --locked -p meridian-runtime -- --data runs/connected/authority \
  --port 8080 --traces runs/connected/spans.jsonl --world docs/evidence/history.json
```

The server binds IPv4 loopback. In a second terminal, check availability and hold one seat on the fixed DTW–SEA departure.

```sh
base=http://127.0.0.1:8080/v2
auth='Authorization: Bearer demo-a'
curl -sS -H "$auth" "$base/feed/DTW-SEA"
curl -sS -H "$auth" -H 'Content-Type: application/json' -H 'Idempotency-Key: hold-1' \
  -d '{"version":2,"kind":"reserve","id":"hold-1","key":"DTW-SEA","seat":"12A","price_version":1,"cents":18000}' \
  "$base/commands"
```

Use the returned booking number. The first hold in a fresh directory has number 1. The authority gives the hold five minutes and reports Unix milliseconds. Save the checkout ID and body on the client before dispatch.

```sh
curl -sS -H "$auth" -H 'Content-Type: application/json' -H 'Idempotency-Key: buy-1' \
  -d '{"version":2,"kind":"checkout","id":"buy-1","booking":1}' "$base/commands"
curl -sS -H "$auth" "$base/commands/buy-1"
curl -sS -H "$auth" "$base/bookings/1"
```

The checkout receipt always describes the original decision. A successful submission can return PENDING_AUTH. Only a current booking with CONFIRMED establishes purchase success. After losing a reply, first look up the saved ID with the same caller. If the lookup is unknown, keep the intent and retry only the identical request. Never infer a failed charge from a timeout. The [Swift adapter](../clients/apple/Connected/README.md) demonstrates this across two process launches.

## Protocol and scope

The [archived design](../references/meridian-api.v0.1.yaml) supplied the quote checks, authority deadlines and caller isolation. The [v2 contract](../contracts/connected-v2.json) consolidates reserve, release and checkout under one command endpoint so lookup works before the caller has a server resource ID. V1 requests are incompatible. The body ID is required. The optional Idempotency-Key header must match it. Caller and ID identify the intent, and all typed fields including the operation must agree on reuse. Key order in JSON is immaterial.

| Result | Client action |
|---|---|
| 200 accepted | Store the decision, then read booking state. |
| 422 rejected | Display the durable business reason. Refresh inventory or fare before forming a new intent. |
| 400 invalid | Correct the schema, version or header before dispatch. |
| 401 or 403 | Reauthenticate or drop restricted state. |
| 404 unknown | No resource is visible to this caller. Verify the session and reconcile by original ID. |
| 409 conflict | Stop. A different request already owns the ID. |
| 503 overloaded | Admission refused. Respect Retry-After and reuse the original ID. |
| 503 unresolved or transport loss | The writer may still commit. Look up the original command first. |

Only accepted and business-rejected commands enter the intent log. The hot response window is 24 hours. Durable intent lookup, the original logical decision and the one-order-per-hold constraint survive cache expiry and process restart for the lifetime of this journal. A response to a retry can therefore describe a hold that has since expired.

The synthetic bearer **demo-a** can shop DTW–SEA and DTW–MSP. **demo-b** can shop DTW–SEA. Neither can view the other's bookings or receipts. **demo-ops** can read /metrics only. These public test identities provide no real identity assurance. Never expose the service to a public network. The [feed](search-index.md) serves indicative seat availability and one fixed USD fare per route. This first connected client handles one traveler on one departure. The existing itinerary engine continues to own multi-leg transitions. Production shopping, real payments, live identity and regional deployment are outside the demonstration.

## Reproduce acceptance

Run from the repository root with the pinned Rust toolchain, Python 3.11+ and Swift 6. The dev dependencies support example validation, WebSockets and PromQL checks. The Swift package is independent of the simulated Booking Lab. For a Rust-only process test omit the Swift commands and the --swift switch.

```sh
python3 -m pip install jsonschema 'websockets>=15' PyYAML promql-parser
python3 scripts/connected_contract.py
sh scripts/check.sh
cargo build --locked -p meridian-runtime
(cd clients/apple/Connected && swift test && swift build)
python3 scripts/connected.py --swift --ops
cargo test --locked -p meridian-runtime measure_index_swap_rss -- --ignored --nocapture
```

The contract check regenerates in memory and fails on drift. Use --generate only when intentionally updating the contract. The integration test starts multiple real servers on ephemeral loopback ports and uses temporary directories. Do not use the fault flags with retained data. Advancing authority time persists any resulting expiration.

### Evidence from Linux

* A server exit after syncing checkout and before applying or responding left the client with a saved intent. A fresh Swift process recovered the original checkout and observed booking 1 confirmed at revision 4. The provider interruption test independently lost the response after persisting authorization. After restart and duplicate callbacks, there was one capture record.
* The original checkout decision remained retrievable after a 25-hour clock advance with zero hot replays. A second writer failed to acquire the directory. An incomplete staging file was ignored. A corrupt committed record blocked startup.
* Concurrent callers reused one ID for the same seat. One received acceptance and the other SeatTaken. Both saw the same remaining seats. Resumption delivered two ordered changes. An older cursor and a different epoch each triggered replacement snapshots.
* A one-slot queue rejected excess load. A delayed commit exceeded the response deadline and was recovered by ID. A directory used as the trace destination caused dropped spans while checkout proceeded.
* The [atlas](atlas.md) links all five alerts to recovery steps. Its validator parsed 22 PromQL expressions against the live 37-series scrape. The Grafana dashboards are importable definitions. No Grafana deployment is required.

The [storage decision](decisions/0007-connected.md) explains restart boundaries, resource limits and follow-up work.
