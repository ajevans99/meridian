# Working on Meridian

Follow the current task and preserve user changes. For architectural context read ARCHITECTURE.md. Select work and acceptance tests from IMPLEMENTATION_PLAN.md. The first assignment is prompts/01-first-run.md.

## Design boundaries

- Start with World and a shared portable Rust application core. Rust also owns the airline authority and backend. Keep business transitions synchronous and deterministic. The environment supplies time, entropy, identifiers and external results.
- One logical writer owns the itinerary, capacity, seats, order outcome, retry receipt and effect intent. Preserve atomicity across every leg. Clients may predict. Only the authority confirms.
- Separate simulated and connected hosts. A replay cannot send a payment, notification or operational command. Use synthetic identities and providers. Keep raw input archives, checkpoints, sensitive values and large run outputs out of Git.
- A scenario is input to real transitions. Keep expected outputs separate. Do not derive runtime decisions from test answers, silently refresh goldens or bypass compile-time exhaustiveness.
- Version snapshots, protocol and policy changes. Include migration or safe rejection tests. Keep generated client adapters outside the core. The original API in references is historical context.
- Explain decisions with structured reasons and correlation. Keep telemetry outside semantic hashes. Preserve observability when optimizing. Benchmark workload changes and label their limits.

## Delivery

Check the checkout before editing. Implement the smallest end-to-end behavior that completes the assigned task. Run relevant acceptance examples and tests. Prefer stable Rust, workspace lints, rustfmt, Clippy and reproducible builds. Record actual checks and missing environments. Update docs/progress.md with a demonstration and the next unblocked task. Resolve routine design details locally and document consequential choices in docs/decisions/.
