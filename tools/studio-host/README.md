# P9.1 · Studio Host on a Mac

Use a dedicated, idle, self-hosted Apple Silicon Mac with Xcode, an installed iOS runtime, Swift 6 and a trusted **simulated** Booking Lab build. Keep Simulator.app closed. Use an isolated local account without signed-in services or personal data. Keep SIP, Gatekeeper, sandboxing and other host protections enabled. Never run a config, app, tool or profile from an untrusted PR. Config paths select executable code. No hosted CI, connected service, external viewer, payment or production credential is involved.

## Prepare once

From the repository root, build the P3 simulator app using the reviewed local Apple build process. The expected product from `clients/apple/simulator.sh` is `target/apple/derived/Build/Products/Debug-iphonesimulator/MeridianBooking.app`. Use the same immutable build throughout. Confirm the revision, build mode and source before running. The bundle and platform checks alone cannot authenticate a build.

Use a dedicated environment with Python 3.12, Node 24.15+ and npm 10+, Go 1.26 and the pinned tools below. Set `SIMSLIM_SRC` to a reviewed checkout of https://github.com/MobAI-App/simslim. The example pins are reproducibility inputs pending Mac validation.

```sh
export APP="$PWD/target/apple/derived/Build/Products/Debug-iphonesimulator/MeridianBooking.app"
mkdir -p runs
export OUT="$PWD/runs/studio-$(date +%Y%m%d-%H%M%S)"
cd tools/studio-host
swift build -c release
python3.12 -m venv .venv
. .venv/bin/activate
pip install playwright==1.62.0 psutil==7.2.2
playwright install chromium
export APPIUM_HOME="$VIRTUAL_ENV/appium"
npm install --prefix "$VIRTUAL_ENV" appium@4.1.0
export PATH="$VIRTUAL_ENV/node_modules/.bin:$PATH"
appium driver install xcuitest@13.11.1
(cd "$SIMSLIM_SRC" && test "$(git rev-parse HEAD)" = 2af789335647610570bf1521e45a415b29f863ac &&
  test -z "$(git status --porcelain)" && go build -o "$VIRTUAL_ENV/bin/simslim" ./cmd/simslim)
xcrun simctl list runtimes available
appium --address 127.0.0.1 --port 4723 >"$OUT-appium.log" 2>&1 &
server=$!
```

Keep this shell and its environment. Check the server log for successful startup and the XCUITest driver. Use only this dedicated loopback instance. Do not enable relaxed security. If Xcode or automation requires bypassing protections, stop and record the blocker.

## Run

Set `RUNTIME` to the exact installed iOS identifier. For an unknown runtime, use only the original stock smoke check. It has no UI driver or browser dependency.

```sh
host=.build/release/studio-host
"$host" measure "$RUNTIME" "$APP" "$OUT-smoke" "$VIRTUAL_ENV/bin/simslim"
```

Slim is opt-in. Independently set `VERIFIED_RUNTIME` from the local operator's approved SimSlim compatibility record for this Xcode, runtime build and profile. No runtime is certified by this repository. An empty or mismatched value blocks the matrix. A changed build or failed story requires requalification. Keep stock for release evidence. Schedule one matrix at a time, record actual CI overlap, and stop if capacity becomes tight.

```sh
cat > "$OUT-config.json" <<JSON
{
  "version": 1,
  "runtime": "$RUNTIME",
  "verifiedRuntime": "$VERIFIED_RUNTIME",
  "app": "$APP",
  "simslim": "$VIRTUAL_ENV/bin/simslim",
  "profile": "$PWD/slim.json",
  "probe": "$PWD/probe.py",
  "python": "$VIRTUAL_ENV/bin/python",
  "repetitions": 2,
  "ciOverlap": "none, dedicated window",
  "network": "local Playwright pipe, Appium on loopback, no shaping"
}
JSON
"$host" matrix "$OUT-config.json" "$OUT" && python probe.py summary "$OUT" > "$OUT.csv"
kill "$server"
```

Use simple absolute paths without JSON metacharacters. The minimum two rounds create eight fresh iPhone 16 devices sequentially. Round one runs stock off, stock on, slim off, slim on. Even rounds reverse that order. SimSlim applies and verifies the preserved profile only on slim UDIDs. Every cell requires normal memory pressure. The tool rechecks Xcode, runtime build, tool versions and content digests around the experiment. Save `git rev-parse HEAD`, `swift --version`, `node --version`, build mode, capacity and actual competing jobs alongside the run.

## Read the evidence

- Require exit zero, `COMPLETE`, all cells in `matrix.json` and no leases. Inspect `pins.json`, `config.json`, `profile.json` and each cell's `report.json`, PNGs, `samples.jsonl` and `evidence.json`. Keep raw outputs local. Publish a redacted table of individual runs with counts, conditions and omissions. Compare identical stream modes against stock before discussing savings.
- Boot duration includes slim application. Cold timings include the scripted select-12A and lost-reply waits. The app records unknown, is terminated, then restores confirmed. The probe checks the SQLite snapshots and the synthetic world's single confirmed decision, enabled buttons and visible accessibility labels. It compares digests at each matching checkpoint to the first stock run of that stream mode. Inspect both PNGs for rendering differences. These checks cannot establish payment counts outside the synthetic world or replace a VoiceOver review.
- After a 60-second confirmed idle interval, five local-loss and demo-sign-in pairs exercise ten warm transitions in the running app. Warm times cover Appium action through target detection. Launching Settings backgrounds Booking Lab. The keyboard check enters Meridian12A into simulator Settings search because Booking Lab has no text field. Resume must show confirmed 12A again. Use English, default text size and a runtime exposing that search field. A missing element, drift or failed lifecycle check invalidates the run and stops further slim trials.
- Sampling starts after install and helper startup. SimSlim reports launchd_sim tree physical bytes and decaying CPU percent, which may exceed 100. Samples follow approximately one second after the previous read and at settled checkpoints. Peak is the largest observation and excludes boot, teardown and between-sample spikes. Helper physical bytes cover the probe and descendants, including Chromium when on. The external Appium server and Swift supervisor are excluded. Never add RSS. Pressure is the Darwin level, swap delta is signed host-wide change from probe baseline, and encoder utilization is unavailable for this PNG path.
- Streaming uses live UDID-only PNG captures at two requested frames per second over a local Playwright binding. Busy ticks count as dropped. Bytes count base64 payload only. Idle and active intervals include actual elapsed milliseconds. Browser performance.now measures launch request through a fresh painted lost-reply frame and each scripted input through a fresh frame after the target appears, including automation, decode and two animation callbacks. This is a paint proxy, with nearest-rank p50/p95 and sample counts. Off has no browser metrics. No H.264, WebRTC, WAN, human reaction or pool capacity claim follows.

## Recover and test

After interruption stop the dedicated server and wait for the child to exit. Find `lease.json` under the run and invoke `"$host" recover "$OUT/1-stock-off"` with the actual cell directory, or the smoke directory. Recovery takes the same lock and checks the exact random name and recorded UDID. A crash during create may leave only the unique token. On ambiguity or rename, leave the device untouched for review. Verify the recorded UDID is absent with `xcrun simctl list devices -j`. Never delete by prefix or reset other devices. Keep partial runs separate and restart in a new directory.

From this directory run `swift test` and `python3 -m unittest -v`. Set `STUDIO_CHROMIUM` to a trusted Chromium executable to include the optional synthetic viewer test with Playwright. These tests need no simulator. Mac measurements, keyboard behavior, pressure access, browser capture and actual cleanup still require a dedicated Mac trial.
