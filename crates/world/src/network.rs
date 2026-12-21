//! Synthetic operating week. All instants are UTC minutes from 2026-10-29 00:00Z.
//! Day identifies the origin's local service date. Capacity is managed allotment,
//! including two protected rescue seats on a partner service.
mod operations;
mod timetable;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use timetable::{local_day, local_minute, utc};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Leg {
    pub id: u32,
    pub from: String,
    pub to: String,
    pub day: u8,
    pub tail: String,
    pub departure: i32,
    pub arrival: i32,
    pub capacity: u16,
    pub booked: u16,
    pub rescue_only: bool,
    pub actual_departure: i32,
    pub actual_arrival: i32,
    pub cancelled: bool,
    pub reason: String,
    pub boarded: u16,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Status {
    Flown,
    Rebooked,
    Refunded,
    Unresolved,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Outcome {
    pub opportunity: u64,
    pub party: u16,
    pub booked: Vec<u32>,
    pub flown: Vec<u32>,
    pub status: Status,
    pub refund_cents: u64,
    pub hotel_cents: u64,
    pub service_cents: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Purchase {
    party: u16,
    path: Vec<u32>,
    fare_cents: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Network {
    pub legs: BTreeMap<u32, Leg>,
    initial: BTreeMap<String, String>,
    departures: BTreeMap<String, Vec<u32>>,
    sales: BTreeMap<u64, Purchase>,
    /// Some means sales have closed and direct weather effects are known.
    storm: Option<bool>,
}

fn minimum(hub: &str) -> i32 {
    match hub {
        "MSP" => 35,
        "DTW" => 45,
        "HND" => 90,
        _ => 60,
    }
}
const MAX_TRANSIT: i32 = 12 * 60;
const TURN: i32 = 45;

impl Network {
    /// Check the scheduled rotation and, after disruption, the operated one.
    pub fn validate(&self) -> Result<()> {
        ensure!(self.departures == self.index(), "stale departure index");
        for (&id, l) in &self.legs {
            ensure!(
                l.id == id
                    && l.from != l.to
                    && l.departure < l.arrival
                    && local_day(&l.from, l.departure) == i32::from(l.day),
                "bad scheduled leg {id}"
            );
            ensure!(
                l.booked <= l.capacity
                    && l.boarded <= l.capacity
                    && (!l.cancelled || l.boarded == 0),
                "capacity error on {id}"
            );
            ensure!(
                l.actual_departure >= l.departure
                    && l.actual_arrival - l.arrival == l.actual_departure - l.departure,
                "bad timing on {id}"
            );
        }
        for actual in [false, true] {
            let mut positions: BTreeMap<_, _> = self
                .initial
                .iter()
                .map(|(k, v)| (k, (v, i32::MIN)))
                .collect();
            for l in self.rotation() {
                if actual && l.cancelled {
                    continue;
                }
                let (station, ready) = positions
                    .get_mut(&l.tail)
                    .ok_or_else(|| anyhow::anyhow!("unknown tail {}", l.tail))?;
                ensure!(**station == l.from, "{} teleports on {}", l.tail, l.id);
                let (dep, arr) = if actual {
                    (l.actual_departure, l.actual_arrival)
                } else {
                    (l.departure, l.arrival)
                };
                ensure!(
                    dep >= *ready,
                    "{} overlapping assignment on {}",
                    l.tail,
                    l.id
                );
                *station = &l.to;
                *ready = arr + TURN;
            }
        }
        Ok(())
    }
    fn rotation(&self) -> Vec<&Leg> {
        let mut list: Vec<_> = self.legs.values().collect();
        list.sort_by_key(|l| (l.departure, l.id));
        list
    }
    fn index(&self) -> BTreeMap<String, Vec<u32>> {
        let mut index: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for l in self.rotation() {
            index.entry(l.from.clone()).or_default().push(l.id);
        }
        index
    }
    fn window(&self, from: &str, start: i32, end: i32) -> impl Iterator<Item = &Leg> {
        let ids = self
            .departures
            .get(from)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let lo = ids.partition_point(|i| self.legs[i].departure < start);
        ids[lo..]
            .iter()
            .map(|id| &self.legs[id])
            .take_while(move |l| l.departure <= end)
    }
    /// One or two legs with a local-date first departure, shortest arrival first.
    pub fn search(&self, from: &str, to: &str, day: u8, party: u16) -> Vec<Vec<u32>> {
        if self.storm.is_some()
            || !(1..=9).contains(&party)
            || from == to
            || day > 6
            || !self.departures.contains_key(from)
        {
            return vec![];
        }
        let available = |l: &&Leg| !l.rescue_only && l.capacity - l.booked >= party;
        let mut paths = vec![];
        for first in self
            .window(from, utc(from, day, 0), utc(from, day + 1, 0) - 1)
            .filter(available)
        {
            if first.to == to {
                paths.push(vec![first.id]);
                continue;
            }
            for next in self
                .window(
                    &first.to,
                    first.arrival + minimum(&first.to),
                    first.arrival + MAX_TRANSIT,
                )
                .filter(available)
            {
                if next.to == to {
                    paths.push(vec![first.id, next.id]);
                }
            }
        }
        paths.sort_by_key(|p| (self.legs[p.last().unwrap()].arrival, p.len()));
        paths
    }
    /// Post a paid P2 booking only after revalidating the full current path.
    pub fn book(&mut self, opportunity: u64, party: u16, path: &[u32], fare_cents: u64) -> bool {
        if let Some(old) = self.sales.get(&opportunity) {
            return old.party == party && old.path == path && old.fare_cents == fare_cents;
        }
        let Some(a) = path.first().and_then(|i| self.legs.get(i)) else {
            return false;
        };
        let Some(b) = path.last().and_then(|i| self.legs.get(i)) else {
            return false;
        };
        if !self
            .search(&a.from, &b.to, a.day, party)
            .iter()
            .any(|p| p == path)
        {
            return false;
        }
        for id in path {
            self.legs.get_mut(id).unwrap().booked += party
        }
        self.sales.insert(
            opportunity,
            Purchase {
                party,
                path: path.to_vec(),
                fare_cents,
            },
        );
        true
    }
}
