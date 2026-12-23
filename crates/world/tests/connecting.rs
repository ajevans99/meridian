use Effect::*;
use Input::*;
use Outcome::*;
use Reject::*;
use meridian_world::connecting::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

fn send(w: &mut Writer, key: Id, input: Input) -> Status {
    w.apply(event(key, 0, input)).unwrap().unwrap()
}
fn started() -> Writer {
    let mut w = network(7, 2);
    send(&mut w, 1, Reserve(example(), Tick(10)));
    send(&mut w, 2, Checkout(1));
    w
}
fn report(e: Effect, o: Outcome) -> Input {
    Report(ActionId(1, e), o)
}
#[test]
fn contention() {
    let p = contenders();
    assert_eq!((p.attempts, p.replayed, p.allocated), (10000, 20, [20, 20]));
}
#[test]
fn staging_and_receipts() {
    let mut w = network(7, 2);
    let mut duplicate = example();
    duplicate.legs[0].claims[1].1 = "12A".into();
    let mut stale = example();
    stale.price_version = 2;
    let mut local = example();
    local.legs.pop();
    local.to = "SEA".into();
    for (i, (t, r)) in [
        (duplicate, InvalidSeat),
        (stale, PriceChanged),
        (local, Journey),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(w.apply(event(i as Id, 0, Reserve(t, Tick(10)))), Err(r));
        assert!(w.bookings().is_empty());
    }
    let mut short = network(7, 1);
    assert_eq!(
        short.apply(event(1, 0, Reserve(example(), Tick(10)))),
        Err(Short(resource(2)))
    );
    assert_eq!(short.used(resource(1)), 0);
    let request = event(10, 0, Reserve(example(), Tick(10)));
    let receipt = w.apply(request.clone()).unwrap();
    assert_eq!(w.bookings()[&10].trip, example());
    assert_eq!([7 - w.used(resource(1)), 2 - w.used(resource(2))], [5, 0]);
    assert_eq!(w.apply(event(10, 11, Release(10))), Err(KeyConflict));
    assert_eq!(
        w.apply(event(11, 0, Reserve(example(), Tick(5)))),
        Err(SeatTaken)
    );
    send(&mut w, 12, Release(10));
    assert_eq!(w.apply(request), Ok(receipt));
    assert_eq!(w.used(resource(1)), 0);
    let mut three = example();
    three.to = "SIN".into();
    three.legs.push(Segment {
        leg: resource(4),
        layout: 1,
        claims: vec![],
    });
    send(&mut w, 13, Reserve(three, Tick(10)));
    assert_eq!([1, 2, 4].map(|i| w.used(resource(i))), [2; 3]);
}
#[test]
fn disruptions_keep_the_unaffected_seats_until_atomic_swap() {
    for replacement in [None, Some(layout(2, 1))] {
        let mut w = network(7, 2);
        let mut t = example();
        t.legs[1].claims.push((Passenger(1), "12A".into()));
        send(&mut w, 1, Reserve(t, Tick(10)));
        send(&mut w, 2, Checkout(1));
        send(&mut w, 3, report(Authorize, Success(1)));
        send(&mut w, 4, report(Capture, Success(2)));
        let r = resource(2);
        let expected = if replacement.is_some() { 1 } else { 2 };
        w.apply(event(5, 0, Change(r, replacement))).unwrap();
        assert_eq!(w.deficit(r), expected);
        assert!(w.bookings()[&1].trip.legs[1].claims.is_empty());
        assert_eq!(
            w.apply(event(6, 0, Reserve(trip(&[3]), Tick(9)))),
            Err(Stopped)
        );
        assert_eq!(w.apply(event(7, 0, Rebook(1, example()))), Err(Stopped));
        assert_eq!(w.displaced(r), vec![(1, Passenger(1)), (1, Passenger(2))]);
        assert_eq!(w.bookings()[&1].trip.legs[0], example().legs[0]);
        let mut next = example();
        next.legs[1].leg = resource(3);
        send(&mut w, 8, Rebook(1, next));
        assert!(w.displaced(r).is_empty());
        assert_eq!([1, 2, 3].map(|i| w.used(resource(i))), [2, 0, 2]);
        assert_eq!(w.bookings()[&1].payment, Some(2));
    }
}
#[test]
fn auth_timeout_late_success_and_void() {
    let mut w = started();
    assert_eq!(
        send(&mut w, 3, report(Authorize, Unknown)).order,
        Some(Order::PaymentReview)
    );
    w.apply(event(4, 10, Timer)).unwrap();
    assert_eq!(w.used(resource(1)), 0);
    assert_eq!(w.pending().next(), Some(ActionId(1, Authorize)));
    for key in [5, 6] {
        let status = w
            .apply(event(key, 10, report(Authorize, Success(3))))
            .unwrap()
            .unwrap();
        assert_eq!(
            status,
            Status {
                hold: Some(Hold::Expired),
                order: Some(Order::Cancelled),
                pending: Some(Void)
            }
        );
    }
    w.apply(event(7, 11, report(Void, Success(4)))).unwrap();
    assert!(w.pending().next().is_none());
}
#[test]
fn decline_compensation_and_reordered_results() {
    let mut w = started();
    assert_eq!(
        send(&mut w, 3, report(Authorize, Failure)).hold,
        Some(Hold::Released)
    );
    assert_eq!(w.used(resource(2)), 0);
    let mut w = started();
    assert_eq!(
        w.apply(event(3, 0, report(Capture, Success(1)))),
        Err(UnexpectedReport)
    );
    send(&mut w, 4, report(Authorize, Success(2)));
    for k in [5, 6] {
        assert_eq!(
            send(&mut w, k, report(Capture, Failure)).pending,
            Some(Void)
        );
    }
    assert_eq!(w.used(resource(2)), 0);
    send(&mut w, 7, Reserve(example(), Tick(12)));
    assert_eq!(
        w.apply(event(8, 0, report(Capture, Success(1)))),
        Err(Conflict)
    );
    assert!(w.conflicts().contains(&ActionId(1, Capture)));
    assert_eq!(w.bookings()[&1].status.order, Some(Order::Cancelled));
    assert_eq!(w.used(resource(2)), 2);
}
#[test]
fn lost_reply() {
    let mut w = started();
    send(&mut w, 3, report(Authorize, Success(1)));
    let mut bank = Provider::default();
    let a = ActionId(1, Capture);
    assert_eq!(bank.execute(Call(a, Unknown)), Unknown);
    assert_eq!(bank.query(a), None);
    bank.execute(Call(a, Success(42)));
    send(&mut w, 4, report(Capture, Unknown));
    for k in 10..13 {
        w.apply(event(k, k, Timer)).unwrap();
        assert_eq!(w.used(resource(2)), 2);
    }
    assert_eq!(project(&w.bookings()[&1]).order, Some(Order::PaymentReview));
    assert_eq!(w.alerts(5, 90000), (vec![1], true));
    assert_eq!(bank.execute(Call(a, Failure)), Success(42));
    for k in [13, 14] {
        w.apply(event(k, k, Report(a, bank.query(a).unwrap())))
            .unwrap();
    }
    assert_eq!(w.bookings()[&1].payment, Some(42));
    assert_eq!(w.alerts(0, 0), (vec![], false));
    assert!(w.pending().next().is_none());
}

#[test]
fn price_lock_survives_a_catalogue_change() {
    let mut w = network(7, 7);
    send(&mut w, 1, Reserve(example(), Tick(10)));
    w.apply(event(
        2,
        0,
        Reprice {
            path: vec![resource(1), resource(2)],
            version: 2,
            unit_cents: 51000,
        },
    ))
    .unwrap();
    assert_eq!(
        w.apply(event(3, 0, Reserve(trip(&[3]), Tick(10)))),
        Err(PriceChanged)
    );
    assert_eq!(w.bookings()[&1].trip, example());
    send(&mut w, 4, Checkout(1));
    let mut fresh = trip(&[3]);
    fresh.price_version = 2;
    fresh.cents = 51000;
    send(&mut w, 5, Reserve(fresh, Tick(10)));
    assert_eq!(w.used(resource(2)), 3);
}
proptest! {
 #[test]
 fn interleavings(ops in prop::collection::vec((0u8..12,0usize..8,0u8..4),1..120)){
     check_trace(ops)?;
 }
}
fn check_trace(ops: Vec<(u8, usize, u8)>) -> Result<(), TestCaseError> {
    let mut w = network(7, 3);
    let mut now = 0;
    let mut ids = vec![];
    let mut history = vec![];
    for (i, (op, slot, delay)) in ops.into_iter().enumerate() {
        let key = i as Id + 1;
        now += u64::from(delay);
        let id = ids.get(slot % ids.len().max(1)).copied().unwrap_or(0);
        let input = match op {
            0..=2 => {
                let mut t = trip(&[key as u32]);
                t.legs[0].claims.push((
                    Passenger(key as u32),
                    format!("12{}", (b'A' + (slot % 5) as u8) as char),
                ));
                Reserve(t, Tick(now + 15))
            }
            3 => Release(id),
            4 | 5 => Checkout(id),
            6..=9 => Report(
                ActionId(id, if op < 8 { Authorize } else { Capture }),
                match delay {
                    0 => Failure,
                    1 => Unknown,
                    _ => Success(id),
                },
            ),
            10 => Report(ActionId(id, Void), Success(id)),
            _ => Timer,
        };
        let e = event(key, now, input);
        let result = w.apply(e.clone());
        if result.is_ok() && matches!(e.input, Reserve(..)) {
            ids.push(key)
        }
        history.push((e, result));
        let (prior, decision) = &history[slot % history.len()];
        prop_assert_eq!(w.apply(prior.clone()), *decision);
        let mut seats = BTreeSet::new();
        let mut live = 0;
        for b in w.bookings().values() {
            let s = b.status;
            if s.order == Some(Order::Confirmed) {
                prop_assert!(b.payment.is_some() && s.pending.is_none());
            }
            if matches!(s.hold, Some(Hold::Held | Hold::Authorizing)) {
                prop_assert!(b.until > Tick(now));
            }
            if matches!(s.hold, Some(Hold::Expired | Hold::Released))
                || s.order == Some(Order::Cancelled)
            {
                continue;
            }
            live += 1;
            prop_assert_eq!(b.trip.legs.len(), 2);
            prop_assert!(seats.insert(&b.trip.legs[0].claims[0].1));
        }
        prop_assert!(live <= 3);
        prop_assert_eq!([1, 2].map(|r| w.used(resource(r))), [live; 2]);
    }
    Ok(())
}
fn route(path: &[u32], party: &[u32], seat: Option<String>) -> Trip {
    let mut t = Trip {
        from: "DTW".into(),
        to: if path.contains(&4) { "SIN" } else { "HND" }.into(),
        party: party.iter().copied().map(Passenger).collect(),
        legs: path
            .iter()
            .map(|&i| Segment {
                leg: resource(i),
                layout: 1,
                claims: vec![],
            })
            .collect(),
        price_version: 1,
        cents: 50000 * party.len() as u64,
    };
    if let Some(seat) = seat {
        t.legs[0].claims.push((Passenger(party[0]), seat));
    }
    t
}
proptest! {
 #[test]
 fn indexed_shadow(ops in prop::collection::vec((0u8..20,0usize..8,0u8..6),1..120), switch in 0usize..120){
     check_shadow(ops, switch)?;
 }
}
/// The indexed candidate must match the scanning writer on every decision.
fn check_shadow(ops: Vec<(u8, usize, u8)>, switch: usize) -> Result<(), TestCaseError> {
    let mut base = network(7, 3);
    let mut candidate = network(7, 3);
    let mut now = 0;
    let mut trips = std::collections::BTreeMap::<Id, Trip>::new();
    let mut history = vec![];
    for (i, (op, slot, delay)) in ops.into_iter().enumerate() {
        if i == switch {
            candidate = candidate.with_index();
        }
        let key = i as Id + 1;
        now += u64::from(delay);
        let ids: Vec<Id> = trips.keys().copied().collect();
        let id = ids.get(slot % ids.len().max(1)).copied().unwrap_or(0);
        let seat = (slot % 3 != 0).then(|| format!("12{}", (b'A' + (slot % 5) as u8) as char));
        let input = match op {
            0..=3 => {
                let path: &[u32] = [&[1, 2][..], &[1, 3], &[1, 2, 4]][slot % 3];
                let party: &[u32] = if delay % 2 == 0 {
                    &[key as u32]
                } else {
                    &[key as u32, key as u32 + 1000]
                };
                Reserve(route(path, party, seat), Tick(now + 15))
            }
            4 => Release(id),
            5 | 6 => Checkout(id),
            7..=11 => Report(
                ActionId(id, if op < 10 { Authorize } else { Capture }),
                match delay {
                    0 => Failure,
                    1 => Unknown,
                    _ => Success(id),
                },
            ),
            12 => Report(ActionId(id, Void), Success(id)),
            13..=15 => match trips.get(&id) {
                Some(old) => {
                    let mut next = old.clone();
                    if next.legs.len() == 2 {
                        let other = if next.legs[1].leg == resource(2) {
                            3
                        } else {
                            2
                        };
                        next.legs[1] = Segment {
                            leg: resource(other),
                            layout: 1,
                            claims: vec![],
                        };
                    }
                    Rebook(id, next)
                }
                None => Timer,
            },
            16 => Change(
                resource(slot as u32 % 4 + 1),
                (delay % 2 == 0).then(|| layout(2, 7)),
            ),
            _ => Timer,
        };
        let e = event(key, now, input);
        let decision = base.apply(e.clone());
        prop_assert_eq!(candidate.apply(e.clone()), decision);
        if decision.is_ok() {
            match &e.input {
                Reserve(t, _) => {
                    trips.insert(key, t.clone());
                }
                Rebook(id, t) => {
                    trips.insert(*id, t.clone());
                }
                _ => {}
            }
        }
        history.push(e);
        let prior = history[slot % history.len()].clone();
        prop_assert_eq!(candidate.apply(prior.clone()), base.apply(prior));
        prop_assert!(base == candidate);
        prop_assert_eq!(candidate.indexed(), i >= switch);
        prop_assert!(candidate.index_consistent());
        for r in (1..=4).map(resource) {
            prop_assert_eq!(candidate.used(r), base.used(r));
            prop_assert_eq!(candidate.deficit(r), base.deficit(r));
            prop_assert_eq!(candidate.displaced(r), base.displaced(r));
            prop_assert_eq!(candidate.open_seats(r), owner_open(&base, r));
            prop_assert_eq!(base.open_seats(r), owner_open(&base, r));
        }
        let pending: Vec<_> = base.pending().collect();
        prop_assert_eq!(candidate.pending().collect::<Vec<_>>(), pending);
        let paid: Vec<_> = base.confirmations().collect();
        prop_assert_eq!(candidate.confirmations().collect::<Vec<_>>(), paid);
        for (age, cents) in [(0, 0), (3, 30_000), (u64::MAX, u64::MAX)] {
            prop_assert_eq!(candidate.alerts(age, cents), base.alerts(age, cents));
        }
        prop_assert_eq!(candidate.next_expiry(), base.next_expiry());
        for later in [0, 5, 15, 40] {
            let due = |w: &Writer| w.next_expiry().is_some_and(|t| t.0 <= now + later);
            prop_assert_eq!(due(&candidate), owner_due(&base, now + later));
            prop_assert_eq!(due(&base), owner_due(&base, now + later));
        }
    }
    Ok(())
}

/// The P7 owner's availability projection, written independently of the views.
fn owner_open(w: &Writer, r: Resource) -> BTreeSet<String> {
    let mut seats = w.leg(r).layout.seats.clone();
    for b in w.bookings().values().filter(|b| b.live()) {
        for s in b.trip.legs.iter().filter(|s| s.leg == r) {
            for (_, seat) in &s.claims {
                seats.remove(seat);
            }
        }
    }
    seats
}
/// The P7 owner's check for a hold that a timer must expire.
fn owner_due(w: &Writer, now: u64) -> bool {
    w.bookings()
        .values()
        .any(|b| b.until.0 <= now && matches!(b.status.hold, Some(Hold::Held | Hold::Authorizing)))
}
