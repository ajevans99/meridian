# Run the development Lab

Use Rust 1.90, Node with npm, Python 3 and the matching wasm-bindgen CLI. Run from the repository root.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.105 --locked
sh scripts/build-lab.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory clients/web
```

Open [Seat race](http://127.0.0.1:8080/?view=seat). Step through all five frames. Compare a seven-minute hold with the default five minutes and open the branch link. [Checkout](http://127.0.0.1:8080/?view=checkout) lets you buy with a lost reply, reload, then lose the local copy and sign back in. Reset clears both simulated stores. [Explorer](http://127.0.0.1:8080/?view=explorer) accepts a P4 week explain JSON file.

## Verification

```sh
sh scripts/check.sh
python3 scripts/contract.py --check
python3 scripts/check-contract.py
python3 -m pip install playwright
python3 -m playwright install chromium
python3 scripts/check-lab.py
clients/apple/test-host.sh
```

The negative compilation test needs Swift 6 and the completed web build. The browser test accepts an optional path to a traveler-day export. It writes a trace, a screenshot and a recording into target/evidence. The host runner builds actual UniFFI bindings and links SQLite. On Linux provide SQLite headers and development libraries, setting SQLITE_PREFIX if installed outside /usr.

For iOS use an Apple Silicon Mac with Xcode, an iOS runtime and XcodeGen. Run `clients/apple/simulator.sh`. It builds device and simulator libraries, creates a temporary simulator, launches checkout, terminates after the missing reply and checks confirmation after relaunch. Inspect target/apple/recovery.mp4 and the two trace files. Device signing and a live airline backend are outside this build.
