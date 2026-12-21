# Meridian progress · 2026-12-21

P0 workspace and P1 Seat 12A are implemented locally. Run `sh scripts/check.sh` with Python 3 and rustup. Linux x86_64, Rust 1.90.0. Cargo formatting, Clippy with warnings denied, workspace checks and tests, direct dependency checks and the portable core WASM check passed. No iOS build or browser integration attempted.

The independent Python checker matched nine cases and 45 frames. Four wins for Maya and five for Leo. Nine captures and five voids. Changing the deadline comparison to allow equality caused the strict-expiry test to fail. The mutation was reversed. All 54 checkpoint continuations reproduced the same artifacts excluding manifest metadata. Edited checkpoint, schema and missing journal row tests all rejected invalid input.

## Example

- Five minutes, reply at 330s. At 300s Maya expires. At 310s Leo captures. At 330s Maya voids.
- Seven minutes, same reply. Leo is blocked at 310s. Maya captures at 330s.
- A local debug run took about 1.3 ms of compute and 6,836 bytes of checkpoints for five frames. This is a single illustrative measurement with no production significance.

## Limits

The deterministic bank is part of the in-process model. Replay recomputes these fixed simulated inputs and checks the saved journal, without external dispatch. Resume verifies the entire short run before loading a checkpoint. The schema supports one seat, two roles and an immediate successful capture. There is no crash-safe storage, live payment integration or server. P2 starts with multi-leg allocation and durable effect receipts.
