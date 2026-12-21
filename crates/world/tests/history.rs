use meridian_world::history::{Config, History, date, draw};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn fixture() -> Config {
    Config {
        agents: 600,
        ..Default::default()
    }
}

#[test]
fn indexed_draws_and_dates_are_pinned() {
    assert_eq!(
        [0, 8, 11].map(|s| draw(42, 366, 9, s)),
        [
            1494485014958324350,
            14003130761672850930,
            9803379005356564316
        ]
    );
    assert_eq!(
        [-365, -1, 0, 59, 60, 365, 366].map(date),
        [
            "2023-01-01",
            "2023-12-31",
            "2024-01-01",
            "2024-02-29",
            "2024-03-01",
            "2024-12-31",
            "2025-01-01"
        ]
    );
    assert!(
        History::new(Config {
            agents: 0,
            ..fixture()
        })
        .is_err()
    );
    assert!(History::cold(fixture(), 366).is_err());
}

#[test]
fn january_carries_committed_claims_and_streams_replay_across_workers() {
    let mut world = History::cold(fixture(), -55).unwrap();
    while world.day < 0 {
        world.advance(1).unwrap();
    }
    world.validate().unwrap();
    let opening = serde_json::to_vec(&world).unwrap();
    let mut restored: History = serde_json::from_slice(&opening).unwrap();
    assert!(world.future_bookings() > 0 && world.points() > 0);
    let mut carry = 0;
    let mut refunded = 0;
    for day in 0..31 {
        let mut supply = BTreeMap::new();
        let mut delays = BTreeMap::new();
        let mut last_leg = BTreeMap::new();
        let mut points = 0;
        let mut boardings = 0;
        let original = world.advance(1).unwrap();
        let replay = restored.advance(3).unwrap();
        assert_eq!(original, replay);
        let mut departures = 0;
        let mut cancelled = BTreeSet::new();
        for f in original {
            assert_eq!(f.day, day);
            let detail: Value = serde_json::from_str(&f.detail).unwrap();
            match f.kind.as_str() {
                "cancel" => {
                    cancelled.insert(f.flight);
                }
                "departure" => {
                    departures += 1;
                    assert!(f.route.contains("DTW"));
                    supply.insert(f.flight, (f.units, detail));
                }
                "delay" => {
                    delays.insert(f.flight, f.units);
                }
                "board" => {
                    let (left, op) = supply.get_mut(&f.flight).unwrap();
                    *left = left.checked_sub(f.units).expect("oversold leg");
                    let delay = u64::from(*delays.get(&f.flight).unwrap_or(&0));
                    if let Some(arrival) =
                        last_leg.insert(f.opportunity, op["arrival"].as_u64().unwrap() + delay)
                    {
                        assert!(op["scheduled"].as_u64().unwrap() + delay >= arrival + 45);
                    }
                    carry += usize::from(detail["carry_in"] == true);
                    boardings += f.units;
                }
                "loyalty" => {
                    points += f.units;
                }
                "refund" => {
                    assert!(cancelled.contains(&f.flight));
                    refunded += 1;
                }
                "search" => {
                    let draw = detail["draw"].as_u64().unwrap();
                    let mut weight = 0;
                    let selected = detail["weights"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .position(|w| {
                            weight += w.as_u64().unwrap();
                            draw < weight
                        })
                        .unwrap();
                    assert_eq!(selected, detail["choice"]);
                }
                _ => {}
            }
        }
        assert_eq!(departures + cancelled.len(), 12);
        assert_eq!(points, boardings * 100);
        restored.validate().unwrap();
        assert_eq!(world, restored);
    }
    assert!(carry > 0 && refunded > 0 && restored.repeat_travelers() > 0);
}

#[test]
fn no_storm_and_storm_share_pre_treatment_decisions() {
    let mut event = History::cold(fixture(), 0).unwrap();
    let mut control = History::cold(
        Config {
            storm: false,
            ..fixture()
        },
        0,
    )
    .unwrap();
    for _ in 0..13 {
        assert_eq!(event.advance(1).unwrap(), control.advance(2).unwrap());
    }
    assert!(event.advance(1).unwrap().iter().any(|f| f.kind == "cancel"));
    assert!(
        !control
            .advance(1)
            .unwrap()
            .iter()
            .any(|f| f.kind == "cancel")
    );
}

#[test]
fn december_stops_at_the_exclusive_boundary_with_outstanding_work() {
    let mut w = History::cold(fixture(), 335).unwrap();
    let mut future = 0;
    let mut peak = 0;
    let mut normal = 0;
    for day in 335..366 {
        for fact in w.advance(1).unwrap() {
            if fact.kind == "intent" {
                if day < 349 { normal += 1 } else { peak += 1 }
            }
            if fact.kind == "book"
                && serde_json::from_str::<Value>(&fact.detail).unwrap()["carry_out"] == true
            {
                future += 1;
            }
        }
    }
    assert_eq!(w.day, 366);
    assert!(peak * 14 > normal * 17 && future > 0);
    assert_eq!(w.future_bookings(), future);
    w.validate().unwrap();
    assert!(w.advance(1).is_err());
    let mut bad = serde_json::to_value(w).unwrap();
    bad["fleet"][0]["location"] = 0.into();
    assert!(
        serde_json::from_value::<History>(bad)
            .unwrap()
            .validate()
            .is_err()
    );
}
