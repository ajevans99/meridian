//! Point-in-time study proposals. None of these paths mutate airline inventory.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod pricing;
mod recovery;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum Policy {
    Greedy,
    Assignment,
    Loyalty { tenure_weight: u16 },
    Pricing { protected_seats: u16 },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub enum Study {
    Rebooking,
    Upgrades,
    Pricing,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    pub travelers: Vec<Traveler>,
    pub seat_budget: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Traveler {
    pub id: u64,
    pub route: String,
    pub cabin: String,
    pub cohort: String,
    pub party: u16,
    pub tenure: u16,
    pub spend: u16,
    pub activity: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub id: u64,
    pub minute: i32,
    pub outcome: String,
    pub reason: String,
    pub source: String,
    pub value: i64,
    pub evidence: Evidence,
}

/// Machine-readable inputs behind the concise passenger explanation.
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum Evidence {
    Recovery {
        original: u32,
        ready: i32,
        replacement: u32,
        earliest: u32,
        earliest_seats: u16,
        earliest_parties: Vec<u64>,
    },
    Upgrade {
        score: u32,
        rank: usize,
    },
    Choice {
        seats_left: u16,
        offer_cents: Option<i64>,
        adjusted_cents: Option<i64>,
        competitor_cents: i64,
        budget_cents: i64,
        retry: bool,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub metrics: BTreeMap<String, i64>,
    pub decisions: Vec<Decision>,
}

pub fn pool(study: Study) -> Pool {
    let mut travelers = Vec::new();
    let mut add = |route: &str, cohort: &str, party, (tenure, spend, activity)| {
        travelers.push(Traveler {
            id: travelers.len() as u64 + 1,
            route: route.into(),
            cabin: "economy".into(),
            cohort: cohort.into(),
            party,
            tenure,
            spend,
            activity,
        });
    };
    let seat_budget = match study {
        Study::Rebooking => {
            for route in ["SEA-DTW-JFK", "DTW-MSP"] {
                for party in [1, 2, 2] {
                    add(
                        route,
                        if party == 1 { "solo" } else { "family" },
                        party,
                        (0, 0, 0),
                    );
                }
            }
            12
        }
        Study::Upgrades => {
            for data in [
                (1, 38, 9),
                (10, 8, 5),
                (3, 25, 10),
                (7, 20, 9),
                (9, 5, 2),
                (2, 26, 10),
                (12, 4, 4),
                (4, 12, 6),
            ] {
                add(
                    "DTW-SEA",
                    if data.0 >= 6 { "veteran" } else { "recent" },
                    1,
                    data,
                );
            }
            3
        }
        Study::Pricing => {
            for i in 0..24 {
                add(
                    "DTW-SEA",
                    if i < 16 { "early" } else { "late" },
                    1,
                    (0, 0, 0),
                );
            }
            12
        }
    };
    Pool {
        travelers,
        seat_budget,
    }
}

pub fn metrics(study: Study) -> &'static [&'static str] {
    match study {
        Study::Rebooking => &[
            "delay_minutes",
            "stranded_24h",
            "overnight",
            "household_splits",
            "cost_cents",
            "p50_minutes",
            "p95_minutes",
        ],
        Study::Upgrades => &[
            "tenure_years_awarded",
            "awards",
            "spend_awarded",
            "activity_awarded",
        ],
        Study::Pricing => &[
            "revenue_cents",
            "competitor_spill",
            "filled_seats",
            "load_bp",
            "conversion_bp",
            "yield_microdollars",
            "rasm_microdollars",
            "late_sales",
            "waits",
            "no_purchase",
        ],
    }
}

pub fn evaluate(policy: Policy, pool: &Pool, seed: u64, sensitivity: u16) -> Result<Proposal> {
    match policy {
        Policy::Greedy | Policy::Assignment => recovery::run(pool, policy),
        Policy::Loyalty { tenure_weight } => {
            ensure!(tenure_weight <= 100, "invalid tenure weight");
            Ok(upgrades(pool, tenure_weight))
        }
        Policy::Pricing { protected_seats } => {
            ensure!(
                protected_seats <= pool.seat_budget && matches!(sensitivity, 80 | 100 | 120),
                "invalid pricing parameters"
            );
            Ok(pricing::run(pool, protected_seats, seed, sensitivity))
        }
    }
}

fn upgrades(pool: &Pool, weight: u16) -> Proposal {
    let mut ranking = pool
        .travelers
        .iter()
        .map(|t| {
            let score = u32::from(weight) * u32::from(t.tenure)
                + u32::from(t.spend)
                + u32::from(t.activity);
            (std::cmp::Reverse(score), t.id)
        })
        .collect::<Vec<_>>();
    ranking.sort_unstable();
    let mut result = Proposal::default();
    for t in &pool.travelers {
        let index = ranking.iter().position(|&(_, id)| id == t.id).unwrap();
        let awarded = index < usize::from(pool.seat_budget);
        let (std::cmp::Reverse(score), _) = ranking[index];
        let value = i64::from(awarded);
        for (key, amount) in [
            ("awards", 1),
            ("tenure_years_awarded", t.tenure),
            ("spend_awarded", t.spend),
            ("activity_awarded", t.activity),
        ] {
            *result.metrics.entry(key.into()).or_default() += value * i64::from(amount);
        }
        result.decisions.push(Decision {
            id: t.id,
            minute: 5400,
            outcome: if awarded { "awarded" } else { "waitlisted" }.into(),
            reason: format!(
                "Rank {} for {} seats. Score {score} = {weight} × {} years + {} spend units + {} segments. Lowest ID breaks ties.",
                index + 1, pool.seat_budget, t.tenure, t.spend, t.activity
            ),
            source: format!("DTW–SEA 3102 · frozen loyalty record {}", t.id),
            value,
            evidence: Evidence::Upgrade {score, rank: index+1},
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loyalty_keeps_frozen_pool_and_breaks_cutoff_ties_by_id() {
        let mut p = pool(Study::Upgrades);
        let frozen = p.clone();
        let winners = |pool: &Pool, weight| {
            let mut winners = upgrades(pool, weight)
                .decisions
                .into_iter()
                .filter(|d| d.value == 1)
                .map(|d| d.id)
                .collect::<Vec<_>>();
            winners.sort_unstable();
            winners
        };
        assert_eq!(winners(&p, 1), [1, 3, 6]);
        assert_eq!(winners(&p, 8), [2, 4, 7]);
        assert_eq!(p, frozen);
        p.seat_budget = 2;
        p.travelers.reverse();
        assert_eq!(winners(&p, 1), [1, 3]);
    }
}
