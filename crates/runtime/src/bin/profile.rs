//! Offline, closed-loop component measurements. No transport, queues or providers.
use meridian_airline::booking::*;
use meridian_runtime::feed::Feed;
use serde_json::{Value, json};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

const SEATS: u32 = 175;
const LOAD: u32 = 150;
const HOT: &str = "DTW-JFK";
const OTHER: &str = "SEA-DTW";

fn leg(operation: u32) -> Resource {
    Resource {
        operation,
        day: 1,
        cabin: 1,
    }
}
fn writer() -> Writer {
    let layout = Layout {
        version: 1,
        limit: SEATS as u16,
        seats: (1..=SEATS).map(|n| n.to_string()).collect(),
    };
    let legs = [(1, "SEA", "DTW"), (2, "DTW", "JFK"), (3, "DTW", "JFK")].map(|(n, from, to)| {
        (
            leg(n),
            Leg {
                from: from.into(),
                to: to.into(),
                layout: layout.clone(),
                stopped: false,
            },
        )
    });
    let paths = [
        vec![leg(2)],
        vec![leg(1), leg(2)],
        vec![leg(1), leg(3)],
        vec![leg(3)],
    ];
    Writer::new(legs.into(), paths.map(|path| (path, (1, 18000))).into())
}

fn trip(n: u32, outbound: u32, passenger: u32) -> Trip {
    let p = Passenger(passenger);
    let segment = |op| Segment {
        leg: leg(op),
        layout: 1,
        claims: vec![(p, n.to_string())],
    };
    let (from, legs) = if n.is_multiple_of(2) {
        ("SEA", vec![segment(1), segment(outbound)])
    } else {
        ("DTW", vec![segment(outbound)])
    };
    Trip {
        from: from.into(),
        to: "JFK".into(),
        party: [p].into(),
        legs,
        price_version: 1,
        cents: 18000,
    }
}

fn reservation(n: u32, passenger: u32) -> Input {
    Input::Reserve(trip(n, 2, passenger), Tick(u64::MAX))
}

fn fixture(scenario: &str) -> Vec<Event> {
    let mut events = Vec::new();
    let mut push = |input| {
        let key = events.len() as u64 + 1;
        events.push(Event {
            key,
            at: Tick(key),
            input,
        });
        key
    };
    let mut confirmed = Vec::new();
    for n in 1..=LOAD {
        let id = push(reservation(n, n));
        let competitors = if scenario == "sale" { 9 } else { 1 };
        for k in 1..=competitors {
            push(reservation(n, 1000 + n * 10 + k));
        }
        push(Input::Release(id));
        let id = push(reservation(n, n));
        push(Input::Checkout(id));
        for effect in [Effect::Authorize, Effect::Capture] {
            push(Input::Report(ActionId(id, effect), Outcome::Success(id)));
        }
        confirmed.push((n, id));
    }
    if scenario == "storm" {
        push(Input::Change(leg(2), None));
        for (n, id) in confirmed {
            push(Input::Rebook(id, trip(n, 3, n)));
        }
    }
    events
}

#[derive(Default)]
struct Samples {
    ns: Vec<u64>,
    rejected: u64,
    elapsed: Duration,
}
impl Samples {
    fn record(&mut self, start: Instant, decision: Decision) {
        let ns = start.elapsed().as_nanos() as u64;
        match decision {
            Ok(_) => {}
            Err(Reject::SeatTaken) => self.rejected += 1,
            other => panic!("unexpected transition {other:?}"),
        }
        self.ns.push(ns);
    }
    fn summary(mut self) -> Value {
        self.ns.sort_unstable();
        let n = self.ns.len();
        let percentile = |permille: usize| self.ns[(permille * n).div_ceil(1000) - 1];
        json!({
            "offered":n,"admitted":n,"completed":n,"business_rejections":self.rejected,
            "business_rejection_fraction":self.rejected as f64/n as f64,
            "queue_depth":0,"overloaded":0,"errors":0,
            "wall_s":self.elapsed.as_secs_f64(),"completed_per_s":n as f64/self.elapsed.as_secs_f64(),
            "latency_ns":{"p50":percentile(500),"p95":percentile(950),"p99":percentile(990),"p99.9":percentile(999),"max":self.ns[n-1]}
        })
    }
}

fn batch(scenario: &str, repeats: usize) -> Value {
    let input = fixture(scenario);
    let mut samples = Samples {
        ns: Vec::with_capacity(repeats * input.len()),
        ..Default::default()
    };
    for _ in 0..repeats {
        let mut w = writer();
        let events = input.clone();
        let start = Instant::now();
        for event in events {
            let t = Instant::now();
            samples.record(t, black_box(w.apply(event)));
        }
        samples.elapsed += start.elapsed();
        assert_eq!(w.used(leg(1)), LOAD as usize / 2);
        assert_eq!(
            w.used(leg(if scenario == "storm" { 3 } else { 2 })),
            LOAD as usize
        );
        assert_eq!(w.used(leg(if scenario == "storm" { 2 } else { 3 })), 0);
        assert_eq!(w.confirmations().count(), LOAD as usize);
        assert_eq!(w.pending().count(), 0);
        assert!(w.conflicts().is_empty());
    }
    assert_eq!(
        samples.rejected,
        repeats as u64 * u64::from(LOAD) * if scenario == "sale" { 9 } else { 1 }
    );
    samples.summary()
}

fn soak(seconds: u64) -> Value {
    let mut w = writer();
    let mut next = 1;
    let mut windows = Vec::new();
    let mut overall = Samples::default();
    for _ in 0..seconds / 5 {
        let mut samples = Samples::default();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            let id = next;
            for input in [reservation(1, 1), Input::Release(id)] {
                let e = Event {
                    key: next,
                    at: Tick(next),
                    input,
                };
                let t = Instant::now();
                samples.record(t, black_box(w.apply(e)));
                next += 1;
            }
            assert!(next < 1_000_000, "soak memory guard");
        }
        samples.elapsed = start.elapsed();
        assert_eq!(samples.rejected, 0);
        assert_eq!(w.used(leg(2)), 0);
        assert_eq!(w.bookings().len(), ((next - 1) / 2) as usize);
        overall.elapsed += samples.elapsed;
        overall.ns.extend_from_slice(&samples.ns);
        windows.push(samples.summary());
    }
    json!({"total":overall.summary(),"windows":windows,"bookings_retained":w.bookings().len()})
}

/// The soak's reserve and release sequence in fixed command windows, so the
/// baseline and indexed writers process identical work.
fn growth_events(commands: u64) -> impl Iterator<Item = Event> {
    (1..=commands).map(|key| Event {
        key,
        at: Tick(key),
        input: if key % 2 == 1 {
            reservation(1, 1)
        } else {
            Input::Release(key - 1)
        },
    })
}

/// The P7 owner's work around each command: the due-hold check before it,
/// projection of two legs after it and a walk of outstanding effects.
fn owner_views(w: &Writer) {
    black_box(w.next_expiry().is_some_and(|t| t <= w.now()));
    for r in [leg(1), leg(2)] {
        black_box(w.open_seats(r));
    }
    black_box(w.pending().count());
}

fn growth(indexed: bool, owner: bool, windows: u64, per_window: u64) -> Value {
    let mut w = if indexed {
        writer().with_index()
    } else {
        writer()
    };
    let mut events = growth_events(windows * per_window);
    let mut summaries = Vec::new();
    let mut overall = Samples::default();
    for _ in 0..windows {
        let mut samples = Samples::default();
        let start = Instant::now();
        for e in events.by_ref().take(per_window as usize) {
            let t = Instant::now();
            let decision = black_box(w.apply(e));
            if owner {
                owner_views(&w);
            }
            samples.record(t, decision);
        }
        samples.elapsed = start.elapsed();
        assert_eq!(samples.rejected, 0);
        overall.elapsed += samples.elapsed;
        overall.ns.extend_from_slice(&samples.ns);
        summaries.push(samples.summary());
    }
    assert_eq!(w.used(leg(2)), 0);
    assert_eq!(w.bookings().len() as u64, windows * per_window / 2);
    assert!(w.index_consistent());
    json!({"writer":if indexed {"indexed"} else {"baseline"},"work":if owner {"owner"} else {"apply"},
        "total":overall.summary(),"windows":summaries,"bookings_retained":w.bookings().len()})
}

/// Holds that lapse on their own, with every third one checking out first.
fn lapse_events(holds: u32) -> Vec<Event> {
    let mut events = Vec::new();
    for n in 1..=holds {
        let key = events.len() as u64 + 1;
        let input = Input::Reserve(trip(n % SEATS + 1, 2, n), Tick(key + 100));
        events.push(Event {
            key,
            at: Tick(key),
            input,
        });
        if n.is_multiple_of(3) {
            events.push(Event {
                key: key + 1,
                at: Tick(key + 1),
                input: Input::Checkout(key),
            });
        }
    }
    events
}

type Views = (
    Vec<ActionId>,
    Vec<(Id, u64)>,
    (Vec<Id>, bool),
    Option<Tick>,
    Vec<std::collections::BTreeSet<String>>,
);
fn views(w: &Writer) -> Views {
    (
        w.pending().collect(),
        w.confirmations().collect(),
        w.alerts(0, 0),
        w.next_expiry(),
        [1, 2, 3].map(|n| w.open_seats(leg(n))).into(),
    )
}

/// Shadow mode: feed each event to both writers and require equal decisions.
/// Compare the read views every 1,000 events and at the end.
fn shadow(growth_commands: u64, holds: u32) -> Value {
    let mut workloads = vec![
        ("burst", fixture("burst")),
        ("sale", fixture("sale")),
        ("storm", fixture("storm")),
        ("lapse", lapse_events(holds)),
    ];
    workloads.push(("growth", growth_events(growth_commands).collect()));
    let mut report = json!({});
    for (name, events) in workloads {
        let mut base = writer();
        let mut candidate = writer().with_index();
        let (mut rejected, mut checks) = (0, 0);
        for (i, e) in events.iter().enumerate() {
            let decision = base.apply(e.clone());
            assert_eq!(candidate.apply(e.clone()), decision, "{name} event {i}");
            rejected += usize::from(decision.is_err());
            if i % 1000 == 999 || i + 1 == events.len() {
                assert_eq!(views(&candidate), views(&base), "{name} views at {i}");
                checks += 1;
            }
        }
        assert!(
            base == candidate && candidate.index_consistent(),
            "{name} state"
        );
        let expired = candidate
            .bookings()
            .values()
            .filter(|b| b.status.hold == Some(Hold::Expired))
            .count();
        let pending = candidate.pending().count();
        let confirmed = candidate.confirmations().count();
        report[name] = json!({"events":events.len(),"identical_decisions":events.len(),"rejected":rejected,"expired":expired,
            "bookings":candidate.bookings().len(),"view_checks":checks,"pending":pending,"confirmed":confirmed});
    }
    report
}

fn search(count: usize) -> Value {
    let f = Feed::new(1);
    for k in [HOT, OTHER] {
        f.publish(k, (1..=SEATS).map(|n| n.to_string()).collect(), 1);
        assert_eq!(f.revision(k), Some(1));
    }
    let mut samples = Samples {
        ns: Vec::with_capacity(count),
        ..Default::default()
    };
    let start = Instant::now();
    for n in 0..count {
        let k = if n % 10 == 0 { OTHER } else { HOT };
        let t = Instant::now();
        let data = serde_json::to_vec(&f.read(black_box(k), None, None)).unwrap();
        black_box(data);
        samples.ns.push(t.elapsed().as_nanos() as u64);
    }
    samples.elapsed = start.elapsed();
    samples.summary()
}

fn main() {
    assert!(!cfg!(debug_assertions), "use cargo build --release");
    match std::env::args().nth(1).as_deref() {
        Some("writer") => {
            let mut data = json!({});
            for scenario in ["burst", "sale", "storm"] {
                black_box(batch(scenario, 4));
                data[scenario] = json!((0..3).map(|_| batch(scenario, 32)).collect::<Vec<_>>());
            }
            data["soak"] = soak(30);
            println!("{data}");
        }
        Some("search") => {
            black_box(search(10000));
            println!(
                "{}",
                json!((0..3).map(|_| search(100000)).collect::<Vec<_>>())
            );
        }
        Some(work @ ("growth" | "owner")) => {
            let indexed = match std::env::args().nth(2).as_deref() {
                Some("baseline") => false,
                Some("indexed") => true,
                _ => panic!("expected baseline or indexed"),
            };
            black_box(batch("burst", 4));
            println!("{}", growth(indexed, work == "owner", 6, 10_000));
        }
        Some("shadow") => println!("{}", shadow(60_000, 20_000)),
        _ => panic!("expected writer, search, growth, owner or shadow"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timed_inputs_preserve_connections_and_inventory() {
        for scenario in ["burst", "sale", "storm"] {
            let results = batch(scenario, 1);
            assert_eq!(results["completed"], fixture(scenario).len());
        }
        assert_eq!(search(10)["completed"], 10);
    }
    #[test]
    fn shadow_and_growth_agree_across_writers() {
        let report = shadow(2_000, 400);
        assert_eq!(report["growth"]["identical_decisions"], 2_000);
        assert_eq!(report["lapse"]["rejected"], 0);
        assert!(report["lapse"]["expired"].as_u64().unwrap() > 0);
        assert!(report["lapse"]["pending"].as_u64().unwrap() > 0);
        assert_eq!(report["burst"]["confirmed"], LOAD);
        assert!(report["growth"]["view_checks"].as_u64().unwrap() >= 2);
        for (indexed, owner) in [(false, false), (true, false), (false, true), (true, true)] {
            let run = growth(indexed, owner, 2, 100);
            assert_eq!(run["total"]["completed"], 200);
            assert_eq!(run["bookings_retained"], 100);
        }
    }
    #[test]
    fn percentiles_use_nearest_rank() {
        let samples = Samples {
            ns: (1..=1000).rev().collect(),
            elapsed: Duration::from_secs(1),
            rejected: 0,
        };
        assert_eq!(
            samples.summary()["latency_ns"],
            json!({"p50":500,"p95":950,"p99":990,"p99.9":999,"max":1000})
        );
    }
}
