use meridian_world::network::{Network, Status, local_day, local_minute, utc};

/// Independent Cartesian product. Do not share the window or index logic.
fn enumerate(n: &Network, from: &str, to: &str, day: u8, party: u16) -> Vec<Vec<u32>> {
    let available: Vec<_> = n
        .legs
        .values()
        .filter(|l| !l.rescue_only && l.capacity >= l.booked + party)
        .collect();
    let mut paths = vec![];
    for a in &available {
        if a.day != day || a.from != from {
            continue;
        }
        if a.to == to {
            paths.push(vec![a.id]);
            continue;
        }
        let min = match a.to.as_str() {
            "MSP" => 35,
            "DTW" => 45,
            "HND" => 90,
            _ => 60,
        };
        for b in &available {
            if a.to == b.from && b.to == to && (min..=720).contains(&(b.departure - a.arrival)) {
                paths.push(vec![a.id, b.id]);
            }
        }
    }
    paths.sort_by_key(|p| {
        (
            n.legs[p.last().unwrap()].arrival,
            p.len(),
            n.legs[&p[0]].departure,
        )
    });
    paths
}

#[test]
fn departure_index_matches_exhaustive_search() {
    let mut n = Network::week();
    for id in 1..=20 {
        assert!(n.book(id, 9, &[3101, 3302], 90000));
    }
    assert!(!n.book(21, 1, &[3101, 3302], 10000));
    assert!(!n.book(22, 1, &[3101, 3201], 10000));
    assert_eq!(n.legs[&3201].booked, 0);
    for day in 0..7 {
        for a in ["JFK", "SEA", "DTW", "MSP", "HND"] {
            for b in ["JFK", "SEA", "DTW", "MSP", "HND"] {
                if a != b {
                    for party in [1, 2, 9] {
                        assert_eq!(
                            n.search(a, b, day, party),
                            enumerate(&n, a, b, day, party),
                            "{a} {b} {day}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn overnight_date_line_and_repeated_hour() {
    let n = Network::week();
    assert!(n.search("SEA", "JFK", 0, 1).contains(&vec![601, 1302]));
    assert_eq!(local_day("DTW", n.legs[&601].arrival), 1);
    assert_eq!(local_day("HND", n.legs[&2501].arrival), 3);
    assert!(n.search("SEA", "HND", 1, 1).is_empty());
    assert_eq!(n.search("HND", "SEA", 3, 1), vec![vec![3502]]);
    assert_eq!(local_day("SEA", n.legs[&3502].arrival), 3);
    assert_eq!(n.legs[&3101].departure - n.legs[&2101].departure, 25 * 60);
    for airport in ["SEA", "MSP", "DTW", "JFK"] {
        let first = utc(airport, 3, 90);
        assert_eq!(local_minute(airport, first), 90);
        assert_eq!(local_minute(airport, first + 60), 90);
        assert_eq!(local_minute(airport, first + 90), 120);
    }
    assert_eq!(utc("HND", 3, 0) - utc("HND", 2, 0), 1440);
}
#[test]
fn tail_feasibility() {
    let mut n = Network::week();
    n.validate().unwrap();
    // A tail cannot operate a departure in Detroit after ending in Seattle.
    n.legs.get_mut(&302).unwrap().tail = "M1".into();
    assert!(n.validate().unwrap_err().to_string().contains("teleports"));
    let mut n = Network::week();
    let l = n.legs.get_mut(&101).unwrap();
    l.arrival += 30;
    l.actual_arrival += 30;
    assert!(n.validate().unwrap_err().to_string().contains("overlap"));
}

#[test]
fn storm_recovery_resumes_and_preserves_parties() {
    let mut n = Network::week();
    for id in [3, 1] {
        assert!(n.book(id, 2, &[3101, 3302], 50000));
    }
    assert!(n.book(5, 1, &[3401], 14000));
    assert!(n.book(6, 1, &[3402], 14000));
    let mut control = n.clone();
    control.start_storm(false);
    assert!(control.finish().iter().all(|x| x.status == Status::Flown));
    n.start_storm(true);
    n.validate().unwrap();
    assert_eq!(n.legs[&3101].actual_arrival, utc("DTW", 3, 870));
    assert_eq!(n.legs[&3102].actual_departure, utc("DTW", 3, 915));
    assert_eq!(n.legs[&3102].reason, "late_inbound_aircraft");
    assert!(n.legs[&3401].cancelled && n.legs[&3402].cancelled);
    let mut restored: Network = serde_json::from_slice(&serde_json::to_vec(&n).unwrap()).unwrap();
    let results = n.finish();
    assert_eq!(results, restored.finish());
    assert_eq!(restored, n);
    assert_eq!(results[0].flown, [3101, 3701]);
    assert_eq!(results[1].flown, [3101, 4302]);
    assert_eq!(results[1].hotel_cents, 18000);
    assert_eq!(results[2].flown, [3202]);
    assert_eq!(results[3].flown, [4201]);
    assert!(
        results
            .iter()
            .all(|o| o.status == Status::Rebooked && o.service_cents > 0)
    );
    n.validate().unwrap();
}

#[test]
fn no_split_when_only_one_seat_remains() {
    let mut n = Network::week();
    assert!(n.book(1, 1, &[3101, 3302], 30000));
    assert!(n.book(2, 2, &[3101, 3302], 60000));
    assert!(n.book(3, 2, &[3402], 20000));
    assert!(n.book(400, 4, &[4402], 40000));
    for i in 0..20 {
        assert!(n.book(100 + i, 9, &[4302], 90000));
        assert!(n.book(200 + i, 9, &[4201], 90000));
        if i < 8 {
            assert!(n.book(300 + i, 9, &[4402], 90000));
        }
    }
    n.start_storm(true);
    let out = n.finish();
    assert_eq!(out[0].status, Status::Rebooked);
    assert_eq!(n.legs[&3701].boarded, 1);
    assert_eq!(out[1].status, Status::Unresolved);
    assert_eq!(out[1].flown, [3101]);
    assert_eq!(out[2].status, Status::Refunded);
    assert_eq!(out[2].refund_cents, 20000);
    assert!(out[2].flown.is_empty());
    n.validate().unwrap();
}
