# Policy Lab · Who gets home sooner?

Start the [local gallery](booking-lab.md) and open [Policy Lab](http://127.0.0.1:8080/?view=studies). Choose Storm recovery. Filter to SEA–DTW–JFK, follow party 1 and then party 2, and inspect their source records. Reset group filters if needed. Select the baseline as candidate and run again to see zero change.

These are controlled synthetic comparisons. The schedule and traveler records are inputs, each branch is simulated, and the proposed effect is a hypothesis. The report covers the checked-in manifests only. Editing the candidate creates a new comparison. No annual inference is supported.

## Results

Each manifest specifies eight paired seeds, 1 through 8. Finish all eight at each sensitivity. Compute candidate minus baseline within each seed, then report the mean, sample variance and standard error of the mean across seeds. Never pool sensitivity settings. [Machine-readable results](evidence/studies.json) include input hashes, variance in squared source units, ranges and guardrail results. The fixed storm and upgrade inputs produce zero variation across seeds. That says nothing about how other storms or passenger mixes would behave.

### Storm recovery

[Joint assignment](../fixtures/rebooking.json) reduces total passenger delay from 11,805 to 9,210 minutes. Overnight passengers fall from eight to six. There are no household splits or passengers stranded over 24 hours. Recovery cost stays at $970 and the 95th percentile stays at 1,440 minutes.

Greedy recovery gives solo party 1 a seat on 3701. The remaining seat cannot accommodate both members of party 2. Joint assignment keeps those two together on 3701, reducing each delay from 1,440 to 135 minutes. Party 1 moves to 4302 and loses 1,305 minutes. The aggregate improvement hides that loss. Review displacement limits before testing a broader rollout.

### Upgrades

[Increasing the tenure weight](../fixtures/upgrades.json) from one to eight changes the three recipients from IDs 1, 3 and 6 to 2, 4 and 7. The same eight travelers are eligible, with lower ID breaking ties. Recipient tenure rises from 6 to 29 combined years. Their combined spend falls from $8,900 to $3,200 and recent segments drop from 29 to 18. The allowed drop is five. Reject this setting. Retention is unmeasured.

### Pricing

[Protect four of twelve seats](../fixtures/pricing.json) on DTW–SEA instead of zero. Close the $300 fare when remaining seats reach the threshold. The $375 fare remains available while seats last. Sixteen early and eight late shoppers can choose again under changed prices. The synthetic stage length is 1,927 miles.

| Willingness to pay | Baseline revenue | Candidate revenue | Mean change | Standard error | Mean seats sold, candidate |
|---|---:|---:|---:|---:|---:|
| 80% | $1,753.13 | $1,753.13 | $0 | $0 | 5.625 |
| 100% | $3,600 | $3,478.13 | −$121.88 | $179.81 | 10.875 |
| 120% | $3,600 | $3,712.50 | +$112.50 | $100.22 | 11.5 |

Amounts round independently after averaging. At 100%, mean late sales rise from zero to 2.25 and competitor spill falls from 8.5 to 8.125. The loss of 1.125 filled seats exceeds the one-seat limit. The sign of the revenue effect depends on willingness to pay. Do not adopt this setting on this evidence.

## Reproduce

Use the gallery prerequisites, Python Playwright and Chromium. The browser handles up to 16 seeds locally. For larger batches use up to eight native workers and 1,024 seeds. Create the cancellation file during execution to stop without publishing a partial result. Choose a fresh output path. Use **Open batch** in the gallery to inspect the result.

```sh
cargo build --locked -p meridian-cli
target/debug/meridian experiment --manifest fixtures/pricing.json \
  --workers 4 --out runs/pricing.json --cancel-file runs/stop
sh scripts/build-lab.sh
python3 scripts/studies.py
python3 scripts/check-lab.py
```

Set CHROMIUM to an installed executable if needed. The study script compares serial and parallel output, runs unchanged policies, checks WASM parity, imports a 64-seed pricing batch and exercises the mobile layout. Find its screenshots and summary under target/evidence.
