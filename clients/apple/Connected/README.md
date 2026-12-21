# Reopen a connected checkout

The Connected library runs on iOS 17+, macOS 13+ and Linux with Swift 6. It is a standalone network adapter for the synthetic DTW–SEA fixture. The existing Booking Lab app stays isolated from this connected runtime.

Use one BookingSession per journal. In an app, keep the journal in Application Support. Pass the same path and local authority port across launches. A real phone's loopback address points at the phone, so run the demo on the simulator or host with a local runtime. The sole caller is the synthetic demo-a account. Use a fresh journal and fresh authority directory for each demonstration.

From this directory run `swift test` and `swift build`. With a fresh runtime on port 8181 configured with `--crash-after checkout`, run the first command. Restart the server on the same port and storage directory without the crash switch, then run the second command in a new process.

```sh
.build/debug/connected-smoke start 8181 /tmp/meridian-checkout.json
.build/debug/connected-smoke resume 8181 /tmp/meridian-checkout.json
```

The first process reserves seat 12A and submits checkout. Each request has a new UUID. The adapter atomically replaces and synchronizes the journal before dispatch. It sends the same UUID as the command ID and Idempotency-Key. The file only holds the latest synthetic intent. A transport interruption leaves that intent unresolved.

The second process validates the stored command and looks up its original receipt. It queries the current booking separately until the authority confirms the order. Both reads bypass the local URL cache. This demonstration never resubmits a purchase. If the host confirms a missing receipt, an app may explicitly choose `resume(retryMissing: true)` to send the identical recorded command to that same authority. Overload, rejection, unauthorized access and conflicting IDs surface as distinct errors. A conflict never triggers automatic retry.

The tests cover interrupted dispatch, recovery by ID, exact replay on an explicit retry, malformed journals, wrong booking IDs, stale revisions and terminal conflicts. The smoke test covers process termination. Power loss during filesystem metadata updates is outside this demonstration.
