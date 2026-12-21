# Connected system atlas · v1

This local example connects five alerts to a capability, its owner in code, a policy, a reproducible input and a recovery procedure. The [rules](../ops/alerts.yml) demonstrate warning thresholds for the synthetic host. Only the supplied annual run has a declared memory budget. Establish operational thresholds with measured loads.

## Observe a local run

```sh
mkdir -p runs/diagnostics
cargo run --locked -p meridian-runtime -- --data runs/authority --port 8080 \
  --traces runs/diagnostics/spans.jsonl --world docs/evidence/history.json
```

From a second terminal, request the same metrics that the local scraper reads.

```sh
curl -fsS -H 'Authorization: Bearer demo-ops' http://127.0.0.1:8080/metrics
prometheus --config.file=ops/prometheus.yml --web.listen-address=127.0.0.1:9090 \
  --storage.tsdb.path=runs/diagnostics/prometheus
```

Point a local Grafana Prometheus data source at http://127.0.0.1:9090, then import the four dashboard JSON files and choose that data source. Use loopback only. The bearer value is an example for the local mock. A five-second interval can miss short queue spikes. Rate panels need at least two scrapes. Idle means have no value.

| Dashboard | First question |
|---|---|
| [Customer experience](../ops/grafana/customer.json) | Do customers need more lookups to resolve an uncertain reply? |
| [Writer health](../ops/grafana/writer.json) | Is the queue growing with commit time or simply processing a burst? |
| [Payment exposure](../ops/grafana/payments.json) | Are committed effects waiting for dispatch, the provider or reconciliation? |
| [World performance](../ops/grafana/world.json) | How much wall time and peak memory did the supplied history require? |

Run `python3 ops/check.py` with PyYAML and promql-parser installed to verify the dashboard queries and alert links. To compare them to a live scrape, pipe the curl output above to `python3 ops/check.py --scrape`.

## Follow an operation

Use `trace` to join spans in the local JSONL file across stages. Each span records an opaque trace number, a stage from a fixed list, its Unix end time and elapsed microseconds. Calculate a start estimate by subtracting elapsed time from the end time. Concurrent operations may overlap. Inspect an individual trace with the following command, replacing 1 with an observed number.

```sh
jq -s 'map(select(.trace == 1)) | sort_by(.ended_unix_us)' runs/diagnostics/spans.jsonl
```

The client stage measures preparation through dispatch using the optional X-Meridian-Prepare-Us header. Swift starts this timer before writing a new intent. The server records the duration on receipt and ignores values over 30 seconds. A client can misreport this diagnostic. Time to rendered feedback still needs device instrumentation. Diagnostic traces omit command bodies, booking references, credentials, passenger fields and flight identifiers. Keep traces local and rotate or delete them after investigation. The outbox keeps the originating trace through restart. Each lookup gets its own trace. A zero trace denotes internal maintenance. Use the authority journal to settle disputed results.

The [exporter](../crates/runtime/src/telemetry.rs) records in-process counts and durations even when tracing is disabled. Two counters per stage, six gauges and three exporter counters limit each process to 37 time series. The optional local file sink tries every span through a 256-entry buffer. Overload, write failure or a disconnected receiver costs a span. Process shutdown can lose queued spans. Export wall time includes failed writes. It excludes queue wait. Prometheus counters reset on restart. The World gauges show a supplied history measurement, not a live simulator. Zero wall time indicates no usable sample.

## CheckoutUnresolved

**Capability and owner** · Resolve a lost checkout reply in the [connected runtime](../crates/runtime/src/main.rs).

**Policy and fixture** · The [v2 contract](../contracts/connected-v2.json) scopes a command to its caller. Submit the reserve and checkout examples in a fresh directory. Drop the checkout response after admission. A client-only disconnect can be invisible to the server, so check lookup activity even if no warning fired.

**Recovery** · Look up the original command ID as the same caller. Read the returned booking to get its current state. A pending capture still needs reconciliation. Reuse the original ID and body only when the authority permits retry. Stop on a conflicting body. Never substitute a fresh purchase to clear an unknown outcome.

## WriterOverload

**Capability and owner** · Protect the [single writer](../crates/runtime/src/main.rs) during a burst.

**Policy and fixture** · Finite admission protects committed work. In a throwaway host, issue the [reserve example](../contracts/connected-v2.json) concurrently with distinct intent IDs. Separate retryable overload from durable seat conflicts.

**Recovery** · Slow callers with bounded backoff. Compare queue depth, wait, commit duration and storage health. For uncertain admissions use the original command lookup before retrying. Verify the queue drains. Keep one owner for each journal.

## PendingEffects

**Capability and owner** · Settle payments using the [booking authority](../crates/airline/src/booking.rs) and [fake processor](../crates/runtime/src/store.rs).

**Policy and fixture** · Each action has a stable provider key. Use the [checkout example](../contracts/connected-v2.json) after reserving. Stop after a durable checkout and restart against the same data. A positive backlog for two minutes triggers this warning even if individual actions turn over.

**Recovery** · Compare pending value, provider activity and callback rate. Preserve both stores. Resume dispatch with the existing key and reconcile through the writer. Verify one terminal result and a declining pending count. Escalate conflicting receipts and suspend the affected path.

## TraceLoss

**Capability and owner** · Diagnose local export in the [telemetry worker](../crates/runtime/src/telemetry.rs).

**Policy and fixture** · Export cannot delay a booking. Use a directory as the trace file or run `cargo test --locked -p meridian-runtime telemetry` to exercise an inaccessible path and a stalled sink.

**Recovery** · Check disk, path permissions and exporter wall time. Restore a writable file path and compare the exported and dropped counter rates. Counts should remain available throughout. Do not reissue business commands to reconstruct a missing trace.

## WorldMemoryBudget

**Capability and owner** · Keep [World replay](../scripts/history.py) within the example host budget.

**Policy and fixture** · Compare the [annual evidence](evidence/history.json) peak RSS against 512 MiB. For an alert drill, set measurements.annual.peak_rss_bytes above 536870912 in a temporary copy and start the host with that copy. Leave published evidence intact.

**Recovery** · Confirm the measured profile and memory ceiling, then repeat a smaller stage using the [history guide](history-data.md). Recalculate memory, storage and recovery headroom before promoting a larger run. Load the new verified evidence to refresh the displayed gauges.
