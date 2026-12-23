# 0010 · Group journal commits up to eight without a deliberate wait

**Decision.** When the host adopts group commit, a single committer takes whatever is queued when the previous record finishes, up to eight commands. It writes them as one synced journal record, then applies and replies in order. It never holds an idle batch open by default. The maximum wait stays a bounded setting, at most 1 ms with a default of zero. This is still a shadow result. The P7 owner keeps writing one synced record per command until the host change and its recovery tests are reviewed, as [decision 0008](0008-capacity.md) requires.

## Evidence

`quorum group` offered seeded Poisson arrivals at 0.5, 2, 4 and 8 times this Mac's single-record rate. Arrivals never waited for replies. Three rounds rotated the policy order on identical arrivals. See [the performance notes](../performance.md#does-group-commit-hold-under-continuous-demand) and [the evidence](../evidence/group-commit.json).

- **Single record per command.** About 8 ms per synced record limited it to 119–140 commands/s. It shed 35–40% of offered commands at twice that rate, 65–69% at four times and 80–82% at eight times. Admitted commands waited about half a second.
- **Groups of up to eight.** Per-record sync time did not grow from one command to eight. At 2× and 4× the policies shed nothing, held median batches of two and four and kept p99 at 15.8–24.2 ms, apart from one 77 ms trial during host contention. At 8× nearly every batch was full, about 1,000 commands/s completed, 0–2.5% were shed and p99 reached 47–101 ms. The limit, not the wait, set that ceiling.
- **The 1 ms wait.** It did not produce larger batches. Commands arriving during the previous sync formed them. At the lowest load it raised median latency by 0.7 and 1.3 ms in two of three rounds.
- **Correctness.** In all 36 trials, the journal read back from disk matched the acknowledged log. Every online decision matched a scanning replay of that journal. Where two or more policies admitted every arrival, their journals and decisions were identical: 10 pairings, 23 runs and 17,262 scheduled commands. Deterministic simulated-clock tests fix batch sizes, deadlines, backlog closes, shedding and withdrawal. Each of five deliberate scheduler defects failed them.

## Why eight

The limit bounds record size, the number of replies waiting on one sync and apply work between replies. On this disk it allows about eight times the single-record rate. A larger limit needs its own trial, covering record size, recovery time and tail latency under saturation.

## Before updating the host

- Version a batch journal entry. Existing single-entry P7 records must load unchanged, and an older binary must reject batch records safely. Ship the reader before the writer.
- Keep record numbering contiguous and checksum the whole batch. A crash before the rename loses the batch without acknowledgment. After the rename, the replies must be recoverable through the idempotency history. Add kill tests at both points.
- Order timers and provider callbacks with commands in the same batches. Reply only after the record is durable and applied.
- Export batch size, close reason, commit time per batch and queue wait as telemetry outside semantic hashes.
- Reserve admission capacity for release, expiry and capture reconciliation, as [decision 0011](0011-admission.md) measures. Grouping raises the ceiling but does not remove it.
- Repeat the same arrivals on the intended host storage and on Linux. Leave replicated commit for an incremental replicated log. The current voters install a full prefix on every commit.

## Release and rollback

No host change is approved here. The experiment touches only the `quorum` test binary, so rollback needs no record conversion. If the host later changes, roll back by restoring single-record writes with a reader that still accepts batch records. On a correctness failure, stop the candidate, keep the failing directory and compare it with the same arrival seed.
