# Studio Host · Stock simulator baseline

Run the Swift 6 lifecycle tests on Linux or macOS without Xcode simulators.

```sh
swift test --package-path tools/studio-host
```

On an Apple silicon Mac, use a trusted build from [Booking Lab](../clients/apple/README.md). The existing `clients/apple/simulator.sh` builds the simulator product and exercises its own temporary device. Run that step separately before measuring. Choose an installed iOS runtime compatible with iPhone 16 and use a fresh output directory for each sample.

```sh
xcrun simctl list runtimes available
runtime=com.apple.CoreSimulator.SimRuntime.iOS-18-5
app="$PWD/target/apple/derived/Build/Products/Debug-iphonesimulator/MeridianBooking.app"
out="$PWD/target/studio-stock-01"
swift run --package-path tools/studio-host studio-host measure "$runtime" "$app" "$out"
cat "$out/report.json"
```

For two settled process-tree footprint samples, append the absolute path of a trusted, pinned [SimSlim](https://github.com/MobAI-App/simslim) executable. Only `measure UDID` runs. Archive its revision alongside the app commit and host workload. Without it the footprint fields are absent. The CLI checks bundle identity and platform to catch mistakes. Only run trusted local inputs and keep the run directory private.

The command creates a new device, boots it headlessly, installs the simulated app and waits for its lost-reply marker. After two seconds it checks that the marker still matches and saves a screenshot. It repeats after termination and recovery. Inspect `unknown.png` and `confirmed.png` alongside the report. The marker durations measure observed app state including polling delay. They do not establish presentation latency. Swap snapshots are host-wide. This baseline has no streaming, slim profile, peak sampling or CPU measurement.

A successful report requires verified simulator deletion. After a crash, ensure no child commands are still running and recover using the original local run directory.

```sh
swift run --package-path tools/studio-host studio-host recover "$out"
```

Recovery checks the random device name and recorded UUID against the simulator inventory. Between creation and saving the UUID, only a unique exact name match can be recovered. A live run holds a lock. If identity is ambiguous, inspect the inventory manually. Never supply a downloaded lease. Stage polling is bounded, but external commands currently rely on the caller for timeouts.
