# Studio Stream · P9.2

Run from a trusted local macOS 13+ GUI login with Swift 6, Python 3.12,
Xcode and the stock iPhone 16 simulator runtime. Never run the interactive
service in CI, a public PR checkout or a connected build. No listener needs
forwarding. Use a browser on the same Mac. The server captures only the
owned simulator via its UDID.

Build the debug simulator Booking Lab from this revision (see
[Apple instructions](../clients/apple/README.md)). The menu accepts a
local configuration file with absolute paths. Pin the independently reviewed
simbeam-control binary by SHA-256. The protocol reference evaluated here was
[904a08b](https://github.com/kei-sidorov/simbeam-control/tree/904a08b9d8a2f9e73ae07c244ed7aa1a3d865b59).
Missing or mismatched helpers leave screenshots and scripted actions available.

```json
{
  "app": "/absolute/path/to/Debug-iphonesimulator/MeridianBooking.app",
  "runtime": "com.apple.CoreSimulator.SimRuntime.iOS-18-5",
  "helper": "/absolute/path/to/simbeam-control",
  "sha256": "replace-with-approved-lowercase-digest"
}
```

```sh
cd tools/studio-stream
python3.12 -m venv .venv
.venv/bin/pip install -r requirements.txt
./studio.sh /absolute/path/to/local.json
```

Choose **Pair local browser** from the iPhone menu. The link expires after
60 seconds or one use. The tab expires after 15 minutes including reconnects.
A reload reclaims the tab once its old connection closes. A duplicated tab is
refused while the original stays open.
Pair again to observe. Release and take control to transfer input. Focus
resumes the selected checkpoint. Saved screenshots can be browsed without a device. Story buttons discard current changes and
start clean. **Restore · recover** selects 12A, loses the purchase reply,
terminates and resumes the same synthetic world. Click video before typing.
HID keys follow the simulator keyboard layout. Protocol 3 has no cancel
command, so cancellation releases the last point and can complete a tap.
Rotation follows the helper’s new display handshake.

No visible viewers stops encoding. Two minutes without controller input
saves a checkpoint and deletes the owned device. Stop ends the service.
Images and local SQLite copies live under
`~/Library/Application Support/MeridianStudio`. Keep this directory private.
The process lock and random lease identify an abandoned device on restart.
A failed cleanup leaves the lease for retry. Resource rows show PID, CPU
percent and RSS in MiB separately for service, helper and bridge. They do
not measure the simulator process tree or physical footprint.

## Synthetic checks

Use Chromium and FFmpeg with libx264. The tests look for a system
`chromium` executable or Playwright’s installed Chromium. From the package
directory, use the Python environment above.

```sh
swift test
.venv/bin/pip install playwright
cd host
STUDIO_ARTIFACT="$HOME/studio-fallback.png" ../.venv/bin/python -m unittest -v
```

The WebRTC test sends an FFmpeg test pattern through the protocol fixture
and Swift bridge into an aiortc receiver. A separate Chromium test checks
pairing, role enforcement, screenshot fallback and reload. To check the full
browser path on a host that permits local WebRTC UDP, run
`../.venv/bin/python probe_browser.py` from `host`. This probe requires a
decoded video frame before testing keyboard input, helper crash and reload.
It needs no simulator or app. See [the transport decision](decisions/0008-studio-stream.md).

## Required Mac verification

Record macOS, Xcode build, runtime, app and helper digests for each run.
No Xcode version has passed this matrix yet. On each candidate, exercise
all four scripts, verify the recovery stage and one authoritative purchase,
drag, cancel, type, rotate, reload, hide all tabs and kill only the leased
capture helper. Compare a second observer with the controller. Check a
bad digest and the saved image after idle expiry. Verify with
`xcrun simctl list devices -j` that Stop and idle expiry remove only the
leased UDID. Repeat after interrupting the service. Collect P9.1 stock
measurements separately before selecting profiles or a pool size.
