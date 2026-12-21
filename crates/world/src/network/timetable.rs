use super::{Leg, Network};

// Frozen rules for this fixture week ONLY. Day 3 repeats 01:00 in the US.
// Schedule ambiguous times on the earlier occurrence. UTC orders both folds.
fn winter_offset(airport: &str) -> i32 {
    match airport {
        "SEA" => -480,
        "MSP" => -360,
        "DTW" | "JFK" => -300,
        "HND" => 540,
        _ => panic!("unknown fixture airport {airport}"),
    }
}
const FALL_BACK: i32 = 3 * 1440 + 120;
pub fn utc(airport: &str, day: u8, minute: i32) -> i32 {
    let local = i32::from(day) * 1440 + minute;
    local
        - winter_offset(airport)
        - if airport != "HND" && local < FALL_BACK {
            60
        } else {
            0
        }
}
fn wall(airport: &str, time: i32) -> i32 {
    let standard = time + winter_offset(airport);
    standard
        + if airport != "HND" && standard < FALL_BACK - 60 {
            60
        } else {
            0
        }
}
pub fn local_day(airport: &str, time: i32) -> i32 {
    wall(airport, time).div_euclid(1440)
}
pub fn local_minute(airport: &str, time: i32) -> i32 {
    wall(airport, time).rem_euclid(1440)
}

impl Network {
    pub fn week() -> Self {
        let mut n = Network::default();
        // Flight, tail, origin, destination, local minute, duration, managed
        // capacity, inclusive effective dates. Each daily rotation ends at home.
        for (number, tail, from, to, local, duration, capacity, dates) in [
            (101, "M1", "SEA", "DTW", 360, 270, 180, 0..=6),
            (102, "M1", "DTW", "SEA", 860, 300, 180, 0..=6),
            (201, "M2", "MSP", "DTW", 540, 100, 180, 0..=6),
            (202, "M2", "DTW", "MSP", 900, 120, 180, 0..=6),
            (301, "M3", "JFK", "DTW", 540, 120, 180, 0..=6),
            (302, "M3", "DTW", "JFK", 885, 120, 180, 0..=6),
            (401, "M4", "DTW", "MSP", 750, 120, 76, 0..=6),
            (402, "M4", "MSP", "DTW", 900, 100, 76, 0..=6),
            (501, "M5", "SEA", "HND", 780, 645, 240, 2..=2),
            (502, "M5", "HND", "SEA", 1020, 540, 240, 3..=3),
            (601, "M6", "SEA", "DTW", 1275, 270, 120, 0..=0),
            (701, "P1", "DTW", "JFK", 1020, 120, 2, 3..=3),
        ] {
            n.initial.entry(tail.into()).or_insert_with(|| from.into());
            for day in dates {
                let id = u32::from(day) * 1000 + number;
                let departure = utc(from, day, local);
                let arrival = departure + duration;
                n.legs.insert(
                    id,
                    Leg {
                        id,
                        from: from.into(),
                        to: to.into(),
                        day,
                        tail: tail.into(),
                        departure,
                        arrival,
                        capacity,
                        booked: 0,
                        rescue_only: tail == "P1",
                        actual_departure: departure,
                        actual_arrival: arrival,
                        cancelled: false,
                        reason: "scheduled".into(),
                        boarded: 0,
                    },
                );
            }
        }
        n.departures = n.index();
        n.validate().expect("invalid seed timetable");
        n
    }
}
