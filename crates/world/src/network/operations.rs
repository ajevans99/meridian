//! Simplified closure and tail propagation. No crew or gate data in week v1.
//! A disrupted group takes the earliest feasible nonstop as one unit. All
//! affected destinations in this fixture have a direct substitute market.
use super::{Network, Outcome, Status, TURN, local_day, minimum, utc};
use std::collections::BTreeMap;

impl Network {
    /// Stop all DTW movements on day 3 from noon through 14:29 local.
    /// Cancel the short regional out-and-back if its outward slot loses at
    /// least 90 minutes. Other flights wait for reopening. This boundary is
    /// checkpointable after tail propagation, before connection checks and rescue.
    pub fn start_storm(&mut self, enabled: bool) {
        if self.storm.is_some() {
            return;
        }
        self.storm = Some(enabled);
        if !enabled {
            return;
        }
        let closed = utc("DTW", 3, 720)..utc("DTW", 3, 870);
        let mut grounded = BTreeMap::new();
        let order: Vec<_> = self.rotation().iter().map(|l| l.id).collect();
        for id in order {
            let l = self.legs.get_mut(&id).unwrap();
            if grounded.get(&l.tail) == Some(&l.day) {
                l.reason = "aircraft_unavailable".into();
                l.cancelled = true;
                continue;
            }
            let movement = if l.from == "DTW" {
                l.departure
            } else if l.to == "DTW" {
                l.arrival
            } else {
                continue;
            };
            if !closed.contains(&movement) {
                continue;
            }
            let wait = closed.end - movement;
            if l.from == "DTW" && l.to == "MSP" && wait >= 90 {
                l.cancelled = true;
                l.reason = "storm_cancellation".into();
                grounded.insert(l.tail.clone(), l.day);
            } else {
                l.actual_departure += wait;
                l.actual_arrival += wait;
                l.reason = "storm_ground_stop".into();
            }
        }
        self.propagate();
    }
    // Update the first downstream departure and keep propagating until the
    // remaining schedule has absorbed the lost time.
    fn propagate(&mut self) {
        let order: Vec<_> = self.rotation().iter().map(|l| l.id).collect();
        let mut ready = BTreeMap::<String, i32>::new();
        for id in order {
            let l = self.legs.get_mut(&id).unwrap();
            if l.cancelled {
                continue;
            }
            if let Some(&at) = ready.get(&l.tail)
                && at > l.actual_departure
            {
                l.actual_arrival += at - l.actual_departure;
                l.actual_departure = at;
                l.reason = "late_inbound_aircraft".into();
            }
            ready.insert(l.tail.clone(), l.actual_arrival + TURN);
        }
    }
    /// Protect every viable prefix before considering substitutes. The second
    /// pass orders disrupted parties by ready time, then opportunity ID.
    pub fn finish(&mut self) -> Vec<Outcome> {
        if self.storm.is_none() {
            self.start_storm(false)
        }
        for l in self.legs.values_mut() {
            l.boarded = 0
        }
        let mut results = BTreeMap::new();
        let mut waiting = BTreeMap::new();
        for (&id, sale) in &self.sales {
            let mut outcome = Outcome {
                opportunity: id,
                party: sale.party,
                booked: sale.path.clone(),
                flown: vec![],
                status: Status::Flown,
                refund_cents: 0,
                hotel_cents: 0,
                service_cents: 0,
            };
            let mut ready = self.legs[&sale.path[0]].departure;
            for &key in &sale.path {
                let l = self.legs.get_mut(&key).unwrap();
                if l.cancelled || l.actual_departure < ready {
                    waiting.insert((ready, id), l.from.clone());
                    break;
                }
                l.boarded += sale.party;
                outcome.flown.push(key);
                ready = l.actual_arrival + minimum(&l.to);
            }
            results.insert(id, outcome);
        }
        for ((ready, id), origin) in waiting {
            let out = results.get_mut(&id).unwrap();
            let destination = &self.legs[out.booked.last().unwrap()].to;
            let best = self
                .legs
                .values()
                .filter(|l| {
                    l.from == origin
                        && &l.to == destination
                        && !l.cancelled
                        && (ready..=ready + 1440).contains(&l.actual_departure)
                        && l.capacity - l.boarded >= out.party
                })
                .min_by_key(|l| (l.actual_arrival, l.id))
                .map(|l| l.id);
            out.service_cents = 2500 * u64::from(out.party);
            if let Some(key) = best {
                let l = self.legs.get_mut(&key).unwrap();
                l.boarded += out.party;
                out.flown.push(key);
                out.status = Status::Rebooked;
                if local_day(&origin, l.actual_departure) > local_day(&origin, ready) {
                    out.hotel_cents = 18000;
                }
            } else if out.flown.is_empty() {
                out.refund_cents = self.sales[&id].fare_cents;
                out.status = Status::Refunded;
            } else {
                out.status = Status::Unresolved;
                out.hotel_cents = 18000;
            }
        }
        results.into_values().collect()
    }
}
