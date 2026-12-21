#!/bin/sh
set -eu
python3 fixtures/seat-12a/check.py
python3 scripts/boundaries.py
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo check -p meridian-core --locked --target wasm32-unknown-unknown
cargo build -p meridian-cli --locked
python3 scripts/acceptance.py
