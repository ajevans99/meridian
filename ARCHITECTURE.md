# Meridian | Architecture

**Design 2.0 · 21 December 2026 · Fictional airline · Proposed architecture**  
Companion to [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md). This document supersedes the earlier Java and database-led reservation proposal. The [Booking Lab](https://meridian-booking-lab-405.ajevans.chatgpt.site) is a working JavaScript illustration. The Rust platform, its performance and the historical dataset remain to be built.

## 01. Start with one seat

**First deliverable.** A deterministic Rust program runs a fictional flight in Meridian World. Maya selects 12A, the bank takes too long, Leo books the seat, and Maya’s late authorization is voided. Rewind to the hold decision, change five minutes to seven, and show exactly why the outcome reverses. Execute the same business rules in a browser and later inside a native iOS app.

This tests the project’s hardest promises in minutes. Inventory stays consistent, the passenger sees the right state, a crash can be recovered, and a nontechnical colleague can explain the result. The first release runs locally with synthetic inputs and a simulated bank.

### Decisions to carry forward

| Decision | Practical consequence |
|---|---|
| World and the application core first | One Cargo workspace, one process, one virtual clock and a CLI. Build each subsequent feature against a runnable scenario. |
| Rust for business logic and services | SwiftUI with TCA and strict TypeScript reducers own platform presentation. Only a server or an isolated World instance commits inventory. |
| One logical inventory writer first | One command can allocate an entire itinerary. Replicate for durability later. Require measured evidence before partitioning writes. |
| Observability from the first command | Record ordered decisions and effects, checkpoint state and publish readable explanations. Measure performance separately from simulated time. |
| A simulated year as a product | Release a versioned, reproducible dataset with known limits. Retain unsuccessful journeys and abandoned searches alongside sales. |
| Explorer and Experiments | Staff can replay a story, inspect its evidence and branch a policy without affecting the baseline. |

### What counts as success

An engineer reproduces a disagreement from a run ID. A designer opens the exact same screen state on two platforms. An agent explains why a hold expired. An analyst can change a rule and quantify which travelers benefited or lost out. Each answer can be traced back to a versioned input and a specific decision.

## 02. Ownership and execution

**A simulation runs the airline through the same commands a passenger can issue.** World supplies external conditions and modeled behavior. The airline owns operational decisions. The shared client core owns the traveler’s experience of those decisions.

```mermaid
flowchart TD
    W["World · people, airports, clock"] -->|actions| C["Shared application core"]
    U["SwiftUI or web"] -->|actions| C
    C -->|commands| A["Airline authority"]
    W -->|operations| A
    A -->|results and revisions| C
    A -->|effects| H["Isolated or connected runtime"]
    H -->|recorded outcomes| A
    A -->|committed events| J["Journal and projections"]
    J --> X["Explorer and analysis"]
```

### Three ways to run the same code

| Host | Owns | Boundary |
|---|---|---|
| World | Virtual clock, agents, simulated providers, airline and client instances | In-memory calls. Separate reality per run. A full booking trace uses the actual shared reducers. |
| Connected airline | Admission, authoritative sequencing, persistence, effect dispatch | Mobile and web send authenticated requests. Only committed decisions become visible as authoritative. |
| Explorer | A selected timeline, presentation, comparisons and explanations | Small synthetic runs use a separate browser build. Large runs execute in isolated workers. Historical replay has no external effects. |

### Non-negotiable boundaries

A policy proposes. The authority validates and commits. Search views may lag. They cannot allocate capacity. A replicated client can predict a selection but cannot confirm a purchase. Analytics, support tooling and models cannot write operational tables.

Use one local application first. Separate search, booking, gateway and workers only when latency, availability or workload isolation justifies deployment boundaries. An operations database such as Spanner may later serve projections or unrelated records. It must never authorize a competing sale.

## 03. Rust workspace and boundaries

Begin with five packages. Keep the deterministic crates usable from a test, a single process and a browser. Split submodules into packages only when a boundary is useful for dependency control, separate targets or build cost.

| Initial package | Responsibility | Permitted Meridian dependencies |
|---|---|---|
| `meridian-domain` | Typed IDs, money, time, shared rules, versioned public actions, responses and errors | None |
| `meridian-core` | Portable application reducer, confirmed state, pending intents, prediction and recovery descriptions | domain |
| `meridian-airline` | Inventory, offers, booking, orders, effects, policy validation and deduplication | domain |
| `meridian-world` | Virtual time, scenarios, scheduler, external actors, checkpoints and replay driver | domain, core, airline |
| `meridian-cli` | Files, arguments, diagnostics, reports and process exit status | world and public types as needed |

### When capabilities arrive

Add `bindings/apple` for UniFFI and `bindings/web` for wasm-bindgen. Passenger binaries import core and public domain types only. A separate `bindings/lab` may bundle World and a synthetic airline. Keep proprietary data, privileged policies, source journals and credentials out of distributed clients. Extract search, protocol, policy, storage and runtime crates as their owners appear.

### Engineering conventions

- Use a pinned stable Rust toolchain, a committed workspace lockfile, workspace dependencies and inherited lints. Enforce the dependency graph via Cargo metadata. Deny unsafe code in deterministic first-party packages. Isolate any necessary generated FFI glue.
- Prefer private fields, validated constructors, exhaustive enums, explicit units, small public APIs and typed errors. Use traits for replaceable policies and external adapters. Keep data structures concrete until substitution is useful.
- Use ordinary synchronous functions in the core. Put async I/O, clocks, entropy, logging exporters and process configuration in hosts. Keep CPU work off asynchronous executor threads. Bound mailboxes and propagate backpressure.
- Model money as checked integer minor units with currency. Avoid floating-point branching in authoritative transitions. Pin time-zone rules, calendar, rounding and encoding versions. Never derive execution order from hash iteration or thread completion.
- Record significant trade-offs in `docs/decisions/`. Add an invariant test whenever a decision is machine-checkable. The [rust-analyzer architecture guide](https://rust-analyzer.github.io/book/contributing/architecture.html) is a useful precedent.

## 04. Deterministic execution

**Replay agreement means identical semantic state, ordered business events and effect descriptions for the same inputs and compatible engine.** Trace IDs, wall-clock timings and host paths stay outside that equality.

### The transition contract

```rust
// Interface sketch. Each accepted input produces one ordered result.
fn apply(state: &mut Airline, input: Envelope<Command>) -> Outcome;
fn reduce(state: &mut Session, action: Action) -> Vec<Effect>;
fn advance(world: &mut World) -> Option<Step>;
```

An envelope carries schema version, stable ID, actor, authority time, sequence, causation and payload. A result includes a typed decision or rejection, changed resource revisions, events and effect intents. Validation plans all mutations before applying any. A rejected request may record a receipt but never partly change inventory.

### Time and ordering

1. Store absolute UTC instants as integer ticks with a declared unit. Display in local zones. World advances directly to the next event. A network host assigns nondecreasing authority time before committing the ordered command. Record the assigned time for replay.
2. Order root triggers by `(tick, priority, sequence)`. Each trigger starts a causal batch in round zero. Lower priority numbers run first. Use 0 for due deadlines, 1 for provider results, 2 for customer actions and 3 for observations. Assign insertion sequences in stable input order. Log a separate monotonic step index for actual execution order.
3. Schedule same-tick children in the next round of their root batch, sorted by priority and sequence. Drain that batch before the next root, even at the same tick. Persist remaining roots at each boundary. Do not schedule into the past. Detect runaway zero-time loops with a configured round limit and a diagnostic. An effect result must reference the effect that caused it.
4. Enforce `now < expires_at` on every use, even when timer delivery lags. Resolve due holds before allocating contested capacity. An expiry at exactly the authorization timestamp wins. Stale timers carry an expected generation and cannot release new claims.

### Stable randomness and parallelism

Key independent, versioned streams by run seed, process, entity, stable opportunity and draw purpose. Persist positions or use indexed draws. Reuse shock keys for paired branches. Publish reference vectors. Merge parallel work by stable keys. Pin numeric libraries or quantize model outputs and record the normalized inputs consumed by business rules.

## 05. Inventory and multi-flight transactions

A schedule describes a recurring service. A dated operating leg identifies one departure, independent of marketing flight numbers. An itinerary joins legs. A fare product describes eligibility and conditions. An offer quotes a party. A hold temporarily reserves capacity. An order records the purchase. A ticket is a separate future fulfillment record.

| Resource | Invariant |
|---|---|
| Leg and cabin | In normal operation, held plus committed units never exceed the approved sell limit. Initially that limit equals sellable physical capacity. Count pending capture as committed. |
| Journey controls | Validate origin, destination, entire path, fare version, party and applicable restrictions. Inventory for DTW–SEA may be available only in a qualifying connection to Tokyo. |
| Seat claim | One live claim per leg, layout and seat, and at most one per traveler per leg. A passenger can travel without a preassignment. |
| Price | Recheck the quote before holding. Lock its total through the deadline. Require consent to a changed amount. |
| Command | Repeated delivery of one logical intent returns one decision. Conflicting reuse cannot mutate the booking. |

### A connecting trip in one command

Two travelers request DTW–SEA–HND. There are seven free units on the first leg and two on the second. They request 12A and 12B on the first leg only. Normalize quantities by resource, reject duplicate or invalid selections, and check every leg and restriction against one state version. Build a complete, validated change set.

On success the writer leaves five and zero free units, assigns both requested seats and emits one itinerary result. With only one unit on the second leg, decline the whole request. Leave all seven on the first leg and both seats untouched. The same rule applies to atomic reaccommodation, accounting for claims retained on unchanged legs.

### Capacity changes under disruption

A smaller replacement aircraft can leave more promises than usable seats. Pause sales, invalidate obsolete seat maps, expose a measured deficit, preserve obligations and initiate reseating or rebooking. Never silently erase orders. Future authorized overbooking requires a separate policy, hard caps and reporting on denied boarding. Measure unexpected deficits separately from approved sale limits.

## 06. Checkout and effect recovery

The writer owns inventory, active seat claims, the commercial order state, decision receipts and the intent to call an external provider. Record these together. A worker performs each external action outside the transition and submits the outcome as a new command. Start with a fake provider that records calls and supports deterministic failures.

| Input | Durable result | Inventory and recovery |
|---|---|---|
| Hold granted | HELD | Reserve the whole party. Set one immutable expiry. Voluntary release is allowed before checkout. |
| Checkout accepted | AUTHORIZING and PENDING_AUTH | Create one order per hold. Persist an authorization request. The timer keeps running. |
| Authorization wins | CONSUMED and PENDING_CAPTURE | Move held to committed once. Queue capture. Expiry is now harmless. |
| Timeout of an unconsumed hold | EXPIRED, linked order CANCELLED | Release capacity and seats once. Reconcile outstanding authorizations and void any late approval. |
| Authorization declined | RELEASED and CANCELLED | Free all claims once. |
| Capture succeeds | CONFIRMED | Record payment reference and emit one logical confirmation. Fulfillment is a later step. |
| Capture definitively fails | CANCELLED | Compensate committed inventory and seat claims once. Void remaining authorization if applicable. |
| Outcome uncertain | PAYMENT_REVIEW with pending action and prior phase | An uncertain authorization still faces expiry. An uncertain capture retains committed inventory. Query the provider before retrying. |

### Lost replies and duplicate callbacks

Use a stable provider key per order and action, a unique provider event receipt, and legal transition guards. A repeated event cannot charge twice or resurrect a cancelled order. A conflicting terminal report goes to reconciliation. Alert when review age or outstanding exposure exceeds configured limits.

A local commit creates effect intents in an outbox. Dispatch can repeat. Recovery checks the last durable outcome and outstanding action. Historical replay only compares intents. Simulated execution routes effects exclusively to a sandboxed provider. Outside the mock, irreversible effects require a provider-specific reconciliation contract.


## 07. Journals, checkpoints and forks

A snapshot alone loses intent. An event log alone may omit decision context. Keep the following records distinct and link them by run, sequence, command, decision and trace identifiers.

| Record | Minimum content | Purpose |
|---|---|---|
| Operational journal | Sequenced command or external input, effective time, version, decision receipt, emitted facts and effect IDs | Reconstruct authoritative state and reconcile external work. |
| Decision journal | Point-in-time candidate set or reproducible reference, exclusions, policy and model versions, inputs, chosen result, score components and reason codes | Explain the decision and allow comparison. Record omitted evidence explicitly. |
| Client journal | Semantic actions, effect requests and results, revisions, pre/post digests | Recreate UI transitions and diagnose interrupted workflows. |
| Telemetry | Timings, counts, trace links, failures, profiles | Diagnose the running host. Sampling and retention are independent from required evidence. |

### What survives a restart

Write an immutable checkpoint at a committed sequence. Include the state of the airline, clients, population, simulated bank, due timers, pending queue in canonical order, next sequence and ID counters, dedupe receipts, outbox, revisions, random-stream positions, configuration, simulation clock and last applied journal offset. A connected host stores only the subset it owns.

Publish a manifest last with schema versions, engine revision, policy bundle, input checksums, seed, deterministic codec, digest and parent lineage. Atomically commit related local records or use a flushed append-only log and validated high-water mark. On failure, ignore a torn final record, reject interior corruption and fall back only to verified checkpoints with complete tails. Never skip an unknown record silently.

### Four operations, four different permissions

- **Restore** loads a verified snapshot, migrates supported schemas and reads the committed tail once. Reject an incompatible build or missing dependency with a precise diagnostic.
- **Replay** applies recorded inputs in isolation. Compare outcomes and effect intents, report the first divergent sequence and suppress dispatch. Feed recorded external results once.
- **Resume** reconciles unresolved commands with their authority and starts only permitted work. Do not schedule a recorded result a second time.
- **Fork** creates a child manifest from before a changed decision. Keep immutable inputs and unrelated external shocks. Discard and regenerate downstream decisions and effects. Never overwrite a parent.

## 08. Meridian World

**Generate history by operating a fictional airline.** World creates the conditions under which the airline acts. A schedule is the starting supply. Actual bookings, loads, delays, loyalty balances and complaints emerge from the run.

### Entities with memory

| Model | State and events |
|---|---|
| People and households | Synthetic home region, travel occasions, party constraints, budget, schedule flexibility, loyalty, experience, upcoming trips and prior results. Store identity separately from hot simulation fields. |
| Markets | Origin and destination intent by day, purpose, holiday, competing offers and demand shocks. Simulate unserved demand, repeated searches, outside purchases and waiting. |
| Network | Airport time zones and minimum connections, seasonal schedules, rotations, turnarounds, aircraft layouts, capacity and initial positions. Maintain one location or in-flight status per aircraft. |
| Operations | Weather and airport restrictions, gate constraints, aircraft faults, crew availability, delays, missed connections, cancellations, recovery, baggage and service costs. Start with explicit simplified rules. |
| Commercial | Published fares, booking curves, inventory controls, exchanges, ancillary choices, simulated payments, loyalty ledger, upgrades and retention hypotheses. |

### A day in the simulator

An agent receives a travel opportunity and generates a party search. The airline quotes feasible choices. The agent evaluates those plus wait, competing carrier and no trip. A successful purchase creates an obligation to transport. On travel day, the operating schedule, aircraft and passenger state determine boarding and connections. A delay can propagate through the aircraft rotation, reduce available alternatives and change a later shopper’s choices.

Model a shared cause once. If weather reduces throughput, propagate queues and missed turns. Adding the complete historical delay again would double count the same shock. Store scheduled time, forecast known time, actual time and reason separately.

### Fidelity levels

Use direct Rust calls for year-long runs and instantiate full client sessions when interacting or testing recovery. Use aggregate models for rapid exploration only after comparison with a detailed run. Exercise the real transport and databases in a smaller independent load test. Label the fidelity of every result. Do not allocate a socket, thread or continuously ticking task per passenger.

## 09. Reference data and calibration

Use public aggregate or operational records to parameterize a fictional network. Pin each release by source, retrieval date, vintage, geography, terms, checksum and transformation revision. Store raw, cleaned and derived files separately. Include a tiny synthetic substitute for every CI test.

| Source | Useful signal | Limit or control |
|---|---|---|
| [BTS flight performance](https://www.transtats.bts.gov/Fields.asp?gnoyr_VQ=FGJ) | Domestic schedules, tail rotations, taxi times, cancellations, diversions, arrival and departure delays | Map operating carrier and stable airport IDs. Convert local service dates carefully across midnight and daylight changes. |
| [BTS T-100](https://transtats.bts.gov/DL_SelectFields.aspx?QO_fu146_anzr=Nv4+Pn44vr45&gnoyr_VQ=FIM) | Departures performed, seats and passengers by segment | Separate segment boardings from itinerary sales. Derive occupancy using the correct denominator. |
| [BTS origin and destination survey](https://www.bts.gov/topics/airlines-and-airports/origin-and-destination-survey-data) | Purchased journey mix, fares and connections. In 2024 DB1B sampled 10% quarterly. | No rejected offers or reliable individual willingness to pay. Respect survey weights and the later collection change. |
| [NOAA hourly observations](https://www.ncei.noaa.gov/products/global-historical-climatology-network-hourly) | Wind, visibility, precipitation and related shocks | Version station-to-airport mapping, units, missingness and time of availability. Future observations cannot become forecasts. |
| [US Census population estimates](https://www.census.gov/data/datasets/time-series/demo/popest/2020s-counties-total.html) | Regional weights for synthetic origins | Population is one signal for demand. Document catchment choices, overlaps and vintage. |

### Calibration protocol

Use earlier comparable periods and training markets to fit assumptions. Reserve later periods and unseen markets before fitting. State when full-year 2024 data informs a reconstruction, and never describe those same cells as out-of-sample evidence. International markets start as separately labeled synthetic assumptions.

Quarantine malformed rows and log counts, unit changes, stale keys, station coverage and unexpected duplicates. Track passenger, journey, coupon, boarding and search definitions independently. Publish both the input coverage and error distributions by market and season. A national average can hide a broken hub.

Keep source files out of Git. No personal records are necessary. Rebuild each dataset from its manifest or explicitly mark the unavailable input and run the fixture mode.

## 10. Passenger behavior and a full year

**Model travel intentions before purchases.** A household may visit relatives twice a year, travel on fixed school dates and prefer sitting together. A business trip can give the same traveler a different budget and time sensitivity. Retain individual memory across trips.

### Start with a transparent choice model

Sample origin, destination, purpose, party, desired arrival, earliest purchase and lead time from versioned distributions. Group correlated traits. Score each available alternative using generalized cost, journey duration, transfers, convenience, disruption history and loyalty benefit. Give waiting, a competitor and no purchase explicit scores. Set weights to `exp(U_i - max U)`, normalize and draw once in a stable order. Pin the math implementation and record quantized outcomes.

Record the candidates considered, outside option, feature units, saved or reproducible probabilities and random draw. Persist future searches caused by waiting. Avoid charging for sold-out offers. Test substitution and sensitivity to unobserved demand. Treat loyalty and retention effects as hypotheses. [MIT research on aviation simulation](https://dspace.mit.edu/entities/publication/db824909-798a-47f9-92cd-2f0720656bae) provides a starting point. Optional AI-generated scenarios belong in reviewed offline fixtures.

### Build the first history

1. Initialize aircraft, maintenance and simplified crew state, active bookings, balances and seasonality. Warm up through 2023 or initialize from an equivalent validated checkpoint. Check outstanding holds, future bookings and loyalty distributions at the boundary.
2. Capture the full state at 2024-01-01 00:00 UTC. Simulate through the exclusive 2025-01-01 UTC boundary, including leap day. Count by defined departure or booking cohorts. Preserve carry-in and carry-out trips. Allow a labeled resolution window for unfinished cases.
3. Validate representative weeks, a month, a network quarter and the full year. Compare route volumes, fare quantiles, connection rates, booking curves, cancellations, delay tails, loads and repeat behavior. Mark unsupported metrics as synthetic.
4. Publish a baseline manifest with quality checks, uncertainties, anomalies, costs and permitted experiments. Use a separate future interval or held-out weeks to evaluate new policies.

### Storage shape

Stream append-only facts to partitioned Parquet by dataset, run, UTC date and event family. Keep stable keys and explicit links from itinerary to segment, decision and source record. Use Arrow batches and DataFusion for local analysis. Compact small files, monitor bytes per family and use immutable parent references for branches.

## 11. Policy experiments

Separate pricing, journey controls, loyalty ranking and recovery proposals behind narrow versioned Rust interfaces. Each receives a point-in-time context with candidates, constraints, forecast snapshot and policy parameters. It returns a proposal with a structured explanation. Only the airline authority can commit it.

| Mode | Hold fixed | Interpretation |
|---|---|---|
| Replay | Same inputs, decision rules and build | Detect discrepancies and explain what happened. |
| Fixed-set counterfactual | Eligible candidate pool and known state at one decision | Identify a changed ranking or allocation. Do not infer later customer reactions. |
| Behavioral simulation | Starting checkpoint, external shocks, paired latent preferences and opportunity streams | Recompute choices, inventory and feedback. Results depend on the model. |
| Shadow evaluation | Information available to the live policy at decision time | Compare proposals, cost and constraint violations without affecting customers. |

### Three reference studies

- **Detroit storm.** Compare greedy earliest arrival with a network assignment strategy. Enforce feasible connections, capacity and party protections. Report delay percentiles, passengers stranded over 24 hours, overnight stays, household splits, cost and cohort effects. Inspect displaced travelers, too.
- **Pricing.** Change protection of late-demand seats. Recompute purchases, later opportunities and competitor substitution. Compare revenue per available seat mile, yield, conversions, load and spill. A $300 sale cannot simply be revalued at $375.
- **Loyalty.** Re-rank an identical upgrade pool using tenure, spend and recent activity. Count changed awards and distribution of benefits. Treat later churn and repeat spending as separate modeled outcomes.

### Evidence required to recommend a change

Predefine the population, hypothesis, primary metric, guardrails, unit of replication, budget and stopping rule. Use paired seeds and compare within replications. Report sample counts, uncertainty across independent runs, sensitivity to behavior assumptions and held-out performance. Show absolute effects and who lost out. Common weather can correlate many passengers. Avoid treating each ticket as an independent experiment.

A branch must recreate its parent when no parameters change. Test future-data exclusion by mutating future inputs and checking the earlier timeline. Distinguish simulator evidence from causal evidence about real travelers. A rollout decision would require separate evaluation and authorization.

## 12. One portable application core

A user action enters a synchronous Rust reducer. It updates recoverable session state and describes effects. The host persists durable changes, runs permitted effects and returns typed results as actions. Swift and TypeScript reducers translate between that protocol and platform-specific interaction.

### State ownership

| Layer | Owns | Must preserve |
|---|---|---|
| Server | Current inventory, seat claims, price guarantee, order and payment truth | One sequenced decision per intent and a recoverable receipt |
| Rust application core | Confirmed snapshot, pending commands, predicted view, logical route, flow stage, drafts, effect ledger and revision vector | Reapply pending actions against confirmed state. Invalidate impossible predictions with an explanation. |
| iOS · SwiftUI and TCA | Screen composition, native navigation, sheets, focus, scroll, accessibility, device integrations | Translate semantic actions. Present each known state. Save platform restoration fields separately. |
| Web · strict TypeScript | Readonly view union, pure reducer, effect interpreter, routing and browser integration | Reject malformed payloads. Exhaustively handle all generated variants and actions. Keep the renderer replaceable. |

### Platform interfaces

Compile Rust for [iOS and simulator](https://doc.rust-lang.org/rustc/platform-support/apple-ios.html). Expose coarse-grained operations through [UniFFI](https://mozilla.github.io/uniffi-rs/latest/), wrap the resulting library in an XCFramework and Swift package, and use [TCA](https://github.com/pointfreeco/swift-composable-architecture) to route effects. Keep heavy execution off the main actor. Test both device and simulator builds.

Compile the portable core for [browser WASM](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html) and expose it with [wasm-bindgen](https://wasm-bindgen.github.io/wasm-bindgen/). Use a worker for heavy computations. Use explicit ownership, error and cancellation semantics. Batch queries and snapshots. Encode large IDs and revisions losslessly across JavaScript. Keep runtime handles outside persisted state.

### Example

Tapping 12A creates a pending intent and immediate local feedback. On server rejection, remove the rejected intent, apply the authoritative revision, replay still-valid pending selections and explain the loss. Never show payment success based solely on a prediction. macOS, Android and a CLI can later use the same boundary.

## 13. Exhaustiveness, restoration and resume

Generate a versioned manifest of public states, actions, errors and effects from a single source in Rust. Generate closed Swift application enums and TypeScript discriminated unions. Protocol decoding remains a separate boundary. An old application receives a safe unsupported-version experience if it cannot understand a wire state.

### What CI must prove

- Regeneration produces no uncommitted drift. Required Swift switches cover every known case. Forbid blanket defaults on generated domain enums. Use strict TypeScript and [never checks](https://www.typescriptlang.org/docs/handbook/2/narrowing.html) with runtime input validation.
- Check every state and action category against a transition matrix. For unsupported pairs, require explicit rejection or documented no-op. Test guards inside a variant separately. Exhaustiveness alone cannot prove a transition is correct.
- Each user-visible variant has a named fixture, preview on both platforms, accessibility expectations, restoration classification and scenario. Include offline, expiry, failed payment, unknown outcome, stale offers, a seat conflict and an incompatible server.
- Each durable effect has a stable ID, body, status and recovery policy. No endpoint call from a view. A store coordinates cancellation, ordering and late result handling.

### Restoration contract

| Preserve or recover | Handling |
|---|---|
| Session and navigation | Snapshot version, sequence, confirmed and pending state, selected IDs, editable drafts and meaningful presentation fields. Resolve references before showing stale details. |
| Effect ledger | Atomically persist intent and updated state before dispatch in SQLite or IndexedDB. Retry idempotent saves, restart reads, reconcile purchases, request fresh authentication, discard transient haptics. |
| After local loss | Recover eligible server-backed drafts and authoritative orders. Surface unsaved local data loss explicitly. Cross-device continuation uses account-scoped versions and visible conflict resolution. |
| Unsafe or expired artifacts | Recheck deadlines and access. Recreate sockets and tasks. No authentication secret, payment credential or biometric state in snapshots, fixtures or journals. |

Crash at every action boundary and around persistence, dispatch and acknowledgment. Restore with a compatible reducer, then reconcile. Compare the converged semantic result, including effects and unresolved reviews, to an uninterrupted run under equivalent external conditions.

## 14. Search, APIs and synchronization

### Keep shopping regional

Read sorted departure indexes, connection windows, versioned fare rules and recent availability from local memory. Compare connection times in UTC with airport-specific minimums. Prune before expensive pricing, bound candidates, keep top results with stable tie-breaks and measure recall against exhaustive small searches. Use bounded CPU pools. Rebuild from a versioned snapshot and replay changes after its watermark.

An opaque, integrity-protected offer binds a party, journey, cabin, fare version, total and validity. The authority revalidates all inputs. The first public API covers one-way, own-metal trips, one to nine travelers, USD minor units and up to two legs. A three-leg core test can precede a wider API. Local client search can rank a bounded downloaded subset. Mark it indicative.

### Proposed API evolution

| Operation | Contract |
|---|---|
| POST /v1/searches | Read-only shopping. Return complete quotes for the party and freshness information. An empty result is valid. |
| POST /v1/holds | Authenticated key, quote, optional seat requests. 201 and authoritative expiry, or 409 for changed terms or availability. Five minutes by default. |
| GET or DELETE /v1/holds/{id} | Read authoritative state or release before checkout. Repeats cannot return inventory twice. |
| POST /v1/orders and GET /v1/orders/{id} | POST returns 202 and a location. GET returns 200 with status. Only CONFIRMED represents a successful purchase. |
| GET /v1/commands/{id} · new | Resolve a lost response by a client-generated intent ID known before dispatch. Enforce caller scope. Use an authoritative read. Preserve unresolved outcomes beyond the retry window. |

Use one client-generated ID as both the command ID and Idempotency-Key, unique per caller. Bind the receipt to caller, operation and key. Keep a 24-hour response replay window. Reject reuse with a different canonical body. Retain a durable one-order-per-hold constraint and stable purchase identity beyond cache expiry. After a missed response, reconcile first. An unknown result cannot justify a new charge.

### Live subscriptions

Use HTTP snapshots and WebSocket deltas with a versioned Protobuf envelope. Every stream carries resource ID, epoch, base and next revisions. Ignore duplicates, request missing ranges or resnapshot on gaps. Reauthorize on reconnect and clear revoked data. APNs can signal refresh. REST and internal gRPC share semantic validation. Treat QUIC as a later benchmark candidate.

## 15. Scaling the authority

**Start with sequential mutation and parallel reads.** The simulation runs synchronously. A connected host can use Axum, Tower and Tokio to accept commands, validate size and access, and send bounded requests to a dedicated writer. Offload expensive search and planning to bounded Rayon workers. Recheck plan versions before applying.

### Durability ladder

1. In tests, apply commands to a pure in-memory owner. Determinism and replay are the guarantees. A process crash loses unpersisted work.
2. In a durable single-node host, persist the ordered input and enough information to reconstruct results and intents before acknowledgment. Validate torn tails, rollback-safe checkpoint publication and outbox recovery. One durable process still has downtime on failure.
3. For regional resilience, evaluate [OpenRaft](https://docs.rs/openraft/latest/openraft/) with a tested durable log and snapshot store. Replicate the input with assigned IDs and time. Apply committed entries in order. Acknowledge after commit and local application. Use a linearizable read path for recovery queries. Only a fenced active worker may dispatch live effects.
4. Exercise leader loss, isolated former leaders, delayed replicas, quorum loss and checkpoint transfer. Never accept a write without quorum. Reconcile an unknown result. Serve bounded-staleness searches with a clear freshness policy.

### When one writer stops scaling

Measure queue delay, application cost, replicated commit time, bytes per transition, backlog and restore time. First isolate expensive reads, batch durable writes and bound admission per hot departure. Protect unrelated markets and prioritize cleanup and recovery over new shopping traffic.

If a measured ceiling remains, write a decision record comparing colocated virtual partitions, a transactional database authority and deterministic scheduling. A multi-partition itinerary would need durable coordination, recovery of prepared participants and atomic visibility. A prepared participant cannot free capacity on its own timeout. Use compensation for external partners under explicit customer-facing pending states.

### Distribution

Publish committed events with stable IDs, aggregate versions and snapshot watermarks. Delivery may repeat. Partitioned consumers deduplicate and repair gaps. Keep the broker replaceable. Start with a local sink. Select managed messaging, object storage, Terraform and GKE only after a demonstrated hosting need.

## 16. Observability from the first run

Each run should answer who made a decision, what information was available, why a result changed and where real time was spent. Start with local structured output. Enable distributed export when there is more than one host.

| Signal | What to measure | First response |
|---|---|---|
| Customer | Time to visible feedback, time to authoritative confirmation, stale offers, failed restorations, prediction corrections | Compare client rendering, synchronization and command status. |
| Authority | Queue depth and wait, decisions by reason, hold-expiry lag, apply latency, commit latency, replication gap, invariant failures | Identify hot departures in protected diagnostics. Throttle intake or stop unsafe mutation. |
| Payments | Pending age, unknown capture count and value, repeated effects, settlement mismatches | Reconcile before retry. Escalate aging review items. |
| World | Events per real second, simulated time advanced, peak resident memory, bytes per event, checkpoint and restore time, first divergence | Compare run manifests and locate the first differing input or effect. |
| Airline | Load, revenue, no-shows, delay tails, connection failure, party splits, denied boarding, distribution of outcomes | Drill from a cohort into an authorized synthetic example and its causal decisions. |

### Telemetry contract

Correlate `run_id`, branch, sequence, trace, cause, command, decision and effect in restricted evidence. For metrics use bounded dimensions such as operation, region, outcome and fidelity. Never label a time series by passenger, flight, booking or individual run. Keep wall time and virtual time in separate fields.

Use Rust [tracing](https://docs.rs/tracing/latest/tracing/attr.instrument.html) with allowlisted fields and safe async propagation. Carry trace context across FFI, queues, RPCs and workers. Link retries to the original command. A recommended stack is OpenTelemetry Collector, Prometheus or Mimir, Tempo, Loki, Pyroscope and Grafana. Measure export overhead and dropped telemetry.

### Operational rules

Every invariant failure stops the affected simulation and preserves a minimal reproducer. For connected operation, isolate the affected write path and alert. Sample successful traces, favor errors and slow requests, and bound buffers. Use [trace-aware routing](https://opentelemetry.io/docs/collector/deployment/gateway/) when tail sampling. Required audit records cannot depend on trace sampling. Test telemetry sink failure and redaction.

## 17. Explorer for people across the airline

Explorer starts with a question. “Why did my seat disappear?” opens a timeline with the customer’s screen, the seat map and the airline’s record driven by one sequence. Every view identifies its source as synthetic, observed, replayed or modeled. The control that changes history always opens a fork.

| Experience | What someone can do | Evidence |
|---|---|---|
| Booking Lab | Change the hold length or bank reply. Watch each event and return to the original. | Conditions, actions, requests, capacity and financial effects |
| State gallery | Open a delayed, offline or failed screen on iOS and web, including assistive text. | Generated state ID, shared fixture and restoration policy |
| Journey replay | Explain a disruption in everyday language, then inspect rules and traces. | Redacted timeline, reason code, version and trace link |
| Living airline | Follow a tail through a Detroit storm, missed connections and subsequent recovery. | Scheduled versus actual times, causal links and resource limits |
| Experiment workbench | Choose policies, compare paired outcomes and inspect winners and losers. | Dataset, seed set, metric definitions and uncertainty |
| System atlas | Drill from a business capability into its owners, rules, dependencies and failure guidance. | Versioned catalog, executable scenarios and runbooks |

### Ship explanations with behavior

Each feature supplies a user question, scenario, expected result, alternative branch, failure case, accessible presentation and explanation templates keyed by reason codes. Use the same artifacts for CI, training and design review. Generate a readable before-and-after diff when an intentional behavior change alters an example. Keep previous evidence addressable by version.

### Protect the sandbox

Default to synthetic demonstrations. Give support case-scoped access, analysts de-identified cohorts and engineers access to approved diagnostics. Separate secrets, networks, retention and writable storage for replay and connected systems. A simulation must fail closed if a live payment, notification or booking connector is present. Audit exports and apply data expiry.

An optional assistant can draft experiment definitions and summarize measured differences. Validate the schema, inputs, access, quotas and permitted actions before a run. Explanations cite decision records. AI must not invent missing history or promote a candidate policy.

## 18. Capacity and reliability budgets

All values below are proposed test inputs or design goals. Benchmark before assigning hardware or promising service levels.

### Keep three scales separate

| Workload | Proposed envelope | What to measure |
|---|---|---|
| Reference airline | Up to 1,100 aircraft, 350 airports, 65 countries, eight hubs and 5,500 planned departures a day | 2,013,000 departures in 366 days. At 175 seats and 85% load with every flight operated, about 299.4 million boardings. Unique people and boardings differ. |
| Search stress | 10,000 operating legs per day across 365 days, 250,000 searches/s for 60 seconds | 467 MB of raw timetable at 128 bytes per leg, before indexes, fares and replacement snapshots. Each 1 ms of average CPU per query costs 250 fully utilized cores. |
| History stress | 100 million agents, two billion shopping sessions and 20 billion events as a sizing hypothesis | At 250 bytes per event, 5 TB before replication, indexes or compression. At 100,000 events/s, about 55.6 hours of processing. Measure realistic event mixes. |

Start with Detroit, Seattle and a connecting destination. Candidate hubs later include DTW, ATL, SEA, JFK, LAX, MSP, SLC and BOS. Use a configurable memory ceiling on a 64 GB Argo-class machine. Stream cold history and stop expansion when forecast memory, disk or time exceeds the run budget.

### Proposed performance gates

- Isolated writer stretch goal of 100,000 representative commands/s and under 100 microseconds p99 application latency. Report saturation, queueing, durability mode and hardware. A queue-free benchmark cannot establish end-to-end capacity.
- Mixed burst of 250,000 searches, 10,000 hold attempts and 2,000 order starts per second. Target p99 of 120 ms for search and 500 ms for each write response per origin. Measure capture completion separately. Count overload, timeout and server errors against a 0.1% budget per endpoint. Report business rejections separately.
- Target p99 availability-view lag below two seconds. Suppress availability beyond 30 seconds. Validate behavior on region loss. Five nines is a long-term availability aspiration requiring its own measurement window and recovery evidence.

### Priorities when budgets conflict

Preserve capacity and payment correctness first. Shed optional shopping work before interrupting recovery. Retain the smallest failing run, record the bottleneck and change the architecture only when a repeatable experiment justifies it.
