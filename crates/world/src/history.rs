//! DTW synthetic history V1. UTC day boundaries are committed after settlement
//! and advance shopping. Households keep their location and experience across
//! days. An opportunity lasts through its final search and any future trip.
mod calendar;
mod choice;
mod operations;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use calendar::date;
use choice::Intent;
pub use choice::draw;
use operations::{Aircraft, Reservation};

const HUB: u8 = 0;
const AIRPORTS: [&str; 4] = ["DTW", "SEA", "MSP", "JFK"];
const START: i32 = -365;
const END: i32 = 366;
const MAX_LEAD: i32 = 28;
const FLIGHTS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Proxy {
    Sea,
    Msp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub seed: u64,
    pub agents: u32,
    pub storm: bool,
    pub fare_cents: u32,
    pub demand_bps: u32,
    /// V2 bounds holiday intensity at the summer level and weights SEA and
    /// MSP as destinations. DTW and the held-out spoke retain weight 10,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_v2: Option<[u16; 2]>,
    /// V3 reuses V2 training weights and transfers the nearest training
    /// spoke to the unseen destination. Intensities are percentages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seasons_v3: Option<[u16; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_v3: Option<Proxy>,
}

impl Config {
    fn valid_demand(self) -> bool {
        (1..=20000).contains(&self.demand_bps)
            && self.seasons_v3.is_some() == self.proxy_v3.is_some()
            && self.seasons_v3.is_none_or(|[base, peak]| {
                self.profile_v2.is_some() && base > 0 && base < peak && peak <= 260
            })
            && self
                .profile_v2
                .is_none_or(|weights| weights.iter().all(|w| (1..=20000).contains(w)))
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            seed: 42,
            agents: 10000,
            storm: true,
            fare_cents: 18000,
            demand_bps: 10000,
            profile_v2: None,
            seasons_v3: None,
            proxy_v3: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub day: i32,
    pub seq: u64,
    pub kind: String,
    pub traveler: u32,
    pub opportunity: u64,
    pub flight: u64,
    pub route: String,
    pub cents: u64,
    pub units: u32,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Household {
    // Consecutive IDs [lead,lead+party) share the same trip and earn the
    // same points per member. Each individual belongs to exactly one party.
    lead: u32,
    party: u32,
    home: u8,
    location: u8,
    frequent: bool,
    points_each: u32,
    disruptions: u32,
    completed: u32,
    active: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    version: u8,
    pub config: Config,
    pub day: i32,
    next_seq: u64,
    residents: Vec<Household>,
    fleet: [Aircraft; 6],
    waiting: Vec<Intent>,
    manifest: BTreeMap<i32, Vec<Reservation>>,
}

struct Journal {
    day: i32,
    seq: u64,
    entries: Vec<Fact>,
}

fn route(origin: u8, destination: u8) -> String {
    format!(
        "{}-{}",
        AIRPORTS[origin as usize], AIRPORTS[destination as usize]
    )
}

impl Journal {
    fn record(
        &mut self,
        kind: &str,
        intent: Option<&Intent>,
        leg: Option<&operations::Leg>,
        cents: u64,
        units: u32,
        detail: serde_json::Value,
    ) {
        let (traveler, opportunity) = intent.map_or((0, 0), |i| (i.lead, i.key));
        let route = if let Some(l) = leg {
            route(l.from, l.to)
        } else {
            let i = intent.expect("journey event");
            route(i.from, i.to)
        };
        self.entries.push(Fact {
            day: self.day,
            seq: self.seq,
            kind: kind.into(),
            traveler,
            opportunity,
            flight: leg.map_or(0, |l| l.id),
            route,
            cents,
            units,
            detail: detail.to_string(),
        });
        self.seq += 1;
    }
}

impl History {
    pub fn new(config: Config) -> Result<Self> {
        Self::cold(config, START)
    }
    pub fn cold(config: Config, day: i32) -> Result<Self> {
        ensure!(
            (1..=250_000).contains(&config.agents),
            "population outside 1..=250000"
        );
        ensure!(
            (1..=1_000_000).contains(&config.fare_cents),
            "fare outside fixture range"
        );
        ensure!(config.valid_demand(), "demand multiplier out of range");
        ensure!((START..END).contains(&day), "invalid starting day");
        let mut lead = 1;
        let mut residents = vec![];
        while lead <= config.agents {
            let random = |stream| draw(config.seed, 0, lead, stream);
            let party = if lead < config.agents && random(1) % 100 < 25 {
                2
            } else {
                1
            };
            let home = match random(2) % 100 {
                0..=39 => HUB,
                40..=59 => 1,
                60..=79 => 2,
                _ => 3,
            };
            residents.push(Household {
                lead,
                party,
                home,
                location: home,
                frequent: random(3) % 100 < 25,
                points_each: 0,
                disruptions: 0,
                completed: 0,
                active: None,
            });
            lead += party;
        }
        Ok(Self {
            version: 1,
            config,
            day,
            next_seq: 0,
            residents,
            fleet: std::array::from_fn(Aircraft::new),
            waiting: vec![],
            manifest: BTreeMap::new(),
        })
    }
    pub fn pending(&self) -> usize {
        self.waiting.len() + self.manifest.values().map(Vec::len).sum::<usize>()
    }
    /// Settled balances are per person even for shared trips.
    pub fn points(&self) -> u64 {
        self.residents
            .iter()
            .map(|h| u64::from(h.points_each) * u64::from(h.party))
            .sum()
    }
    pub fn repeat_travelers(&self) -> u32 {
        self.residents
            .iter()
            .filter(|h| h.completed > 1)
            .map(|h| h.party)
            .sum()
    }
    pub fn future_bookings(&self) -> usize {
        self.manifest.values().map(Vec::len).sum()
    }
    /// Verify checkpoint shape and every future resource against the ledger.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && (START..=END).contains(&self.day),
            "unsupported history"
        );
        ensure!(
            (1..=250_000).contains(&self.config.agents)
                && self.config.valid_demand()
                && (1..=1_000_000).contains(&self.config.fare_cents),
            "invalid configuration"
        );
        let mut lead = 1;
        let mut active = BTreeSet::new();
        for h in &self.residents {
            ensure!(
                h.lead == lead && (1..=2).contains(&h.party) && h.location < 4 && h.home < 4,
                "invalid household"
            );
            lead += h.party;
            if let Some(key) = h.active {
                ensure!(active.insert(key), "duplicate opportunity");
            }
        }
        ensure!(lead == self.config.agents + 1, "population mismatch");
        let mut check = |i: &Intent| -> Result<()> {
            let h = self
                .residents
                .get(i.household)
                .ok_or_else(|| anyhow::anyhow!("unknown household"))?;
            ensure!(
                i.lead == h.lead
                    && h.active == Some(i.key)
                    && active.remove(&i.key)
                    && i.from == h.location
                    && i.to < 4
                    && i.from != i.to
                    && h.party == i.party,
                "invalid future journey"
            );
            ensure!(
                i.created < self.day && i.depart >= self.day && i.depart - i.created <= MAX_LEAD,
                "invalid date"
            );
            Ok(())
        };
        for i in &self.waiting {
            check(i)?;
        }
        for (&day, bookings) in &self.manifest {
            let mut used = [0u32; FLIGHTS];
            for b in bookings {
                check(&b.intent)?;
                ensure!(
                    day == b.intent.depart
                        && (b.intent.created..=b.intent.created + 1).contains(&b.sale_day)
                        && b.sale_day < self.day
                        && b.wave < 2
                        && b.cents == b.intent.fare(self.config) * u64::from(b.intent.party),
                    "invalid booking"
                );
                for idx in b.intent.path(b.wave) {
                    used[idx] += b.intent.party;
                }
            }
            ensure!(
                used.iter().all(|&u| u <= u32::from(self.config.capacity())),
                "overbooked"
            );
        }
        ensure!(active.is_empty(), "missing obligation");
        for (i, tail) in self.fleet.iter().enumerate() {
            tail.check(i, self.day)?;
        }
        Ok(())
    }

    pub fn advance(&mut self, workers: usize) -> Result<Vec<Fact>> {
        ensure!(
            self.version == 1 && (START..END).contains(&self.day),
            "outside simulated years"
        );
        ensure!((1..=64).contains(&workers), "expected 1..=64 workers");
        ensure!(self.config.valid_demand(), "invalid demand profile");
        let mut journal = Journal {
            day: self.day,
            seq: self.next_seq,
            entries: vec![],
        };
        self.operate(&mut journal)?;
        self.shop(workers, &mut journal)?;
        self.next_seq = journal.seq;
        self.day += 1;
        Ok(journal.entries)
    }
}
