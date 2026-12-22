# Local quorum recovery drill

Can an interrupted checkout on SEA–DTW–JFK produce a second charge or sell a seat twice? The [drill](../crates/runtime/src/bin/quorum.rs) uses three local voter processes and the same airline Writer and synthetic provider as the connected host. It destroys the active voter's process after the fake processor persists a capture but before the callback. The driver retains a stale in-memory leader to try to violate the fence.

## Run a restoration exercise

Use an empty output path on a Linux development filesystem supporting advisory locking, atomic rename and directory sync. No external service is contacted.

```sh
cargo test --locked -p meridian-runtime --test failover
cargo build --release --locked -p meridian-runtime --bin quorum
mkdir -p runs
taskset -c 0-5 target/release/quorum drill runs/recovery-01
```

Adapt CPU affinity to your host. The drill keeps the three directories and fake effect receipts for inspection. Never aim it at a real authority journal. The workspace integration test creates a new directory and removes it after success. A nonzero exit preserves the failing fixture for diagnosis.

## What survives

The driver controls leader ballots and reachability explicitly. A voter stores its maximum promised ballot, last accepted ballot and entire accepted prefix in one versioned checksummed image. Each durable update stages, syncs, renames and syncs the directory before replying. A ballot may extend its own value only by appending. A new ballot must first obtain two distinct promises, adopt the highest accepted ballot with the longest prefix in that ballot, and reinstall on a majority. A majority intersects every previous majority. The driver serializes all attempts and never reuses a ballot. A partial proposal leaves its original leader unable to continue.

A fresh read requires two confirmations of the active ballot and applied length. Mutation and fake dispatch require the same fence. Each command includes the assigned key and tick. Quorum acceptance precedes application and return of the decision, including business rejections. Every replacement leader reconstructs the Writer by replay, including the pending effect and receipt state. A repeated capture uses the same order and effect key.

This is a controlled quorum test implementation. There is one scheduler, blocking private pipes and a shared host filesystem. Voters are separate OS processes. There is no automatic failure detector, independent host loss, arbitrary message scheduling, production membership protocol or live connector. Reads and effect checks assume the serial controller. Installing a full prefix tests atomic snapshot replacement without bounding replay cost. Evaluate a maintained consensus implementation with a real log and compact snapshots before integrating replication into the service.

## Recorded timeline

The [machine-readable trial](evidence/recovery.json) starts the fault clock after the first three decisions have committed. Relative times below are rounded. They include explicit node termination and the controlled election, excluding any real failure detection delay.

| Time after loss | Observation |
|---|---|
| 0 ms | A's processor result was durable. The booking still awaited the capture callback. |
| 17.9 ms | B committed a fresh two-leg hold with B and C. |
| 32.7 ms | B refused the duplicate claim and released the temporary hold. |
| 39.1 ms | The repeated provider request returned the original result and the writer confirmed. |
| 55.4 ms | The old leader failed read, dispatch and write attempts. An isolated leader could not read or mutate. |
| 63.3 ms | A died during a half-written snapshot and reopened its previous good image. |
| 71.2 ms | A installed a 1,189-byte replacement and restarted in 7.87 ms. |
| 109.8 ms | Injected storage-full errors on two voters stopped acknowledgment. An interrupted election left one minority proposal, later replaced. |
| 163.4 ms | All three voters restarted. Nine acknowledged decisions survived, both live bookings held distinct seats on both legs, and one capture and one confirmation remained. |

These are individual local observations. The storage fault returns the storage-full error before writing, without filling a real disk. An unavailable majority must yield an unresolved outcome. A minority proposal can survive a later election or disappear. Always reconcile by the original intent identifier.

## Operator response

| Symptom | Contain and restore | Evidence before resuming |
|---|---|---|
| Election or link loss | Freeze mutations and effects. Establish two healthy sources and a higher ballot. Reconcile uncertain commands. | Fresh majority read, acknowledged prefix, prior leader fenced on read, dispatch and write. |
| Disk full or interrupted transfer | Fence the affected voter. Restore space. Reopen the last complete image, obtain a current snapshot from the active quorum and retry publication. Never select a partial staging file. | Validate version and checksum, restart, compare the full log, watermark and both itinerary legs. |
| Missing provider reply | Keep checkout pending. Inspect the committed effect and reconcile the same provider key from the current owner. | Exactly one processor record, a matching confirmed order and no unaccounted pending effect. |
| Inconsistent prefix or duplicate seat | Stop the drill. Preserve all three voter directories and receipts. Compare the earliest divergent decision. | Block rollout until a repeatable reproducer passes the invariant checks. |

The connected P7 process still uses its own single-node journal. Its [recovery instructions](connected.md) apply to that format. The cluster images are intentionally separate.
