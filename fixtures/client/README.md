# Seat 12A client compatibility

The development build uses one synthetic account, a single purchasable 12A itinerary and one durable order key. The separate World adapter runs the P2 writer and fake provider. Supply the server seed `remote` to let another traveler buy the same seat first. The Lab timeline uses the P1 fixture independently. No credentials or client-provided confirmations are used to allocate seats.

| Boundary | Accepted | Other input |
|---|---|---|
| User action, request or reply | Version 1. IDs are nonzero canonical decimal UInt64 strings | Unsupported input cannot dispatch. Malformed simulator requests return JSON null, rejected by host codecs. |
| Snapshot | Empty starts a new session. Version 1 with seat 12A migrates to a selected draft. Version 2 carries revision, logical stage, draft, connectivity, confirmed flag and pending action. | Unknown or inconsistent state opens the unsupported screen. Preserve the original snapshot until explicit account recovery. |
| Recovery | Resume pending work by querying first. Only an authoritative missing decision on an unconfirmed purchase can reissue its original key. | A conflicting read after confirmation remains unresolved. Account recovery requires an explicit simulated sign-in. |

Run `python3 scripts/contract.py` after editing the Rust contract, then review the generated diff and the two hand-authored coverage files. Run `python3 scripts/contract.py --check` to verify drift. The native tests visit each stage and check the allowed effect for each intent. Inapplicable actions preserve the current flow. Background emits no external effect. Local loss clears the draft and requires sign-in. Each revision is a string and each snapshot stores one outstanding effect at most.

Run `cargo run --locked -q -p meridian-lab --bin trace` for the normalized lost-response sequence. The synthetic authority is persisted separately. Only the purchase reply is discarded. On resume the client reads the existing order, then applies the confirmed reply. The passenger library depends on the application core and codecs only. The Lab library is exclusively for development.
