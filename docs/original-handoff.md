# Meridian Air

**A simulation-first architecture and an implementation queue for Codex.** This is a planning handoff for a fictional airline. It contains no implementation of the Rust platform. The existing [private Booking Lab](https://meridian-booking-lab-405.ajevans.chatgpt.site) illustrates the first scenario. Running the tests in this handoff does not require access to the site.

## Start here

1. Unpack this folder as the root of a new checkout. If an existing project already has agent instructions or documentation, preserve them and merge the relevant guidance deliberately.
2. Read [the architecture](../ARCHITECTURE.md) for ownership, state transitions, data, experiments and performance budgets. Use [the plan](../IMPLEMENTATION_PLAN.md) for dependencies, acceptance examples and exit gates.
3. Run `python3 fixtures/seat-12a/check.py`. This standard-library check validates frozen expectations. Use the included verify_run.py later to compare actual CLI output against the fixture.
4. Give Codex the [first assignment](../prompts/01-first-run.md). It covers P0 and P1. A short version follows.

> Read AGENTS.md, ARCHITECTURE.md, IMPLEMENTATION_PLAN.md and prompts/01-first-run.md. Implement P0 and P1 end to end in this checkout. Use the frozen Seat 12A expectations only in tests. Run all checks and the demo, record what passed, then summarize the evidence and remaining gaps.

## What to expect

Maya holds the last seat. Leo tries ten seconds after her five-minute deadline. Her bank replies another twenty seconds later. The first run should show Leo winning and Maya’s late authorization being voided. A seven-minute hold changes the winner. An exact-deadline case tests whether the engine resumes correctly between simultaneous inputs.

Use [the fixture contract](../fixtures/seat-12a/README.md) for timestamps and observations. The [original draft API](../references/meridian-api.v0.1.yaml) is a frozen input for P7. It still uses database time and lacks command-outcome lookup. Architecture §§04, 06 and 14 govern the revised runtime. Preserve the archived example as a compatibility fixture. Its 2027 two-passenger itinerary is independent of the 2024 Seat 12A scenario.

## Decision priority

The latest explicit project decisions take priority over old examples. This design replaces the prior Java and Spanner-centric reservation proposal. Rust owns all business logic and backend execution. Swift and TypeScript handle presentation and platform integration. World drives real commands with synthetic agents and providers. The initial build requires neither a real airline account nor an infrastructure deployment.
