//! A bounded DTW–SEA departure allotment. Monetary inputs are cents.
//! Common opportunity draws stay keyed to the traveler across treatments.
use super::{Decision, Evidence, Pool, Proposal};
use crate::week::draw;
use std::collections::BTreeMap;

const MILES: i64 = 1927; // fixed synthetic stage length
const LATE: i32 = 4200;
const LOW: i64 = 30000;
const HIGH: i64 = 37500;

pub(super) fn run(pool: &Pool, protected: u16, seed: u64, sensitivity: u16) -> Proposal {
    let mut queue = BTreeMap::new();
    for traveler in &pool.travelers {
        let id = traveler.id;
        let minute = if traveler.cohort == "late" {
            LATE + (id as i32 - 17) * 100
        } else {
            10 + (id as i32 - 1) * 100
        };
        queue.insert((minute, id), false);
    }
    let mut result = Proposal::default();
    let mut remaining = pool.seat_budget;
    let mut revenue = 0;
    let mut spill = 0;
    let mut waits = 0;
    let mut late_sales = 0;
    while let Some(((minute, id), retry)) = queue.pop_first() {
        let random = |stream| (draw(seed, id, stream) % 10001) as i64;
        let late = minute >= LATE;
        // Returning shoppers keep their original preferences. Outside fares
        // refresh on return. New late arrivals have a higher budget.
        let base = if late && !retry { 35000 } else { 27500 };
        let budget = (base + random(60) * 3 / 2) * i64::from(sensitivity) / 100;
        let competitor = 30500 + random(if retry { 62 } else { 61 });
        let fare = if late || remaining <= protected {
            HIGH
        } else {
            LOW
        };
        let own_cost = fare - (random(63) - 5000) / 2;
        let available = remaining > 0 && fare <= budget;
        let outside = competitor <= budget;
        let before = remaining;
        let (outcome, value) = if available && (!outside || own_cost <= competitor) {
            remaining -= 1;
            revenue += fare;
            late_sales += i64::from(late);
            ("purchased", fare)
        } else if !late && (!outside || random(64) < 2500) {
            // Waiting schedules a new choice exactly once. No future draw is
            // consumed by shoppers who bought at either provider.
            waits += 1;
            queue.insert((5100 + id as i32 * 10, id), true);
            ("wait", 0)
        } else if outside {
            spill += 1;
            ("competitor", 0)
        } else {
            ("no purchase", 0)
        };
        let offer = if before == 0 {
            "sold out".into()
        } else {
            format!("{fare}¢ (adjusted {own_cost}¢)")
        };
        result.decisions.push(Decision {
            id,
            minute,
            outcome: outcome.into(),
            value,
            reason: format!(
                "{before} seats left. Discount closes at {protected} seats or late release. Offer {offer}, competitor {competitor}¢, budget {budget}¢."
            ),
            source: format!(
                "DTW–SEA 3102 · seed {seed} · opportunity {id} · {} · WTP {sensitivity}%",
                if retry {"return"} else {"initial"}
            ),
            evidence: Evidence::Choice {
                seats_left: before,
                offer_cents: (before > 0).then_some(fare),
                adjusted_cents: (before > 0).then_some(own_cost),
                competitor_cents: competitor,
                budget_cents: budget,
                retry,
            },
        });
    }
    let capacity = i64::from(pool.seat_budget);
    let filled = capacity - i64::from(remaining);
    let n = pool.travelers.len() as i64;
    result.metrics = [
        ("revenue_cents", revenue),
        ("competitor_spill", spill),
        ("filled_seats", filled),
        ("load_bp", filled * 10000 / capacity),
        ("conversion_bp", filled * 10000 / n),
        (
            "yield_microdollars",
            revenue * 10000 / (filled.max(1) * MILES),
        ),
        ("rasm_microdollars", revenue * 10000 / (capacity * MILES)),
        ("late_sales", late_sales),
        ("waits", waits),
        ("no_purchase", n - filled - spill),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    result
}

#[cfg(test)]
mod tests {
    use super::super::{Study, pool};
    use super::*;

    #[test]
    fn repricing_recomputes_demand_and_conserves_opportunities() {
        let p = pool(Study::Pricing);
        let mut displaced = false;
        let mut changed_waits = false;
        let mut changed_spill = false;
        for seed in 0..32 {
            let a = run(&p, 0, seed, 100);
            let b = run(&p, 4, seed, 100);
            changed_waits |= a.metrics["waits"] != b.metrics["waits"];
            changed_spill |= a.metrics["competitor_spill"] != b.metrics["competitor_spill"];
            for result in [&a, &b] {
                let m = &result.metrics;
                assert!(m["filled_seats"] <= 12);
                assert_eq!(
                    m["revenue_cents"],
                    result.decisions.iter().map(|d| d.value).sum::<i64>()
                );
                assert_eq!(
                    m["no_purchase"] + m["competitor_spill"] + m["filled_seats"],
                    24
                );
                for id in 1..=24 {
                    assert_eq!(
                        result
                            .decisions
                            .iter()
                            .filter(|d| d.id == id && d.outcome != "wait")
                            .count(),
                        1
                    );
                }
            }
            displaced |= a.decisions.iter().any(|d| {
                d.value == LOW && !b.decisions.iter().any(|e| e.id == d.id && e.value > 0)
            });
        }
        assert!(displaced && changed_waits && changed_spill);
    }

    #[test]
    fn removing_future_arrivals_cannot_change_earlier_choices() {
        let mut p = pool(Study::Pricing);
        let early = |p: &Pool| {
            run(p, 4, 11, 100)
                .decisions
                .into_iter()
                .filter(|d| d.minute < LATE)
                .collect::<Vec<_>>()
        };
        let original = early(&p);
        p.travelers.retain(|t| t.cohort == "early");
        assert_eq!(original, early(&p));
    }
}
