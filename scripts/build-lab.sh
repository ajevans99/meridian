#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --locked -p meridian-lab --bin trace --bin studio
cargo build --locked --release --target wasm32-unknown-unknown --lib -p meridian-client -p meridian-lab
for name in meridian_client meridian_lab; do
    wasm-bindgen --target web --out-dir clients/web/wasm "target/wasm32-unknown-unknown/release/$name.wasm"
done
cd clients/web
npm ci --ignore-scripts
npm run studio
