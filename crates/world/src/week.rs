//! Synthetic week v1. Advance sales close before disruption. The checkpoint
//! separates irreversible purchases from recovery and individual boardings.
mod sales;

use crate::network::{Network, Outcome, Status};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub seed: u64,
    pub agents: u32,
    pub storm: bool,
    /// 10,000 basis points means unchanged Meridian prices.
    pub price_bps: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            seed: 42,
            agents: 10_000,
            storm: true,
            price_bps: 10_000,
        }
    }
}

/// V1 streams. Fields are fixed-width little-endian and separated from other
/// World models by a namespace. No dependence on iteration or policy order.
pub fn draw(seed: u64, opportunity: u64, stream: u8) -> u64 {
    use sha2::{Digest, Sha256};
    let hash = Sha256::new()
        .chain_update(b"meridian.week.v1")
        .chain_update(seed.to_le_bytes())
        .chain_update(opportunity.to_le_bytes())
        .chain_update([stream])
        .finalize();
    u64::from_le_bytes(hash[..8].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purpose {
    Work,
    Visit,
    Leisure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traveler {
    pub id: u32,
    pub household: u32,
    pub home: String,
    pub points: u64,
    /// Index into the shared fact ledger. Household decisions appear once.
    pub history: Vec<(u64, Kind)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opportunity {
    pub lead: u32,
    pub party: u16,
    pub from: String,
    pub to: String,
    pub day: u8,
    pub purpose: Purpose,
    pub budget: u64,
    pub competitor: u64,
}
impl Opportunity {
    fn members(&self) -> std::ops::Range<u32> {
        self.lead..self.lead + u32::from(self.party)
    }
    fn id(&self) -> u64 {
        u64::from(self.lead)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Opportunity,
    Search,
    Quote,
    Competitor,
    Wait,
    NoPurchase,
    Missed,
    Hold,
    Expired,
    Purchase,
    Booked,
    Delay,
    Cancelled,
    Reaccommodation,
    Hotel,
    Service,
    Refund,
    Boarding,
    Loyalty,
    Outcome,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Opportunity => "opportunity",
            Self::Search => "search",
            Self::Quote => "quote",
            Self::Competitor => "competitor",
            Self::Wait => "wait",
            Self::NoPurchase => "no_purchase",
            Self::Missed => "missed",
            Self::Hold => "hold",
            Self::Expired => "expired",
            Self::Purchase => "purchase",
            Self::Booked => "booked",
            Self::Delay => "delay",
            Self::Cancelled => "cancelled",
            Self::Reaccommodation => "reaccommodation",
            Self::Hotel => "hotel",
            Self::Service => "service",
            Self::Refund => "refund",
            Self::Boarding => "boarding",
            Self::Loyalty => "loyalty",
            Self::Outcome => "outcome",
        }
    }
}

/// Money columns are positive USD minor units. The kind identifies the account.
/// An opportunity's departure day remains stable through reaccommodation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub seq: u64,
    pub day: u8,
    pub traveler: u32,
    pub opportunity: u64,
    pub kind: String,
    pub flight: Option<u32>,
    pub cents: i64,
    pub points: i64,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Shopping,
    Storm,
    Complete,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Week {
    version: u32,
    phase: Phase,
    pub config: Config,
    pub network: Network,
    pub travelers: Vec<Traveler>,
    pub opportunities: BTreeMap<u64, Opportunity>,
    pub facts: Vec<Fact>,
    fares: BTreeMap<u64, u64>,
    outcomes: Vec<Outcome>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub supply: u64,
    pub boardings: u64,
    pub fares: u64,
    pub refunds: u64,
    pub loyalty: u64,
    pub hotel: u64,
    pub service: u64,
    pub unresolved: u64,
    pub rebooked: u64,
}
impl Week {
    pub fn new(config: Config) -> Result<Self> {
        ensure!(
            (4..=100_000).contains(&config.agents),
            "expected 4 to 100000 travelers"
        );
        ensure!(
            (100..=100_000).contains(&config.price_bps),
            "price multiplier outside synthetic range"
        );
        let mut week = Self {
            version: 1,
            phase: Phase::Shopping,
            config,
            network: Network::week(),
            travelers: vec![],
            opportunities: BTreeMap::new(),
            facts: vec![],
            fares: BTreeMap::new(),
            outcomes: vec![],
        };
        week.populate();
        Ok(week)
    }
    fn log(
        &mut self,
        o: &Opportunity,
        kind: Kind,
        flight: Option<u32>,
        cents: u64,
        detail: impl Into<String>,
    ) {
        let seq = self.facts.len() as u64;
        self.facts.push(Fact {
            seq,
            day: o.day,
            traveler: o.lead,
            opportunity: o.id(),
            kind: kind.name().into(),
            flight,
            cents: cents as i64,
            points: 0,
            detail: detail.into(),
        });
        for id in o.members() {
            self.travelers[id as usize - 1].history.push((seq, kind));
        }
    }
    pub fn mid_storm(&mut self) -> Result<()> {
        ensure!(
            self.version == 1 && self.phase == Phase::Shopping,
            "expected v1 sales phase"
        );
        self.sell()?;
        self.network.start_storm(self.config.storm);
        self.network.validate()?;
        self.phase = Phase::Storm;
        Ok(())
    }
    pub fn finish(&mut self) -> Result<()> {
        ensure!(self.version == 1, "unsupported week checkpoint");
        if self.phase == Phase::Shopping {
            self.mid_storm()?;
        }
        ensure!(self.phase == Phase::Storm, "week already complete");
        let outcomes = self.network.finish();
        for l in self.network.legs.values() {
            self.facts.push(Fact {
                seq: self.facts.len() as u64,
                day: l.day,
                traveler: 0,
                opportunity: 0,
                kind: "supply".into(),
                flight: Some(l.id),
                cents: 0,
                points: 0,
                detail: if l.cancelled { 0 } else { l.capacity }.to_string(),
            });
        }
        for outcome in &outcomes {
            let o = self
                .opportunities
                .get(&outcome.opportunity)
                .ok_or_else(|| anyhow::anyhow!("unknown opportunity"))?
                .clone();
            self.settle(&o, outcome);
        }
        self.outcomes = outcomes;
        self.phase = Phase::Complete;
        self.reconcile()?;
        Ok(())
    }
    fn settle(&mut self, o: &Opportunity, out: &Outcome) {
        for &id in &out.booked {
            let l = &self.network.legs[&id];
            if l.cancelled {
                self.log(o, Kind::Cancelled, Some(id), 0, l.reason.clone());
            } else if l.actual_departure > l.departure || l.actual_arrival > l.arrival {
                let detail = format!(
                    "{} · departure +{} min, arrival +{} min",
                    l.reason,
                    l.actual_departure - l.departure,
                    l.actual_arrival - l.arrival
                );
                self.log(o, Kind::Delay, Some(id), 0, detail);
            }
        }
        if out.status == Status::Rebooked {
            for &id in &out.flown {
                if !out.booked.contains(&id) {
                    self.log(
                        o,
                        Kind::Reaccommodation,
                        Some(id),
                        0,
                        "Earliest arrival that fits the entire party",
                    );
                }
            }
        }
        for (kind, amount, detail) in [
            (Kind::Hotel, out.hotel_cents, "Overnight stay"),
            (Kind::Service, out.service_cents, "Service recovery"),
            (
                Kind::Refund,
                out.refund_cents,
                "Refund to original payment method",
            ),
        ] {
            if amount > 0 {
                self.log(o, kind, None, amount, detail);
            }
        }
        for &id in &out.flown {
            let l = &self.network.legs[&id];
            let detail = format!("{} to {} on {}", l.from, l.to, l.tail);
            for traveler in o.members() {
                for kind in [Kind::Boarding, Kind::Loyalty] {
                    let points = if kind == Kind::Loyalty { 100 } else { 0 };
                    let seq = self.facts.len() as u64;
                    let person = &mut self.travelers[traveler as usize - 1];
                    person.points += points;
                    person.history.push((seq, kind));
                    self.facts.push(Fact {
                        seq,
                        day: o.day,
                        traveler,
                        opportunity: o.id(),
                        kind: kind.name().into(),
                        flight: Some(id),
                        cents: 0,
                        points: points as i64,
                        detail: detail.clone(),
                    });
                }
            }
        }
        self.log(o, Kind::Outcome, None, 0, format!("{:?}", out.status));
    }

    /// Cross-check operational records against commercial receipts, individual
    /// boarding passes, and the independently maintained loyalty balances.
    pub fn reconcile(&self) -> Result<Totals> {
        ensure!(
            self.version == 1 && self.phase == Phase::Complete,
            "expected complete v1 week"
        );
        self.network.validate()?;
        let mut totals = Totals::default();
        let mut supply_by_leg = BTreeMap::new();
        let mut missed = BTreeSet::new();
        let mut reported = BTreeMap::new();
        let mut balances = vec![0_u64; self.travelers.len()];
        let mut receipts = BTreeMap::new();
        let mut settled = BTreeSet::new();
        let mut passes = BTreeSet::new();
        let mut credits = BTreeSet::new();
        let mut on_board = BTreeMap::<u32, u64>::new();
        let mut costs = BTreeMap::<u64, [u64; 3]>::new();
        for (seq, f) in self.facts.iter().enumerate() {
            ensure!(
                f.seq == seq as u64 && f.cents >= 0 && f.points >= 0,
                "invalid ledger row {seq}"
            );
            let amount = f.cents as u64;
            match f.kind.as_str() {
                "supply" => {
                    let id = f
                        .flight
                        .ok_or_else(|| anyhow::anyhow!("missing supply flight"))?;
                    ensure!(
                        supply_by_leg.insert(id, f.detail.parse::<u64>()?).is_none(),
                        "duplicate supply"
                    );
                }
                "missed" => ensure!(missed.insert(f.opportunity), "duplicate missed opportunity"),
                "outcome" => ensure!(
                    reported.insert(f.opportunity, &f.detail).is_none(),
                    "duplicate outcome"
                ),
                "purchase" => ensure!(
                    receipts.insert(f.opportunity, amount).is_none(),
                    "duplicate sale"
                ),
                "boarding" | "loyalty" => {
                    let id = f
                        .flight
                        .ok_or_else(|| anyhow::anyhow!("missing boarding leg"))?;
                    ensure!(
                        self.opportunities
                            .get(&f.opportunity)
                            .is_some_and(|o| o.members().contains(&f.traveler)),
                        "boarding outside household"
                    );
                    let pass = (f.traveler, id);
                    if f.kind == "boarding" {
                        ensure!(passes.insert(pass), "duplicate boarding");
                        *on_board.entry(id).or_default() += 1;
                    } else {
                        *balances
                            .get_mut(f.traveler as usize - 1)
                            .ok_or_else(|| anyhow::anyhow!("unknown traveler"))? += 100;
                        ensure!(credits.insert(pass) && f.points == 100, "bad loyalty entry");
                    }
                }
                "refund" | "hotel" | "service" => {
                    let i = match f.kind.as_str() {
                        "refund" => 0,
                        "hotel" => 1,
                        _ => 2,
                    };
                    let row = costs.entry(f.opportunity).or_default();
                    ensure!(row[i] == 0, "duplicate settlement");
                    row[i] = amount;
                }
                _ => {}
            }
        }
        ensure!(receipts == self.fares, "purchase ledger mismatch");
        ensure!(
            missed.len() + receipts.len() == self.opportunities.len()
                && self
                    .opportunities
                    .keys()
                    .all(|id| missed.contains(id) ^ receipts.contains_key(id)),
            "every opportunity needs a sale or miss"
        );
        ensure!(
            supply_by_leg.len() == self.network.legs.len(),
            "supply count mismatch"
        );
        ensure!(reported.len() == receipts.len(), "missing outcome");
        ensure!(
            balances
                .iter()
                .copied()
                .eq(self.travelers.iter().map(|t| t.points)),
            "traveler loyalty balance mismatch"
        );
        ensure!(
            passes == credits,
            "points issued without a matching boarding"
        );
        for out in &self.outcomes {
            let id = out.opportunity;
            ensure!(
                receipts.contains_key(&id) && settled.insert(id),
                "unmatched or duplicate outcome"
            );
            ensure!(
                reported
                    .get(&id)
                    .is_some_and(|detail| **detail == format!("{:?}", out.status)),
                "outcome mismatch"
            );
            let party = &self.opportunities[&id];
            ensure!(party.party == out.party, "party split");
            ensure!(out.refund_cents <= receipts[&id], "refund exceeds fare");
            ensure!(
                costs.remove(&id).unwrap_or_default()
                    == [out.refund_cents, out.hotel_cents, out.service_cents],
                "settlement mismatch"
            );
            for &leg in &out.flown {
                ensure!(self.network.legs.contains_key(&leg), "unknown boarding leg");
                for person in party.members() {
                    ensure!(passes.remove(&(person, leg)), "missing boarding");
                }
            }
            let affected = out.booked.iter().any(|id| self.network.legs[id].cancelled);
            match out.status {
                Status::Flown => ensure!(
                    !affected && out.booked == out.flown,
                    "unresolved cancellation"
                ),
                Status::Rebooked => totals.rebooked += u64::from(out.party),
                Status::Refunded => ensure!(out.refund_cents > 0, "missing refund"),
                Status::Unresolved => totals.unresolved += u64::from(out.party),
            }
            totals.refunds += out.refund_cents;
            totals.hotel += out.hotel_cents;
            totals.service += out.service_cents;
        }
        ensure!(
            passes.is_empty() && costs.is_empty() && settled.len() == receipts.len(),
            "unmatched obligation"
        );
        for l in self.network.legs.values() {
            let supply = if l.cancelled {
                0
            } else {
                u64::from(l.capacity)
            };
            ensure!(
                supply_by_leg.get(&l.id) == Some(&supply),
                "supply mismatch on {}",
                l.id
            );
            let count = on_board.get(&l.id).copied().unwrap_or_default();
            ensure!(
                count <= supply && count == u64::from(l.boarded),
                "boarding mismatch on {}",
                l.id
            );
            totals.boardings += count;
            totals.supply += supply;
        }
        totals.fares = receipts.values().sum();
        totals.loyalty = self.travelers.iter().map(|t| t.points).sum();
        ensure!(
            totals.loyalty == 100 * totals.boardings,
            "loyalty ledger mismatch"
        );
        Ok(totals)
    }
}
