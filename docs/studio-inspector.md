# Studio checkout inspection

Run these from the repository root with the P3 Rust, Swift, SQLite, Node, WASM and Python Playwright toolchains. Set `CHROMIUM` to an existing browser executable if necessary.

```sh
bash scripts/build-lab.sh
bash clients/apple/test-host.sh
python3 scripts/studio_inspector.py
python3 scripts/studio_inspector_test.py
```

The runner sends a single sequence of intents to two independent, synthetic P3 worlds. Each client selects 12A, buys with the reply dropped, recreates its host against the same local storage, and resumes. Swift runs through UniFFI and SQLite. Chromium runs through WASM and IndexedDB. Both emit committed screens, including intermediate transitions the UI might never display.

The version 1 report lists five frames for `booking.checkout.lost-response`. The stages should be selected, pending, unknown, pending and confirmed. The first pending screen requests purchase. The second queries the original string key. The runner checks both against independent expectations and compares decoded snapshots, drafts, stages, requested effects and the booking action derived from each presentation. Demo controls for injected failures and local data loss are excluded. Raw snapshots stay out of the report.

The first difference fails the command with the story, one-based frame and field. The negative tests inject early and late differences, a missing frame, hidden snapshot drift and shared recovery errors.

This slice compares completed traces. Restart recreates the session host within one process. The next step is to correlate live TCA and browser observations with session, generation and sequence identifiers, then pause before dispatching another intent on divergence. Native SwiftUI rendering, app termination and video synchronization still require validation on macOS.
