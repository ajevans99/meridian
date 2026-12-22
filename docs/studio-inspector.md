# Studio checkout inspection

[Linux review image](evidence/studio.png) · [Parity and inputs](evidence/studio.json) · [Protocol decision](decisions/0008-studio-barriers.md)

From the repository root use the P3 Rust, Swift, SQLite, Node, WASM and Python Playwright toolchains. Set `CHROMIUM` to an installed browser executable if needed.

```sh
bash scripts/build-lab.sh
bash clients/apple/test-host.sh
python3 scripts/check-contract.py
python3 scripts/studio_link.py
python3 scripts/studio_link_test.py
```

Set `STUDIO_INTERACTIVE=1` for a visible browser with a single step button. Automation clicks the same controls. The Linux path runs real Swift/SQLite and Chromium/WASM/IndexedDB hosts and shows Swift state alongside the captured web card. It does not run TCA.

For the paired SwiftUI and web cards, build the web Lab first and use an Apple Silicon Mac with the [simulator prerequisites](../clients/apple/README.md). The script creates a disposable device and deletes its own UDID on exit.

```sh
STUDIO_LINK=1 STUDIO_INTERACTIVE=1 bash clients/apple/simulator.sh
```

The debug simulator uses a dedicated TCA store, renders BookingCard and terminates the app before recovery. Chrome reloads the document. The controller has a five-minute timeout per input. A missing native frame times out after 30 seconds. No desktop capture, connected host or credentials are involved. The web inspector is a loopback-only test module excluded from the default TypeScript build.

## What to look for

| Generation | Frames | Visible result | Authority |
|---|---|---|---|
| 1 | 1–3 | Select 12A, buy, drop the reply. The traveler sees an unknown outcome. | One purchase already confirmed |
| 2 | 4–5 | Reopen the saved checkout, query with the original string key and confirm. | Same order, no second purchase |
| 3 | 6–8 | Rewind to selection, buy and deliver the reply. | Clean fork, one confirmed purchase |

The first mismatch stops dispatch. Inspect the printed directory under `target/studio/`. Keep `index.html` and `parity.json` together for offline review. Images are embedded in the page. The trace includes the attempted input prefix and matched rows. Replay with the same revision and command in a fresh session. Independent expectations live in the Python comparators. Raw client and World snapshots stay out of the report.

The [stage registry](../fixtures/client/stories.json) links the four live stages to frames and labels the remaining previews as visual overrides. Edit [the Rust script](../crates/lab/src/bin/studio.rs) and run `python3 scripts/contract.py` to regenerate the adapters. The mutation check requires a registry entry and exhaustive platform presentation handlers for new stages.

The original five-frame batch comparison remains available via `python3 scripts/studio_inspector.py` and `python3 scripts/studio_inspector_test.py`. It covers the ordinary P3 dispatch loops. The linked tests additionally inject duplicate commands, incompatible versions, stale replies with valid keys, an echoed render and hidden snapshot drift.
