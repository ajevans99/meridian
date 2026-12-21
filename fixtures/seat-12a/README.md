# Seat 12A

This fixture turns [Meridian Booking Lab](https://meridian-booking-lab-405.ajevans.chatgpt.site) into a repeatable test of the first Rust implementation. It covers the one remaining sellable seat on MA405, DTW to SEA. All customers, dates and flight details are synthetic.

Run `python3 fixtures/seat-12a/check.py` from the handoff root. It checks the expected data for contradictions. Passing this check says nothing about an implementation until its outputs are compared with the fixture.

## Contract

- Feed only `inputs`, `hold_s` and `reply_s` to the system under test. All times ending in `_s` count seconds from `t0`. Maya holds at zero and starts checkout at 120. Her bank approves at `reply_s`. Her hold lasts until `hold_s`, exclusive. Checkout never extends it.
- Leo tries once at 310 and pays immediately if successful. A rejected attempt creates no order. Simulate capture as an immediate success after timely authorization. A late authorization causes one void, even when Leo has already booked. No money or external services are involved.
- Compare the ordered five observable frames to `expected_frames`. Each pair gives elapsed seconds and a key into `frames`. Assert both action outcome and state. Emit the timer observation even if it has no effect. At equality, preserve two observations at the same instant. Expiry cancels the pending order first.
- Each frame shows the state after that input settles. `effects` lists completed captures and voids only. Verify the authorization intent separately at checkout. A successful flow passes through `PENDING_CAPTURE` internally before `CONFIRMED`. Check that intermediate transition in engine tests. Null means no order exists. The seat values `open`, `held`, `maya` and `leo` denote free, held for Maya, committed to Maya and committed to Leo respectively.
- Resolve `expected_final` against `finals`. Compare capacity, order status and total financial effects. Repeat after save and restore at every frame, including between simultaneous inputs. Replay must never resubmit a payment.

The prototype supplied the event order, seat outcomes and bank timing. The fixture adds explicit order and capacity assertions for the Rust implementation. The default case is `h300-r330`. Across nine independent cases, Maya wins four and Leo wins five. Each case has one capture. Maya has five voids across the suite.

## Compare a future CLI run

Run `python3 fixtures/seat-12a/verify_run.py h300-r330 runs/base` from the handoff root. Pass the expected case explicitly. For the seven-minute fork pass `h420-r330 runs/long`. This checker reads two JSON files, leaves the run untouched and exits nonzero on the first mismatch. The runtime must never import this checker.

- `frames.json` contains an ordered JSON array with one object per observed trigger. Use the case pair’s seconds as `elapsed_s`, the frame key as `outcome`, plus the corresponding frame fields at the same level. The first frame has this shape.

```json
{
  "elapsed_s": 0,
  "outcome": "hold",
  "seat": "held",
  "maya_hold": "HELD",
  "maya_order": null,
  "leo_order": null,
  "effects": []
}
```

- `summary.json` contains the computed final fields directly at its root, using the structure of one entry in `finals`. Compute these from actual state and the ledger of completed effects.
- For this scenario, resume and fork output the complete logical timeline, including any inherited prefix. Extra diagnostic object fields are permitted. Keep event order, list lengths, scalar types and all required fields exact. Indices in errors start at one.
- This verifies the public scenario projection only. Engine tests must separately check internal transitions, journal integrity, idempotency, genuine restore, zero replay dispatch and unfamiliar inputs.
