# Studio capture adapter · P9.2

[StudioStream](../tools/studio-stream) implements the Swift pipe boundary for
[simbeam-control protocol 3](https://github.com/kei-sidorov/simbeam-control#run).
Run `swift test --package-path tools/studio-stream` with Swift 6. No simulator
or helper is required. The fixtures cover framing and control messages only.

## Host integration contract

1. The Mac host will pin an approved helper build, check that `--protocol`
   returns 3, then attach to its own leased UDID. Keep stderr and stdout
   separate. Drain both concurrently and enforce a host-side deadline.
2. Pass complete, size-limited stderr handshake JSON lines to `DisplayEvent`.
   Plain-text logs are separate. A cold boot can report waiting before ready.
   Coordinates use points, while encoded video dimensions use pixels.
3. On a dedicated reader thread, call `VideoFrame.read(from:)` until EOF.
   It reads exactly one framed access unit, capped at 8 MiB as a local policy.
   Discard the pipe on any read error. The helper owns H.264 encoding.
4. Capture the mailbox generation once per attachment and serialize
   `offer` and `take` calls. Write any returned command's `stdin` bytes to
   the helper. Drain only when the transport can accept a frame. The mailbox
   retains one frame and suppresses dependent deltas after a drop until a
   keyframe arrives. Monitor `discarded` for sustained congestion.
5. On reconnect, drop in-flight transport work from the previous generation,
   call `reconnect()`, and forward its command to the new helper. Do not
   display video before both the expected story revision and geometry are
   ready. A generation token alone cannot prove a frame matches a story.

The child process supervisor, geometry synchronization across pipes, WebRTC,
remote input and screenshot fallback remain to be implemented. Validate actual
capture, rotation, keyframe recovery and resource usage on Ithaca with the
selected Xcode version before enabling streaming. The helper emits frames at a
constant cadence, so dropping them in the mailbox will not pause encoding.
