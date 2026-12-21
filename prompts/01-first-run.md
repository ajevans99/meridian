# Codex assignment 01 · Who got 12A?

Implement phases P0 and P1 of the Meridian plan in this checkout. Begin with working code and tests. Read the local instructions and the architecture, especially §§03–07, 12–13 and 16. Preserve any existing work. Use the supplied fixture as a behavioral contract.

## Scope

- Build the five Rust workspace packages and the meridian CLI. Keep the shared client core portable. Exclude network services, cloud resources, production payment adapters, app shells, external datasets and durable distributed consensus from this assignment.
- Run the Python check before work. Model the hold, checkout, expiry and bank callback as actions on independent sessions connected to the same authority by a deterministic virtual clock. Make all times explicit. Use independent logic for any valid timing input.
- Implement the CLI operations and the exact run directory contract in plan §§02–03. Validate missing inputs, corrupted checkpoints, sequence gaps and unknown schema versions. Never overwrite the source of a replay or fork.
- Record attribution for each state change. Explain the timeline in human language. Make authority decisions and user-visible frames separately testable. Preserve intermediate order states even when several effects are displayed as one frame.
- Write tests first for strict expiry, multi-entry timestamps and one-winner safety. Test every supplied frame and final state. Prove no external effects are dispatched during replay. Check duplicate callbacks, a refused seat request and immutability of the baseline on a fork.
- Use deterministic effect and ID allocation. A fork starts before the hold and regenerates scheduled expiry. Resume starts from the recorded queue. Replay consumes the journal and checks outcomes. Never inject both a recorded result and a newly scheduled copy.

## Evidence

Run the commands in plan §§01 and 03. Emit the projection defined in fixtures/seat-12a/README.md and use verify_run.py on all nine runs. Compare all 45 visible frames independently of the simulator. Produce the default outcome, its seven-minute alternative and a restored trace at the expiry tie. A test should fail on deliberate equality-rule reversal. Revert that mutation before delivery. Run non-fixture examples as well.

Record a concise transcript, platform coverage, runtime and limitations in docs/progress.md. Leave a clean path for P2. Do not claim unexecuted checks or proceed to cloud or full-year work in this assignment.
