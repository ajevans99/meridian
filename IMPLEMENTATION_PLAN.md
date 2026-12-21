# Meridian | Codex implementation plan

**Design 2.0 · 21 December 2026 · Execution backlog**  
Use with [ARCHITECTURE.md](ARCHITECTURE.md). This is a proposed backlog. Command examples define interfaces to build. The supplied Python tools check the fixture and compare future CLI output. Start with the [first Codex brief](prompts/01-first-run.md).

## 00. Delivery map

**Start with one inspectable World run and the shared Rust core.** The first product demo should answer why seat 12A changed hands, survive a restart and show the result of changing one policy. Keep it offline, small and easy to reproduce.

| Phase | Required input | Exit demonstration |
|---|---|---|
| P0 · Workspace | Handoff files | A clean Rust workspace builds and checks its dependency boundaries. |
| P1 · Seat 12A | P0 | Nine scenarios, 45 frames, replay, resume and one fork through the CLI. |
| P2 · Booking integrity | P1 | Competing parties, atomic connections, retries, interrupted payment and crash tests. |
| P3 · Shared clients | P2 | Native and browser cores agree. TCA and TypeScript restore a booking interrupted by app termination. |
| P4 · A working network | P2 | One synthetic week with persistent travelers, flights, a storm and rebooking. |
| P5 · Historical baseline | P4 | Validated staged datasets, warm-up, annual checkpoint and reproducible publication manifest. |
| P6 · Experiments | P4, P3 for UI | A paired rebooking study, fixed-set upgrade study and pricing sensitivity report. Annual claims require P5. |
| P7 · Connected runtime | P2, P3 for client tests | Authoritative API, durable retry and reconnect. Simulation stays independent. |
| P8 · Scale and resilience | P5, P6, P7 | Benchmarks, failover tests, operational dashboards and a documented scale decision. |
| P9 · Meridian Studio | P3, P8 measurement baseline | Inspect and rewind the same checkout on web and live native iOS. Measure the cost of running it on Ithaca. |

### How to execute

Finish P0 and P1 together as the first assignment. Then complete P2. P3 and P4 can proceed independently. Bring P4’s storm into Explorer as soon as both paths work. P5 can grow in parallel with P6 and P7 after their prerequisites. Prioritize the World path if staffing is limited.

Use one reviewable change per numbered task or combine tightly coupled changes. Attach command output, test counts, changed assumptions and a reproducible demonstration. Update the status ledger in the implementation repo. Never infer that a gate passed merely because its code exists.

## 01. P0 · Establish the workspace

**Goal.** A new contributor can reproduce the environment and verify the package boundaries. No running service, account or infrastructure is required.

### P0.1 · Establish the baseline

Inspect the checkout, existing instructions and pending changes. Preserve existing project conventions. For a new repository, create a virtual Cargo workspace and pin an available stable toolchain in `rust-toolchain.toml`. Add rustfmt and Clippy. Select a supported Rust edition, record the decision and commit `Cargo.lock`. Keep scripts portable to macOS and Linux.

Create the five packages from Architecture §03 under `crates/`. The package `meridian-cli` exposes a binary named `meridian`. Give each library a short responsibility statement. Add `docs/decisions/0001-world-and-core.md` and a root README with the shortest demo path. Add `runs/` to ignores. Do not commit generated histories.

### P0.2 · Make the boundaries executable

Use `cargo metadata` to assert allowed local edges and reject runtime dependencies in deterministic code. Reject system clocks, unseeded randomness, direct network access and filesystem writes inside reducers through a combination of dependency tests, lints and code review. Use a first-party unsafe-code ban where applicable. Start a compact status ledger in `docs/progress.md`.

### P0.3 · Build the repeatable checks

```sh
python3 fixtures/seat-12a/check.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo check -p meridian-core --locked --target wasm32-unknown-unknown
```

Install the WASM target when available. If a target is unavailable locally, run it on a suitable runner and report its status explicitly. Keep target-specific adapters out of the core. Reserve macOS signing and physical device testing for P3.

### Gate and evidence

From a clean checkout, run all checks with a warmed dependency cache and no service connections. Prove one intentionally forbidden edge fails the boundary test in an isolated test fixture. Record toolchain, platforms and results in the change description. Do not spend the first iteration building cluster scaffolding.

## 02. P1 · A complete booking in virtual time

**Goal.** Build a real domain path from two passenger actions through a shared reducer, an airline authority, a simulated bank and an explanation. Use [the seat fixture](fixtures/seat-12a/README.md) for inputs and independent expectations.

### P1.1 · Types and rules

Create typed identifiers, explicit tick units, validated positive quantities and checked arithmetic. Define a command envelope, effects, events, reason codes, phase-specific errors and deterministic serialization. Model free, held and committed inventory separately from physical seat claims. Use arbitrary valid inputs, including new hold and reply times outside the nine frozen cases. This scenario requires checkout after the hold begins and strictly before expiry and the bank reply. Reject invalid inputs.

### P1.2 · Airline and portable client

Implement the authority’s hold, checkout, expiry, authorization, capture, void and rejection transitions. The portable reducer should produce intent effects and renderable confirmed or pending states. Instantiate separate Maya and Leo sessions. Connect both through World. Keep expected fixture results solely in tests. Do not hard-code a mapping from a case ID to its winner.

### P1.3 · Deterministic World

Order root triggers by tick, priority and sequence. Drain same-tick child rounds before the next root as in Architecture §04. Implement advance-one, run-until and run-to-completion. Use only a fake bank. Preserve PENDING_CAPTURE as an internal transition even with immediate simulated success. Emit five observable frames per fixture case. A frame is the response to an external trigger with its immediate effects settled. For the tie case, expose the expiry transition before the reply. Retain the no-op timer frame.

### P1.4 · Evidence, restart and fork

Emit a versioned run directory with `manifest.json`, `journal.ndjson`, `frames.json`, `summary.json` and `checkpoints/`. Store the event queue and all pending effects. Compare canonical semantic digests across runs. Write a readable cause and the requested, held or purchased seat at each frame. Log queue depth, event count, wall time and snapshot size outside the deterministic digest.

Support a pre-hold checkpoint and an immutable fork. Change the policy there, regenerate the deadline and preserve the original bank response time. Do not edit an existing hold retroactively. Implement the CLI contract and gates on the next page.

## 03. P1 · First demonstration and exit tests

Run these from the repository root after P1. The CLI reads the fixture through an input projection. Keep test assertions in a separate harness. An output directory that already contains a run must fail safely unless a fresh path is supplied.

```sh
cargo build --locked -p meridian-cli
M=./target/debug/meridian
F=fixtures/seat-12a/scenario.json
"$M" run --scenario "$F" --case h300-r330 --out runs/base
"$M" explain --run runs/base
"$M" replay --run runs/base --verify
"$M" resume --run runs/base --after-frame 2 --out runs/resumed
"$M" fork --run runs/base --before-frame 1 --hold-s 420 --out runs/long
"$M" compare runs/base runs/long
python3 fixtures/seat-12a/verify_run.py h300-r330 runs/base
python3 fixtures/seat-12a/verify_run.py h420-r330 runs/long
```

Use the fixture README’s JSON layout. Frame numbers are one-based. Resume restores a frame boundary and executes its remaining queue in a new run. Compare semantic results independently of run paths and wall time. Replay checks recorded inputs in order with live dispatch disabled. Fork records a parent digest and modified parameters.

### Observable acceptance criteria

| Test | Required evidence |
|---|---|
| Default · h300-r330 | Maya holds at 0s, pays at 120s, expires at 300s. Leo buys at 310s. At 330s Maya’s late authorization is voided. Leo is confirmed. |
| Equality · h300-r300 | Expiry then approval at 300s. Save between the two, resume and preserve both events exactly once. |
| Fork · h420-r330 | At 310s Leo is blocked. Maya wins at 330s. The 420s timer is harmless. The original run remains byte-identical. |
| Full matrix | Nine independent cases, 45 frame comparisons, four Maya wins, five Leo wins, nine captures and five voids. No dual assignment or negative capacity. |
| Failure injection | Restore after each frame and before the first. Reorder equal-time queue insertion without changing stamped keys. Detect a damaged checkpoint or edited journal with a useful error. |

Repeat on fresh paths. Unit-test a duplicate callback, new passenger IDs, a changed initial seat and response times one tick either side of expiry. Include one illustrative CLI transcript. The fixture projects completed captures and voids only. Verify authorization intent separately.

## 04. P2 · Prove booking integrity

**Goal.** Prove that an itinerary survives competition, partial failures, retries and rebooking. Keep the simulator as the primary driver. Add a crashable local persistence adapter at the host boundary and keep the engine independent.

### P2.1 · Offers and atomic allocation

Model dated operating legs, journey restrictions, cabin limits, aircraft layouts, optional seats and price versions. Create the DTW–SEA–HND example from Architecture §05. Add a three-leg core-only case and an aircraft downgrade. Implement a staged allocation plan with a single mutation point. Reaccommodation must protect preexisting viable claims until the replacement commits or the unresolved obligation is recorded.

### P2.2 · Durable effects and receipts

Implement the full transition table from Architecture §06. Persist command, receipt and effect intent together or make them recoverable from one ordered durable entry. Add provider simulation for decline, timeout, duplicate and reordered callback, capture failure, capture succeeded with missing response, and reconciliation. Index by intent and provider action. Expose pending review state to both the CLI and the shared reducer.

### P2.3 · Fault harness

| Inject | Assert |
|---|---|
| Ten thousand distinct contenders for 20 free units across two legs | With no expirations and all attempts delivered, exactly 20 distinct holds. No partial trips. Replay each winning key. |
| One short leg, duplicate seats or price change | No allocation anywhere. Preserve prior claims. Emit a specific business rejection. |
| Crash before or after dispatch, commit or reply | Reopen the host. No duplicate capture. Pending work remains explainable and recoverable. |
| Lost capture result followed by expiry | Preserve committed capacity until reconciled. Late or repeated timers cannot release it. |
| Smaller aircraft or cancelled departure | Stop sales where necessary, track every displaced passenger and avoid duplicate physical assignments. |

### Gate and evidence

Run property tests over randomized interleavings and verify invariants after every transition. Retain minimized failing seeds as regression fixtures. Verify every journal prefix and restart point on a small trace. Publish an event count, queue profile, first Criterion benchmark and an explicit list of untested failure modes. Add an isolated contention benchmark separate from simulation throughput.

## 05. P3 · Shared clients and Booking Lab

**Goal.** Deliver the same booking on iOS, in the browser and in native tests. Replace the prototype’s hand-coded decisions in a separate development build. Preserve the existing private Lab until a change is explicitly requested.

### P3.1 · Generate the portable contract

Generate a schema manifest, closed Swift application enums, TypeScript discriminated unions and versioned codecs. Validate at the wire boundary. Add a supported-version matrix, lossless ID checks, an older snapshot migration and a future message test. Build a small UniFFI wrapper for Swift and wasm-bindgen wrapper for web. Keep engine state behind coarse calls. Run fixtures against actual compiled artifacts.

### P3.2 · Implement thin presentation reducers

Use TCA and SwiftUI on iOS. Use a small pure TypeScript reducer, strict compiler flags and typed effects on web. Route user actions through the shared application core. Use an injectable test transport to connect to World. No direct view networking. Introduce logical navigation, recoverable drafts, an effect ledger and application lifecycle actions.

### P3.3 · Restore and inspect

Use SQLite on Apple and IndexedDB on web. Interrupt before and after persistence, dispatch, response, and application of that response. Relaunch after a remote sale and after a local data loss. Reconcile with authoritative outcomes. Include a fixture for unsafe unknown state and an explicit reauthentication path.

### P3.4 · Ship an executable state gallery

Use a separate lab-only WASM build. Reproduce the current five-frame timeline, accessible seat map, pause, step, rewind, timing controls and plain-language explanation. Add links to a reproducible scenario and branch diff. Announce changed state to assistive technology. Support keyboard and touch controls, plus text equivalents for graphics.

### Gate and evidence

A deliberately added verification-required variant must break Swift and TypeScript exhaustiveness, missing fixtures and restoration policy checks. Remove the mutation after verifying the test. Compare normalized state and effect traces across native Rust, compiled WASM and Swift. Capture an iOS simulator demonstration and browser recording of the same lost-response case. Track core size, first render and boundary-copy costs.

## 06. P4 · Operate a small airline

**Goal.** Simulate a believable week before paying for a full year. Use a deterministic synthetic timetable with a connection bank at DTW, constrained substitutes and a disruption that changes the following departure.

### P4.1 · Network and search

Build sorted departure indexes, connection rules, effective dates and dated aircraft assignments. Start with DTW, SEA, MSP and JFK plus the HND date-line fixture. Make the seed schedule feasible. Compare search with an exhaustive enumerator for a tiny graph. Include overnight connections and daylight transitions. Reject aircraft teleportation and overlapping assignments.

### P4.2 · Persistent travelers

Generate a configurable initial 10,000 fictional agents with households, purposes, budgets and opportunities. Simulate repeated searches, competitor alternatives, waiting, no purchase, holds, flights and loyalty accrual. Preserve typed histories and explicitly log missed opportunities. Use reference random draws keyed by opportunity. Verify reasonable direction under controlled price changes.

### P4.3 · A testable Detroit storm

Restrict airport throughput for a specified interval. Delay a rotating aircraft, strand a connecting party and force competition for one substitute. Start with a deterministic greedy earliest-arrival policy. Use a feasible no-split rule and track explicit unmet obligations, hotel costs and service recovery. Add constraint modules for crew and gate availability when data is available. Label simplified models.

### P4.4 · Record the week

Write partitioned Parquet facts with a manifest and a small query catalog. Link an opportunity to searches, quotes, purchases, legs, delays, reaccommodation, cost and outcome. Provide a command to explain an individual day from a checkpoint. Display the same causal sequence in Explorer when P3 is ready.

### Gate and evidence

Repeated runs with identical inputs agree after normalization. Resume at a mid-storm checkpoint. Compare a no-storm control. Every passenger affected by cancellation is reaccommodated, refunded or explicitly unresolved. Reconcile supply, boardings, fares, refunds and loyalty ledger totals. Report runtime, peak memory, bytes per family and the top model assumptions.

## 07. P5 · Bootstrap a historical year

**Goal.** Release an evidence-backed synthetic dataset and a reproducible method to rebuild it. An annual run is the last rung, never the default test workload.

### P5.1 · Pin reference inputs

Implement offline import adapters for the sources in Architecture §09. Begin with small normalized excerpts or synthetic samples covering DST, cancelled rows, missing station data, diversion and market-versus-leg joins. Define counts, transformations and release permissions in a manifest. Geography and observation time must be explicit. Version every generated assumption.

### P5.2 · Fit and validate

Set calibration targets, error tolerances, a reference predictor, holdout selection and subgroup minimum sample sizes before tuning. Compare against the reference on held-out markets and periods. Report unsupported dimensions. A critical miss keeps the release labeled exploratory. Never relax a threshold silently to make a run pass.

| Promotion | Evidence needed |
|---|---|
| Fixture to week | Exact replay, no inventory or effect invariant failures, reconciled counts and two traveler stories. |
| Week to hub month | Compare a normal and disrupted week. Reproduce with a different worker count. Estimate memory and growth from at least two sizes. |
| Month to network quarter | Validate rotation and connection structure, forecast event mix, storage and wall time. Exercise restore from cold storage. |
| Quarter to annual | Validate peaks and holiday behavior, holdout report, available disk and recovery budget. Test resumable segmented runs and cleanup of incomplete writes. |

### P5.3 · Warm and publish

Warm through the end of 2023 or use an equivalent verified January 1 checkpoint. Simulate the 366 days of 2024. Preserve the year boundary and pending future obligations. Produce a baseline ID, source and engine manifest, checkpoint catalog, monthly summaries, data dictionary, quality report and sampling guide. Keep original and regenerated events distinguishable. Store only small fixtures and manifests in Git.

### Gate and evidence

Forecast resource use from measured runs. Require explicit configured wall-time, peak memory and storage limits. Fail safely on budget exhaustion with a resumable checkpoint. Rebuild at least one month from its opening checkpoint and compare all canonical event digests. Mark unvalidated international demand separately.

## 08. P6 · Branch history and compare policies

**Goal.** An analyst asks who would have arrived sooner under a different rebooking policy. Explorer answers with a paired comparison, a passenger-level explanation and the assumptions.

### P6.1 · Experiment engine

Add an immutable experiment manifest. Require baseline dataset ID, fork point before treatment, horizon, mode, policy versions and parameters, seed list, metric definitions, population, primary outcome, guardrails, resource limits and requested evidence. Validate incompatible combinations before launching. Separate results per branch and replication. Supply a frozen eligible pool, seat budget, permitted cohort fields, ranking tie-break and baseline fare protection policy before comparisons.

### P6.2 · Three studies

| Study | First implementation | Acceptance check |
|---|---|---|
| Rebooking | Compare greedy earliest arrival to a small constrained assignment solver. | Both must obey capacity and connection rules. Check the solver against exhaustive enumeration on a tiny network. Explain one displaced party and one improvement. |
| Upgrades | Rerank a frozen eligible group using a changed loyalty weight. | Deterministic tie-breaking, constant eligible inventory, repeatable winners and losers. Do not claim retention effects. |
| Pricing | Change seat protection on a bounded route. | Recompute choices, competitor spill, later demand and fills. Report a sensitivity range. No historical purchase forced at the new price. |

### P6.3 · Publish the experiment view

Show baseline, candidate, absolute difference and uncertainty. Add filters by route, cabin and relevant traveler groups with suitable aggregation limits. Drill into one passenger’s timeline, then into policy reasons and source data. Keep originally observed, simulated and hypothesized values visibly distinct. Use a local WASM run for small examples and cancellable Rust workers for large batches.

### Gate and evidence

Run an unchanged-policy comparison with zero semantic differences. Verify the parent stayed unchanged. Change only future information and prove earlier decisions stay identical. Test the same branch twice. Report observed variance and use a predeclared replication or precision rule. Attach an experiment report, including adverse results. Full-year interpretations wait for the P5 quality checks.

## 09. P7 · Connected runtime

**Goal.** Wrap the proven authority in a networked Rust service. A mobile client can disconnect during checkout, reopen and determine exactly what happened.

### P7.1 · Evolve the contract first

Use the archived draft under `references/` as input. Create a new contract with authority time, caller-scoped retry semantics, command lookup by pre-dispatch ID, intent retention, versions and authenticated resource subscriptions. Document business rejections, retryable overload, unresolved outcomes and terminal conflicts separately. Generate example validation and compatibility tests before writing handlers.

### P7.2 · Host the writer

Create a bounded ingress service with Axum and Tokio. Give the authority one mutation owner and bounded response channels. Preserve dedupe receipts across restart. Keep the first deployable storage adapter local and crash-tested. Dispatch committed outbox effects with stable provider keys to an isolated fake provider. Serialize later callbacks through the writer. Do not introduce a second inventory owner.

### P7.3 · Distribute reads

Deploy search as an independently scalable process when needed. Publish snapshot manifests plus ordered per-key changes. Add snapshot-and-delta subscriptions, slow-consumer limits, reconnect, resumption by revision, epoch invalidation and fallback. Test a stale quote and a client two revisions behind. Measure peak memory during index swaps.

### P7.4 · Instrument the whole path

Link client interaction, transport, admission, queue, commit, apply, outbox, provider and reconciliation spans. Create Grafana dashboards for customer experience, writer health, payment exposure and World performance. Add data redaction and metric cardinality tests. Start the system atlas by linking each alert to a capability, policy, fixture and recovery procedure.

### Gate and evidence

Kill the process after durable commit and before response. Retrying the original request must retrieve the same logical decision. Simulate network loss, expired retry cache, duplicated callbacks, an inaccessible telemetry sink and a stale subscriber. Demonstrate two devices converging after a seat conflict and a safe failure on unauthorized access. No live payments, production integrations or public deployment are needed.

## 10. P8 · Resilience and performance

**Goal.** Decide what scale Meridian can actually sustain. Operational service objectives are hypotheses until measured with the intended topology, data and failure modes.

### P8.1 · Measure before distributing

Profile the single writer, search and simulator independently. Record dataset, build mode, toolchain, machine, CPU limits, memory, warm-up, load shape, durations and queue depth. Compare p50, p95, p99 and p99.9 with throughput and rejection rate. Report offered, admitted and completed work. Include a skewed sale, burst, sustained soak and storm. State exactly which costs each benchmark excludes.

### P8.2 · Durability and failover

Build a three-voter test cluster only after single-node recovery passes. Verify quorum before success, stale-leader fencing and current reads. Inject loss during leader change, partial replication, disk exhaustion and snapshot catch-up. Require zero lost acknowledged commits, duplicate captures or double seat claims. Measure time to accept new writes and time to reconcile effects. Stop mutation on quorum loss.

### P8.3 · Regional load tests

Run fixed arrival-rate clients from representative origins against the envelope in Architecture §18. Fail one search region. Record recovery throughput, trip to the writer region and the customer impact of stale data. Isolate the most popular flight and verify unrelated routes. Use an explicit budget for infrastructure and test traffic.

### P8.4 · Record the decision

Keep one writer when it meets measured objectives with documented headroom. If it misses, distinguish congestion, CPU, storage, consensus and cross-region latency. Compare batching and admission changes before prototyping partitioned commits. Do not weaken atomic multi-flight behavior to improve a throughput number.

### Gate and evidence

Deliver a benchmark report, failure timeline, restoration drill, operational runbooks, release and rollback conditions, and a decision record. Label targets met, missed or untested individually. Run alternative policies only in shadow mode against synthetic live traffic until the comparison and safety reviews are complete.

## 11. P9 · Meridian Studio

Next product goal after P8. Open a story in the browser, compare actual SwiftUI and web views, and explain what happened to a passenger. Start with the simulated P3 Booking Lab. Exclude the connected host and production credentials.

### P9.1 · Measure the Mac host first

Build a Swift command-line harness before the menu bar UI. Create a disposable simulator by UDID on a local Mac or Ithaca. Boot without opening Simulator.app, install a trusted Booking Lab build, run the lost-response story, capture a settled frame and tear down only owned devices. Recover abandoned leases after a crash. Keep host protections enabled.

Run a two-by-two experiment on the same device model, runtime, Xcode, app and trace. Compare stock and [SimSlim](https://github.com/MobAI-App/simslim) profiles, each with streaming off and on. Pin tool revisions and preserve the profile. Use fresh devices, alternate run order, repeat cold launches and measure warm story switches separately. Start with one device. Increase concurrency only while host memory pressure and CI capacity allow.

- Record settled and peak process-tree physical footprint, helper footprint separately, host memory pressure, swap delta, CPU, encoder utilization where available, and CI workload overlap. Avoid summed RSS.
- Measure time to first usable frame, idle traffic over 60 seconds, active bitrate, dropped frames and p50/p95 input-to-visible latency. Use browser timestamps for both ends of a visible test transition. Record sample counts and network conditions.
- Check stock against slim for matching snapshots, action availability, accessibility, keyboard entry, backgrounding, termination, resume and checkout recovery. Retain stock as the reference for release evidence. Disable slim for unverified runtime versions or failing stories.

### P9.2 · Ship one live session

Build a SwiftUI menu bar app showing the active story, controller, device, resource use and a local Stop button. Start with one exclusive controller and read-only observers. Pair locally, expire capabilities and refuse arbitrary shell commands or uploaded builds. Keep the service isolated from public PR execution. Use self-hosted infrastructure only.

Evaluate [simbeam-control](https://github.com/kei-sidorov/simbeam-control) as a replaceable child process. Probe capture and input on every supported Xcode version. Send H.264 over WebRTC directly to the browser with private signaling. Test gestures, cancellation, keyboard input, rotation, reconnection and recovery from a crashed helper. When unavailable, label screenshot mode explicitly and retain typed story controls. Never capture the host desktop.

Cache settled native images by build, runtime, device, story, environment and revision. Browse without a simulator. On focus, lease a device and restore the story. Show live status only after the matching revision arrives. Bound frame queues, pause encoding for hidden viewers and request a keyframe on return. On idle expiry save a checkpoint, release the device and verify cleanup. Reuse a device across stories only after resetting isolated state.

### P9.3 · Link the inspectors

Generate versioned inspection messages from Rust. Add development-only adapters to TCA and the TypeScript store. Use separate identical synthetic worlds and the same scripted clock and provider results. Mirror semantic intents from the controlling client once. Never feed echoed events back as inputs. Keep local presentation edits separate and label unreachable visual overrides.

Correlate actions, effects, checkpoints and rendered frames with session, generation and sequence IDs. Reject stale replies after restore. Pause on the first semantic mismatch. Save a minimal reproducible trace with independent expectations. Require exhaustive platform handlers and a registered story per booking stage. Export synchronized captured frames and parity results for offline PR review.

### Gate and evidence

Select 12A, buy, lose the reply, terminate, restore and recover one confirmed purchase in each isolated world. Rewind before the failure and branch to a successful reply. Verify no duplicate purchase, no stale frame after restore and no surviving owned simulator after session expiry. Publish the stock comparison and any missing macOS evidence before choosing a default profile or pool size.

## 12. Evidence for every Codex change

**Finish the assigned scope with evidence that another developer can reproduce.** Update the ledger on the implementation branch. Keep hypotheses, measurements and unresolved choices separate.

### Standard review record

| Field | Required content |
|---|---|
| Scope | Phase and task IDs, starting revision, affected packages and public contract changes |
| Behavior | One readable before-and-after scenario, rationale and visible consequences |
| Correctness | Relevant invariant tests, seed or case IDs, state or result diffs and fault injections |
| Recovery | Snapshot or protocol version changes, migration and rollback strategy, interrupted action test |
| Performance | Workload, overhead, machine and comparison with prior baseline or an explicit unmeasured label |
| Observability | New reason codes, trace fields, metrics, redaction and what an operator can learn |
| Proof | Exact commands and exit results, missing runners, paths to small artifacts, screenshots for changed UI |
| Next | Remaining risks, unblocked task IDs and the next smallest demonstrable behavior |

### Permanent checks as features land

- **Every change.** Formatting, Clippy, deterministic unit tests, package edges, fixture validator and relevant scenario comparisons. Do not regenerate expected outputs from the candidate under test.
- **Contract or reducer change.** Regenerate clients, check exhaustive handlers, compatibility, clean and migrated restoration, every new screen fixture and side-effect isolation. Review any intentional golden diff.
- **Scheduled or dedicated runner.** Longer randomized traces, fault matrix, platform parity, profiling and load regression. Record missing platforms honestly. Keep expensive network simulations outside the fast developer loop.
- **Before baseline or policy release.** Freeze manifests, compare held-out distributions, review material behavior changes and resolve unexpected divergence. Publish coverage and known omissions beside results.

### Deferred scope

Real ticket issuance, partner settlement, production credentials, live purchases, actual passenger histories, AI-driven policy rollout and flight-safety systems are outside this mock. Feedback can reprioritize them explicitly. Optional macOS Control, Android, QUIC, event compression and partitioned writing follow evidence of need.
