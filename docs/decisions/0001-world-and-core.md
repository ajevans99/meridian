# 0001 · Run the airline in virtual time first

Use stable Rust 1.90 and edition 2024 for a unified compiler baseline. One synchronous owner decides every mutation. World supplies ordered inputs and simulated payment responses. The client core only sees actions and receipts. The CLI owns files and telemetry. A phase-one checkpoint captures each settled root input including any immediate fake payment callbacks. No host can dispatch a live payment.

Keep the first scenario to one seat and one purchase attempt per traveler. Use whole seconds from the fixture epoch. Pin the schema and digest encoding to this implementation. Introduce real storage, production effect identities and itinerary transactions in P2 before sharing a writer across processes.
