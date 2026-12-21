//! Synthetic network and a deterministic payment simulator. No connected effects.
pub use meridian_airline::booking::*;
use meridian_core::{Action, Session};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const fn resource(operation: u32) -> Resource {
    Resource {
        operation,
        day: 20270101,
        cabin: 1,
    }
}
pub fn layout(version: u32, limit: u16) -> Layout {
    Layout {
        version,
        limit,
        seats: (0..limit)
            .map(|i| format!("{}{}", 12 + i / 6, (b'A' + (i % 6) as u8) as char))
            .collect(),
    }
}
pub fn network(first: u16, second: u16) -> Writer {
    let legs = [
        ("DTW", "SEA", first),
        ("SEA", "HND", second),
        ("SEA", "HND", 7),
        ("HND", "SIN", 7),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (from, to, n))| {
        (
            resource(i as u32 + 1),
            Leg {
                from: from.into(),
                to: to.into(),
                layout: layout(1, n),
                stopped: false,
            },
        )
    })
    .collect();
    let fares = [vec![1, 2], vec![1, 3], vec![1, 2, 4]]
        .into_iter()
        .map(|path| (path.into_iter().map(resource).collect(), (1, 50000)))
        .collect();
    Writer::new(legs, fares)
}
pub fn trip(party: &[u32]) -> Trip {
    Trip {
        from: "DTW".into(),
        to: "HND".into(),
        party: party.iter().copied().map(Passenger).collect(),
        legs: [1, 2]
            .map(|i| Segment {
                leg: resource(i),
                layout: 1,
                claims: vec![],
            })
            .to_vec(),
        price_version: 1,
        cents: 50000 * party.len() as u64,
    }
}
pub fn example() -> Trip {
    let mut t = trip(&[1, 2]);
    t.legs[0].claims = vec![(Passenger(1), "12A".into()), (Passenger(2), "12B".into())];
    t
}
pub fn event(key: Id, at: u64, input: Input) -> Event {
    Event {
        key,
        at: Tick(at),
        input,
    }
}
pub fn project(b: &Booking) -> Status {
    let mut client = Session::new(*b.trip.party.first().unwrap());
    client.reduce(Action::Synced(b.status));
    client.status
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Provider(BTreeMap<ActionId, Outcome>);
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call(pub ActionId, pub Outcome);
impl Provider {
    pub fn query(&self, key: ActionId) -> Option<Outcome> {
        self.0.get(&key).copied()
    }
    pub fn execute(&mut self, Call(key, result): Call) -> Outcome {
        if let Some(old) = self.query(key) {
            return old;
        }
        if result != Outcome::Unknown && !(key.1 == Effect::Void && result == Outcome::Failure) {
            self.0.insert(key, result);
        }
        result
    }
}
#[derive(Serialize)]
pub struct Profile {
    pub attempts: u32,
    pub replayed: usize,
    pub peak_queue: usize,
    pub allocated: [usize; 2],
}
pub fn contenders() -> Profile {
    let mut w = network(20, 20);
    let mut winners = vec![];
    for i in 1..=10000 {
        let e = event(i.into(), 0, Input::Reserve(trip(&[i]), Tick(10)));
        match w.apply(e.clone()) {
            Ok(Some(s)) => winners.push((e, s)),
            Err(Reject::Short(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    for (e, s) in &winners {
        assert_eq!(w.apply(e.clone()), Ok(Some(*s)))
    }
    Profile {
        attempts: 10000,
        replayed: winners.len(),
        peak_queue: 1,
        allocated: [1, 2].map(|i| w.used(resource(i))),
    }
}
