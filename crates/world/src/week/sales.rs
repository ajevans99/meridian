//! All sales use the itinerary writer. The network receives confirmed
//! manifests only, then takes ownership once the sales window closes.
use super::{Kind, Opportunity, Purpose, Traveler, Week, draw};
use crate::connecting::{
    ActionId, Effect, Input, Leg, Order, Outcome, Passenger, Resource, Segment, Tick, Trip, Writer,
    event, layout,
};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

const MARKETS: [&str; 4] = ["SEA", "DTW", "MSP", "JFK"];

impl Week {
    pub(super) fn populate(&mut self) {
        let mut lead = 1;
        while lead <= self.config.agents {
            let rand = |stream| draw(self.config.seed, u64::from(lead), stream);
            // Two fixture households have fixed work trips. They still compete
            // through the same booking and recovery paths as everyone else.
            let fixture = lead <= 4;
            let party = if fixture || (lead < self.config.agents && rand(0) % 100 < 25) {
                2
            } else {
                1
            };
            let from = if fixture { 0 } else { (rand(1) % 4) as usize };
            let to = if fixture {
                3
            } else {
                (from + 1 + (rand(2) % 3) as usize) % 4
            };
            let purpose = if fixture || rand(3) % 100 < 30 {
                Purpose::Work
            } else if party == 2 {
                Purpose::Visit
            } else {
                Purpose::Leisure
            };
            let budget = match purpose {
                Purpose::Work => 33_000,
                Purpose::Visit => 18_000,
                Purpose::Leisure => 12_000,
            } + rand(4) % 24_000;
            let o = Opportunity {
                lead,
                party,
                purpose,
                from: MARKETS[from].into(),
                to: MARKETS[to].into(),
                day: if fixture { 3 } else { (rand(5) % 7) as u8 },
                budget: budget * u64::from(party),
                competitor: (15_000 + rand(6) % 25_000) * u64::from(party),
            };
            for id in o.members() {
                self.travelers.push(Traveler {
                    id,
                    household: lead,
                    home: o.from.clone(),
                    points: 0,
                    history: vec![],
                });
            }
            lead += u32::from(party);
            self.opportunities.insert(o.id(), o);
        }
    }
    fn resource(&self, id: u32) -> Resource {
        Resource {
            operation: id,
            day: u32::from(self.network.legs[&id].day),
            cabin: 1,
        }
    }
    fn unit_price(&self, path: &[u32]) -> u64 {
        let cents = if path.len() == 1 { 18_000 } else { 26_000 };
        cents * u64::from(self.config.price_bps) / 10_000
    }
    fn authority(&self) -> Writer {
        let legs = self
            .network
            .legs
            .iter()
            .map(|(&id, l)| {
                (
                    self.resource(id),
                    Leg {
                        from: l.from.clone(),
                        to: l.to.clone(),
                        layout: layout(1, l.capacity),
                        stopped: false,
                    },
                )
            })
            .collect();
        let mut fares = BTreeMap::new();
        for day in 0..7 {
            for from in MARKETS {
                for to in MARKETS {
                    if to == from {
                        continue;
                    }
                    for path in self.network.search(from, to, day, 1) {
                        fares.insert(
                            path.iter().map(|&id| self.resource(id)).collect(),
                            (1, self.unit_price(&path)),
                        );
                    }
                }
            }
        }
        Writer::new(legs, fares)
    }
    pub(super) fn sell(&mut self) -> Result<()> {
        let mut writer = self.authority();
        let mut retry = Vec::new();
        let demand: Vec<_> = self.opportunities.values().cloned().collect();
        for o in &demand {
            self.log(
                o,
                Kind::Opportunity,
                None,
                0,
                format!(
                    "{} to {}, {:?}, party of {}, budget {} cents",
                    o.from, o.to, o.purpose, o.party, o.budget
                ),
            );
            if self.shop(&mut writer, o, false)? {
                retry.push(o)
            }
        }
        for o in retry {
            self.shop(&mut writer, o, true)?;
        }
        ensure!(
            writer.pending().next().is_none(),
            "outstanding sales effect"
        );
        for (&id, l) in &self.network.legs {
            ensure!(
                writer.used(self.resource(id)) == usize::from(l.booked),
                "manifest mismatch on {id}"
            );
        }
        Ok(())
    }

    /// A wait advances to a second shopping round after other households have
    /// purchased. Returns true only if another search should be scheduled.
    fn shop(&mut self, writer: &mut Writer, o: &Opportunity, retry: bool) -> Result<bool> {
        let paths = self.network.search(&o.from, &o.to, o.day, o.party);
        self.log(
            o,
            Kind::Search,
            None,
            0,
            format!(
                "{} feasible routes, outside fare {} cents",
                paths.len(),
                o.competitor
            ),
        );
        let selected = paths.first();
        let price = selected.map(|path| self.unit_price(path) * u64::from(o.party));
        if let (Some(path), Some(cents)) = (selected, price) {
            self.log(
                o,
                Kind::Quote,
                None,
                cents,
                format!("Earliest arrival via {path:?}"),
            );
        }
        if o.lead > 4 {
            let rand = |stream| draw(self.config.seed, o.id(), stream);
            if !retry && rand(7) % 100 < 32 {
                self.log(o, Kind::Wait, None, 0, "Check again after other shoppers");
                return Ok(true);
            }
            let premium = if o.purpose == Purpose::Work { 4_000 } else { 0 };
            let limit = o.budget.min(o.competitor + premium * u64::from(o.party));
            if price.is_none_or(|fare| fare > limit) || rand(8) % 100 < 10 {
                let (decision, amount, reason) = if o.competitor <= o.budget && rand(8) % 100 >= 10
                {
                    (Kind::Competitor, o.competitor, "Outside carrier selected")
                } else {
                    (
                        Kind::NoPurchase,
                        0,
                        "No affordable trip or travel abandoned",
                    )
                };
                self.log(o, decision, None, amount, reason);
                self.log(
                    o,
                    Kind::Missed,
                    None,
                    0,
                    if selected.is_some() {
                        reason
                    } else {
                        "No remaining party capacity"
                    },
                );
                return Ok(false);
            }
        }
        let path = selected.ok_or_else(|| anyhow::anyhow!("fixture has no route"))?;
        let cents = self.unit_price(path) * u64::from(o.party);
        let trip = Trip {
            from: o.from.clone(),
            to: o.to.clone(),
            party: o.members().map(Passenger).collect(),
            price_version: 1,
            cents,
            legs: path
                .iter()
                .map(|&id| Segment {
                    leg: self.resource(id),
                    layout: 1,
                    claims: vec![],
                })
                .collect(),
        };
        let key = o.id() * 8;
        let at = writer.now().0 + 1;
        let until = at + 300;
        let mut apply = |offset, at, input| {
            writer
                .apply(event(key + offset, at, input))
                .map_err(|e| anyhow::anyhow!("sale {} failed: {:?}", o.id(), e))
        };
        apply(0, at, Input::Reserve(trip, Tick(until)))?;
        self.log(
            o,
            Kind::Hold,
            None,
            cents,
            "Five-minute price and capacity guarantee",
        );
        if o.lead > 4 && draw(self.config.seed, o.id(), 9) % 100 < 8 {
            apply(1, until, Input::Timer)?;
            self.log(o, Kind::Expired, None, 0, "Checkout never started");
            self.log(o, Kind::Missed, None, 0, "Hold timed out");
            return Ok(false);
        }
        apply(1, at + 1, Input::Checkout(key))?;
        apply(
            2,
            at + 2,
            Input::Report(ActionId(key, Effect::Authorize), Outcome::Success(key + 2)),
        )?;
        let status = apply(
            3,
            at + 3,
            Input::Report(ActionId(key, Effect::Capture), Outcome::Success(key + 3)),
        )?;
        ensure!(
            status.and_then(|s| s.order) == Some(Order::Confirmed),
            "capture did not confirm"
        );
        ensure!(
            self.network.book(o.id(), o.party, path, cents),
            "operating manifest rejected a sale"
        );
        self.fares.insert(o.id(), cents);
        self.log(
            o,
            Kind::Purchase,
            None,
            cents,
            "Payment captured for the party",
        );
        for &id in path {
            let l = &self.network.legs[&id];
            self.log(
                o,
                Kind::Booked,
                Some(id),
                0,
                format!("{} to {} on {}", l.from, l.to, l.tail),
            );
        }
        Ok(false)
    }
}
