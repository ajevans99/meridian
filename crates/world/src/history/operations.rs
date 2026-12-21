use super::*;
use calendar::parts;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Reservation {
    pub intent: Intent,
    pub sale_day: i32,
    pub wave: u8,
    pub cents: u64,
}

impl Config {
    /// Managed inventory, not the physical aircraft size. Scale by population
    /// while preserving a minimum useful whole-party capacity for tiny tests.
    pub(super) fn capacity(self) -> u16 {
        ((self.agents * 18).div_ceil(10_000)).max(2) as u16
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Aircraft {
    location: u8,
    ready: i32,
    cycles: u32,
    maintenance: u32,
    crew_ready: i32,
}

impl Aircraft {
    pub(super) fn new(index: usize) -> Self {
        Self {
            location: (index % 3 + 1) as u8,
            ready: START * 1440,
            cycles: 0,
            maintenance: 0,
            crew_ready: START * 1440,
        }
    }
    pub(super) fn check(&self, index: usize, day: i32) -> Result<()> {
        ensure!(
            self.location == (index % 3 + 1) as u8
                && self.ready <= day * 1440 + 400
                && self.crew_ready <= day * 1440 + 600,
            "aircraft or crew out of position"
        );
        ensure!(self.cycles < 14, "missed maintenance");
        Ok(())
    }
}

#[derive(Debug, Copy, Clone)]
pub(super) struct Leg {
    pub id: u64,
    pub from: u8,
    pub to: u8,
    pub departure: i32,
    pub arrival: i32,
}

/// Two daily connection banks, each with three independent return rotations.
/// Schedule UTC minutes and keep the last movement inside the same UTC day.
pub(super) fn schedule(day: i32) -> [Leg; FLIGHTS] {
    std::array::from_fn(|idx| {
        let spoke = (idx / 2 % 3 + 1) as u8;
        let arrival = if idx < 6 { 850 } else { 1030 };
        let departure = arrival + 80;
        let duration = [0, 260, 100, 120][spoke as usize];
        let (from, to, departure, arrival) = if idx % 2 == 0 {
            (spoke, HUB, arrival - duration, arrival)
        } else {
            (HUB, spoke, departure, departure + duration + 10)
        };
        Leg {
            id: u64::from((day - START + 1) as u32) * 100 + idx as u64,
            from,
            to,
            departure,
            arrival,
        }
    })
}

impl History {
    pub(super) fn operate(&mut self, j: &mut Journal) -> Result<()> {
        let day = self.day;
        let start = day * 1440;
        let legs = schedule(day);
        let storm = self.config.storm
            && matches!(
                parts(day),
                (_, 1, 14) | (_, 7, 4) | (_, 11, 1) | (_, 12, 23)
            );
        let mut delays = [0; FLIGHTS];
        let mut cancelled = [false; FLIGHTS];
        let supply = self.config.capacity();
        for (index, tail) in self.fleet.iter_mut().enumerate() {
            tail.check(index, day)?;
            let first = index * 2;
            let lost = storm && index == 4; // Second MSP rotation cancelled at origin.
            let crew_start = start + legs[first].departure;
            ensure!(tail.crew_ready <= crew_start, "crew rest violated");
            for idx in first..first + 2 {
                let l = &legs[idx];
                let cause = if storm {
                    if idx % 2 == 0 { 65 } else { 30 }
                } else {
                    0
                };
                let previous = tail.ready - start - l.departure;
                // Use one weather draw for the airport bank, preserving the
                // same connection opportunities for each inbound market.
                let draw = draw(
                    self.config.seed,
                    (day - START + 1) as u32,
                    (idx / 6) as u32,
                    20,
                );
                let minor = if draw % 100 < 18 {
                    10 + (draw % 15) as i32
                } else {
                    0
                };
                let delay = cause.max(minor).max(previous);
                let detail = json!({"tail":index+1,"scheduled":l.departure,"arrival":l.arrival,"maintenance_count":tail.maintenance});
                if lost {
                    cancelled[idx] = true;
                    j.record("cancel", None, Some(l), 0, u32::from(supply), detail);
                    continue;
                }
                ensure!(
                    l.from == tail.location
                        && start + l.departure + delay >= tail.ready
                        && l.arrival + delay < 1440,
                    "infeasible rotation"
                );
                ensure!(
                    start + l.arrival + delay - crew_start <= 720,
                    "crew duty exceeded"
                );
                if delay > 0 {
                    j.record(
                        "delay",
                        None,
                        Some(l),
                        0,
                        delay as u32,
                        json!({"storm":storm,"propagated":previous>0}),
                    );
                }
                delays[idx] = delay;
                j.record("departure", None, Some(l), 0, u32::from(supply), detail);
                tail.location = l.to;
                tail.ready = start + l.arrival + delay + 45;
                tail.crew_ready = start + l.arrival + delay + 600;
                tail.cycles += 1;
            }
            // Four-hour maintenance after each seven completed rotations.
            if tail.cycles == 14 {
                tail.ready += 240;
                tail.maintenance += 1;
                tail.cycles = 0;
            }
        }
        let mut boarded = [0u32; FLIGHTS];
        for b in self.manifest.remove(&day).unwrap_or_default() {
            let i = &b.intent;
            let h = &mut self.residents[i.household];
            ensure!(
                h.active == Some(i.key) && h.location == i.from,
                "invalid boarding"
            );
            h.active = None;
            let path = i.path(b.wave);
            if let Some(&idx) = path.iter().find(|&&idx| cancelled[idx]) {
                // Day-ahead cancellation is known before this party boards.
                h.disruptions += 1;
                j.record(
                    "refund",
                    Some(i),
                    Some(&legs[idx]),
                    b.cents,
                    i.party,
                    json!({"reason":"rotation_cancelled"}),
                );
                continue;
            }
            if path.iter().any(|&idx| delays[idx] >= 30) {
                h.disruptions += 1;
            }
            let mut earliest = 0;
            for idx in path {
                let l = &legs[idx];
                ensure!(
                    h.location == l.from && l.departure + delays[idx] >= earliest,
                    "missed connection"
                );
                earliest = l.arrival + delays[idx] + 45;
                boarded[idx] += h.party;
                ensure!(boarded[idx] <= u32::from(supply), "capacity exceeded");
                h.location = l.to;
                h.points_each += 100;
                j.record(
                    "board",
                    Some(i),
                    Some(l),
                    0,
                    h.party,
                    json!({"sale_day":b.sale_day,"carry_in":b.sale_day<0 && day>=0}),
                );
                j.record(
                    "loyalty",
                    Some(i),
                    Some(l),
                    0,
                    100 * h.party,
                    json!({"balance_each":h.points_each}),
                );
            }
            ensure!(h.location == i.to, "incomplete journey");
            h.completed += 1;
        }
        Ok(())
    }
}
