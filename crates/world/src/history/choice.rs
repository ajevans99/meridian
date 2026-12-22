use super::*;
use crate::connecting::{
    ActionId, Effect, Input, Leg as Cabin, Order, Outcome, Passenger, Resource, Segment, Tick,
    Trip, Writer, event, layout,
};
use operations::schedule;
use serde_json::json;
use std::thread;

/// V1 SplitMix64 finalizer, one disjoint key per (UTC day, lead, draw).
/// Day zero denotes household attributes. Opportunity days start at one.
pub fn draw(seed: u64, day_key: u32, lead: u32, stream: u8) -> u64 {
    let address = u64::from(day_key) << 40 | u64::from(lead) << 8 | u64::from(stream);
    let mut x = seed
        .wrapping_add(address.wrapping_mul(0x9e3779b97f4a7c15))
        .wrapping_add(0xd7a1000000000001);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Intent {
    pub household: usize,
    pub lead: u32,
    pub party: u32,
    pub key: u64,
    pub from: u8,
    pub to: u8,
    pub created: i32,
    pub depart: i32,
    preferred: u8,
    business: bool,
    outside: u32,
}

impl Intent {
    pub(super) fn path(&self, wave: u8) -> Vec<usize> {
        let mut path = vec![];
        if self.from != HUB {
            path.push(usize::from(wave) * 6 + usize::from(self.from - 1) * 2)
        }
        if self.to != HUB {
            path.push(usize::from(wave) * 6 + usize::from(self.to - 1) * 2 + 1)
        }
        path
    }
    pub(super) fn fare(&self, c: Config) -> u64 {
        u64::from(c.fare_cents)
            * if self.from != HUB && self.to != HUB {
                145
            } else {
                100
            }
            / 100
    }
}

// Stratify the same draw into three equal bands in V1 destination order.
// Equal weights preserve every old choice, including with the V2 profile.
fn destination(home: u8, roll: u64, profile: Option<[u16; 2]>, transfer: Option<Proxy>) -> u8 {
    let first = (home + 1) % 4;
    let second = (home + 2) % 4;
    let third = (home + 3) % 4;
    let [sea, msp] = profile.unwrap_or([10000; 2]);
    let jfk = match transfer {
        Some(Proxy::Sea) => sea,
        Some(Proxy::Msp) => msp,
        None => 10000,
    };
    let weight = |airport: u8| u64::from([10000, sea, msp, jfk][usize::from(airport)]);
    let sum = weight(first) + weight(second) + weight(third);
    let position = ((roll % 3) * sum + (roll / 3) % sum) / 3;
    if position < weight(first) {
        first
    } else if position < weight(first) + weight(second) {
        second
    } else {
        third
    }
}

impl History {
    fn proposals(&self, workers: usize) -> Result<Vec<Intent>> {
        let d = self.day;
        let day_key = (d - START + 1) as u32;
        let intensity = match (self.config.seasons_v3, calendar::intensity(d)) {
            (Some([base, _]), 100) => u64::from(base),
            (Some([_, peak]), _) => u64::from(peak),
            (None, scale) if self.config.profile_v2.is_some() => scale.min(135),
            (None, scale) => scale,
        };
        let generate = |offset: usize, group: &[Household]| {
            let mut batch = Vec::new();
            for (idx, h) in group.iter().enumerate() {
                let roll = |stream| draw(self.config.seed, day_key, h.lead, stream);
                let rate = if h.location != h.home {
                    950
                } else if h.frequent {
                    250
                } else {
                    115
                };
                if h.active.is_some()
                    || roll(4) % 1_000_000
                        >= rate * intensity * u64::from(self.config.demand_bps) / 10000
                {
                    continue;
                }
                let to = if h.location != h.home {
                    h.home
                } else {
                    destination(
                        h.home,
                        roll(5),
                        self.config.profile_v2,
                        self.config.proxy_v3,
                    )
                };
                let business = roll(6) % 100 < if h.frequent { 75 } else { 15 };
                let days = if business || h.location != h.home {
                    2 + roll(7) % 5
                } else {
                    3 + roll(7) % 26
                };
                batch.push(Intent {
                    household: offset + idx,
                    lead: h.lead,
                    party: h.party,
                    key: u64::from(day_key) * 1_000_000 + u64::from(h.lead),
                    from: h.location,
                    to,
                    created: d,
                    depart: d + days as i32,
                    preferred: (roll(8) % 2) as u8,
                    business,
                    outside: 14500 + (roll(9) % 20000) as u32,
                });
            }
            batch
        };
        if workers == 1 {
            return Ok(generate(0, &self.residents));
        }
        let chunk = self.residents.len().div_ceil(workers);
        // Read-only batches return in household order regardless of completion.
        thread::scope(|s| {
            let jobs: Vec<_> = self
                .residents
                .chunks(chunk)
                .enumerate()
                .map(|(i, group)| {
                    let g = &generate;
                    s.spawn(move || g(i * chunk, group))
                })
                .collect();
            let mut intents = vec![];
            for job in jobs {
                intents.extend(
                    job.join()
                        .map_err(|_| anyhow::anyhow!("demand worker failed"))?,
                );
            }
            Ok(intents)
        })
    }
    pub(super) fn shop(&mut self, workers: usize, j: &mut Journal) -> Result<()> {
        let incoming = self.proposals(workers)?;
        let mut sales = BTreeMap::new();
        // Yesterday's waiting shoppers return first. A retry never changes
        // previous random draws, or displaces an existing confirmation.
        let waiting = std::mem::take(&mut self.waiting);
        for intent in waiting.into_iter().chain(incoming) {
            let c = self.config;
            let h = &mut self.residents[intent.household];
            let retry = intent.created < self.day;
            if !retry {
                h.active = Some(intent.key);
                j.record(
                    "intent",
                    Some(&intent),
                    None,
                    0,
                    intent.party,
                    json!({
                        "depart": intent.depart,
                        "purpose": if intent.business {"work"} else {"personal"},
                        "preferred_wave": intent.preferred,
                        "points_each": h.points_each,
                        "disruptions": h.disruptions,
                    }),
                );
            }
            let manifest = self.manifest.entry(intent.depart).or_default();
            let sale = sales
                .entry(intent.depart)
                .or_insert_with(|| Sale::open(c, intent.depart, manifest));
            let fare = intent.fare(c);
            let seats = [0, 1].map(|wave| {
                intent
                    .path(wave)
                    .into_iter()
                    .all(|idx| sale.remaining[idx] >= intent.party)
            });
            let durations = [0, 1].map(|wave| {
                let path = intent.path(wave);
                sale.legs[*path.last().unwrap()].arrival - sale.legs[path[0]].departure
            });
            let mut scores = [None; 5];
            for idx in 0..2 {
                if seats[idx] {
                    let premium = if intent.business { 55 } else { 40 };
                    let inconvenient = if idx == intent.preferred as usize {
                        0
                    } else if intent.business {
                        9
                    } else {
                        4
                    };
                    let transfers = if intent.from != HUB && intent.to != HUB {
                        4
                    } else {
                        0
                    };
                    scores[idx] = Some(
                        premium
                            - (fare / 1000) as i32
                            - durations[idx] / 45
                            - inconvenient
                            - transfers
                            + (h.points_each / 250).min(5) as i32
                            - 3 * h.disruptions.min(4) as i32,
                    );
                }
            }
            scores[2] =
                Some(if intent.business { 37 } else { 31 } - (intent.outside / 1000) as i32);
            if !retry {
                scores[3] = Some(5)
            }
            scores[4] = Some(if intent.business { -8 } else { 0 });
            let top = scores.iter().flatten().max().copied().unwrap();
            let weights = scores.map(|s| s.map_or(0, |v| weight(top - v)));
            let total: u64 = weights.iter().sum();
            let draw_key = draw(
                c.seed,
                (intent.created - START + 1) as u32,
                intent.lead,
                10 + u8::from(retry),
            ) % total;
            let mut sum = 0;
            let choice = weights
                .iter()
                .position(|w| {
                    sum += w;
                    draw_key < sum
                })
                .unwrap();
            j.record(
                "search",
                Some(&intent),
                None,
                fare * u64::from(intent.party),
                intent.party,
                json!({
                    "fare_each": fare, "competitor_each": intent.outside,
                    "minutes": durations, "scores_tenths": scores, "weights": weights,
                    "draw": draw_key, "choice": choice, "retry": retry,
                }),
            );
            match choice {
                0 | 1 => {
                    let reservation = sale.confirm(intent, choice as u8, fare, self.day)?;
                    let i = &reservation.intent;
                    let legs: Vec<_> = i
                        .path(choice as u8)
                        .iter()
                        .map(|&idx| sale.legs[idx].id)
                        .collect();
                    j.record(
                        "book",
                        Some(i),
                        None,
                        reservation.cents,
                        i.party,
                        json!({"flight_ids":legs,"depart":i.depart,"carry_out":i.depart>=END}),
                    );
                    manifest.push(reservation);
                }
                3 => {
                    j.record(
                        "wait",
                        Some(&intent),
                        None,
                        0,
                        intent.party,
                        json!({"resume":self.day+1}),
                    );
                    self.waiting.push(intent);
                }
                _ => {
                    h.active = None;
                    j.record(
                        if choice == 2 { "competitor" } else { "abandon" },
                        Some(&intent),
                        None,
                        0,
                        intent.party,
                        json!({"sold_out":!seats.contains(&true)}),
                    );
                }
            }
        }
        Ok(())
    }
}

/// exp(-0.1) rounded to six decimal places. Fixed integer normalization
/// avoids making the selected itinerary depend on libm or the target CPU.
fn weight(tenths: i32) -> u64 {
    let mut value = 1_000_000u64;
    for _ in 0..tenths {
        value = value * 904837 / 1_000_000;
        if value == 0 {
            break;
        }
    }
    value
}

struct Sale {
    writer: Writer,
    remaining: [u32; FLIGHTS],
    legs: [operations::Leg; FLIGHTS],
    resources: [Resource; FLIGHTS],
}
impl Sale {
    /// Issue a fresh writer for today's incremental inventory of this date.
    /// Subtract committed manifest units before handing it any new requests.
    fn open(c: Config, day: i32, manifest: &[Reservation]) -> Self {
        let legs = schedule(day);
        let mut remaining = [u32::from(c.capacity()); FLIGHTS];
        for booking in manifest {
            for idx in booking.intent.path(booking.wave) {
                remaining[idx] -= booking.intent.party;
            }
        }
        let resources = std::array::from_fn(|i| Resource {
            operation: 100 + i as u32,
            day: (day - START + 1) as u32,
            cabin: 1,
        });
        let mut cabins = BTreeMap::new();
        let mut fares = BTreeMap::new();
        for (idx, l) in legs.iter().enumerate() {
            let unit = u64::from(c.fare_cents);
            cabins.insert(
                resources[idx],
                Cabin {
                    from: AIRPORTS[l.from as usize].into(),
                    to: AIRPORTS[l.to as usize].into(),
                    layout: layout(1, remaining[idx] as u16),
                    stopped: false,
                },
            );
            fares.insert(vec![resources[idx]], (1, unit));
            if l.to == HUB {
                for other in idx / 6 * 6..idx / 6 * 6 + 6 {
                    if legs[other].from == HUB && legs[other].to != l.from {
                        fares.insert(
                            vec![resources[idx], resources[other]],
                            (1, unit * 145 / 100),
                        );
                    }
                }
            }
        }
        Self {
            writer: Writer::new(cabins, fares),
            remaining,
            legs,
            resources,
        }
    }

    fn confirm(&mut self, i: Intent, wave: u8, unit: u64, sale_day: i32) -> Result<Reservation> {
        let path = i.path(wave);
        let cents = unit * u64::from(i.party);
        let trip = Trip {
            from: AIRPORTS[i.from as usize].into(),
            to: AIRPORTS[i.to as usize].into(),
            party: (i.lead..i.lead + i.party).map(Passenger).collect(),
            legs: path
                .iter()
                .map(|&idx| Segment {
                    leg: self.resources[idx],
                    layout: 1,
                    claims: vec![],
                })
                .collect(),
            price_version: 1,
            cents,
        };
        let key = i.key * 4;
        let at = self.writer.now().0 + 1;
        for (n, input) in [
            Input::Reserve(trip, Tick(at + 300)),
            Input::Checkout(key),
            Input::Report(ActionId(key, Effect::Authorize), Outcome::Success(key + 2)),
            Input::Report(ActionId(key, Effect::Capture), Outcome::Success(key + 3)),
        ]
        .into_iter()
        .enumerate()
        {
            let status = self
                .writer
                .apply(event(key + n as u64, at + n as u64, input))
                .map_err(|e| anyhow::anyhow!("history booking {key}: {e:?}"))?;
            if n == 3 {
                ensure!(
                    status.and_then(|s| s.order) == Some(Order::Confirmed),
                    "incomplete sale"
                );
            }
        }
        for idx in path {
            self.remaining[idx] -= i.party;
        }
        Ok(Reservation {
            intent: i,
            sale_day,
            wave,
            cents,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_preserve_equal_draws_and_match_exact_weight_ratios() {
        for home in 0..4 {
            for r in 0..90000 {
                let old = ((u64::from(home) + 1 + r % 3) % 4) as u8;
                assert_eq!(destination(home, r, None, None), old);
                assert_eq!(destination(home, r, Some([10000; 2]), None), old);
            }
        }
        let mut counts = [0; 4];
        for r in 0..75000 {
            counts[destination(0, r, Some([9000, 6000]), None) as usize] += 1;
        }
        assert_eq!(counts, [0, 27000, 18000, 30000]);
        let mut counts = [0; 4];
        for r in 0..63000 {
            counts[destination(0, r, Some([9000, 6000]), Some(Proxy::Msp)) as usize] += 1;
        }
        assert_eq!(counts, [0, 27000, 18000, 18000]);
    }
}
