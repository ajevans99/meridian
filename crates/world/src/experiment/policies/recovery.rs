//! Disrupted P4 itineraries, synthetic uncommitted rescue allotments.
//! Hold viable inbound legs fixed. Only the final leg can be reassigned.
use super::{Decision, Evidence, Policy, Pool, Proposal};
use crate::network::{Network, local_day, utc};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
struct Request {
    id: u64,
    party: u16,
    original: u32,
    ready: i32,
    // (arrival delay in minutes, replacement leg)
    choices: Vec<(i32, u32)>,
}

type Seats = BTreeMap<u32, u16>;
type Plan = (i64, Vec<(i32, u32)>);

// Dynamic programming by ordered party prefix and remaining leg allotments.
// Keep the lexicographically earliest prefix on equal passenger delay.
// Greedy considers only the first feasible flight per party.
fn solve(requests: &[Request], capacity: Seats, greedy: bool) -> Option<Plan> {
    let mut states = BTreeMap::from([(capacity, (0, Vec::new()))]);
    for request in requests {
        let mut next = BTreeMap::<Seats, Plan>::new();
        for (seats, (total, path)) in states {
            for &(delay, flight) in &request.choices {
                if seats[&flight] < request.party {
                    continue;
                }
                let mut remaining = seats.clone();
                *remaining.get_mut(&flight).unwrap() -= request.party;
                let mut chosen = path.clone();
                chosen.push((delay, flight));
                let plan = (total + i64::from(delay) * i64::from(request.party), chosen);
                let entry = next.entry(remaining).or_insert_with(|| plan.clone());
                if plan < *entry {
                    *entry = plan;
                }
                if greedy {
                    break;
                }
            }
        }
        states = next;
    }
    states.into_values().min()
}

pub(super) fn run(pool: &Pool, policy: Policy) -> Result<Proposal> {
    let mut network = Network::week();
    for t in &pool.travelers {
        let path: &[u32] = match t.route.as_str() {
            "SEA-DTW-JFK" => &[3101, 3302],
            "DTW-MSP" => &[3401],
            _ => anyhow::bail!("unsupported storm route"),
        };
        ensure!(
            network.book(t.id, t.party, path, 26000 * u64::from(t.party)),
            "invalid original booking"
        );
    }
    network.start_storm(true);
    network.validate()?;
    let now = utc("DTW", 3, 870);
    let legs = &network.legs;
    let seats = Seats::from([(3701, 2), (4302, 4), (3202, 2), (4401, 4)]);
    ensure!(
        seats.values().sum::<u16>() == pool.seat_budget,
        "rescue budget mismatch"
    );
    for (&id, &count) in &seats {
        ensure!(
            count <= legs[&id].capacity - legs[&id].booked,
            "insufficient rescue capacity"
        );
    }
    let mut requests = Vec::new();
    for t in &pool.travelers {
        let (original, ready) = if t.route == "SEA-DTW-JFK" {
            (3302, legs[&3101].actual_arrival + 45)
        } else {
            (3401, now)
        };
        let old = &legs[&original];
        ensure!(
            old.cancelled || old.actual_departure < ready,
            "protected viable itinerary"
        );
        let mut choices = Vec::new();
        for &id in seats.keys() {
            let leg = &legs[&id];
            if !leg.cancelled
                && leg.from == old.from
                && leg.to == old.to
                && (ready..=ready + 1440).contains(&leg.actual_departure)
            {
                choices.push((leg.actual_arrival - old.arrival, id));
            }
        }
        choices.sort_unstable();
        requests.push(Request {
            id: t.id,
            party: t.party,
            original,
            ready,
            choices,
        });
    }
    requests.sort_by_key(|r| r.id);
    let greedy = policy == Policy::Greedy;
    let (_, assignment) = solve(&requests, seats.clone(), greedy)
        .ok_or_else(|| anyhow::anyhow!("cannot cover all disrupted parties"))?;
    let mut result = Proposal::default();
    let mut delays = Vec::new();
    let mut overnight = 0;
    let mut cost = 0;
    for (request, &(delay, id)) in requests.iter().zip(&assignment) {
        let earliest = request.choices[0].1;
        let earliest_seats = seats[&earliest];
        let earliest_parties = requests
            .iter()
            .zip(&assignment)
            .filter(|(_, (_, leg))| *leg == earliest)
            .map(|(r, _)| r.id)
            .collect::<Vec<_>>();
        let party = i64::from(request.party);
        delays.extend(std::iter::repeat_n(
            i64::from(delay),
            usize::from(request.party),
        ));
        let hotel = local_day("DTW", legs[&id].actual_departure) > local_day("DTW", now);
        overnight += i64::from(hotel) * party;
        cost += 2500 * party + 18000 * i64::from(hotel);
        let disruption = if request.original == 3302 {
            "3101 arrived at reopening, 45 min connection required"
        } else {
            "3401 cancelled"
        };
        let rule = if greedy {
            "Earliest feasible arrival in ID order"
        } else {
            "Minimum total passenger delay across intact parties"
        };
        result.decisions.push(Decision {
            id: request.id,
            minute: now,
            value: i64::from(delay),
            outcome: format!("Leg {id} · {delay} min late"),
            reason: format!(
                "{disruption}. {rule}. Party of {party} ready at minute {}, departs at {}. Leg {earliest} has {earliest_seats} rescue seats assigned to party IDs {earliest_parties:?}.",
                request.ready, legs[&id].actual_departure
            ),
            evidence: Evidence::Recovery {
                original: request.original,
                ready: request.ready,
                replacement: id,
                earliest,
                earliest_seats,
                earliest_parties,
            },
            source: format!(
                "P4 DTW storm · original {} · options {:?}",
                request.original,
                request
                    .choices
                    .iter()
                    .map(|&(_, id)| id)
                    .collect::<Vec<_>>()
            ),
        });
    }
    delays.sort_unstable();
    let percentile = |p: usize| delays[(delays.len() * p).div_ceil(100) - 1];
    result.metrics = [
        ("delay_minutes", delays.iter().sum::<i64>()),
        (
            "stranded_24h",
            delays.iter().filter(|&&d| d > 1440).count() as i64,
        ),
        ("overnight", overnight),
        ("household_splits", 0),
        ("cost_cents", cost),
        ("p50_minutes", percentile(50)),
        ("p95_minutes", percentile(95)),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::{Study, pool};
    use super::*;

    #[test]
    fn matches_exhaustive_enumeration_including_infeasible_budgets() {
        let requests = [1, 2, 2, 1]
            .into_iter()
            .enumerate()
            .map(|(i, party)| Request {
                id: i as u64,
                party,
                original: 42,
                ready: 0,
                choices: vec![(10 + i as i32, 1), (75, 2), (155, 3)],
            })
            .collect::<Vec<_>>();
        for a in 0..=4 {
            for b in 0..=4 {
                for c in 0..=4 {
                    let expected = (0..3usize.pow(4))
                        .filter_map(|mut code| {
                            let mut used = [0; 3];
                            let mut total = 0;
                            for request in &requests {
                                let index = code % 3;
                                code /= 3;
                                used[index] += request.party;
                                total +=
                                    i64::from(request.choices[index].0) * i64::from(request.party);
                            }
                            (used[0] <= a && used[1] <= b && used[2] <= c).then_some(total)
                        })
                        .min();
                    assert_eq!(
                        solve(&requests, Seats::from([(1, a), (2, b), (3, c)]), false).map(|p| p.0),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn storm_respects_protected_prefix_and_shows_both_sides() {
        let p = pool(Study::Rebooking);
        let a = run(&p, Policy::Greedy).unwrap();
        let b = run(&p, Policy::Assignment).unwrap();
        for proposal in [&a, &b] {
            let mut used = BTreeMap::<u32, u16>::new();
            for (t, d) in p.travelers.iter().zip(&proposal.decisions) {
                let Evidence::Recovery {
                    replacement: id, ..
                } = d.evidence
                else {
                    panic!("missing recovery evidence")
                };
                if t.route == "SEA-DTW-JFK" {
                    assert!(matches!(id, 3701 | 4302));
                } else {
                    assert!(matches!(id, 3202 | 4401));
                }
                *used.entry(id).or_default() += t.party;
            }
            assert!(used[&3701] <= 2 && used[&3202] <= 2 && used[&4302] <= 4 && used[&4401] <= 4);
        }
        assert!(a.decisions[0].value < b.decisions[0].value);
        assert!(a.decisions[1].value > b.decisions[1].value);
        assert!(a.metrics["delay_minutes"] > b.metrics["delay_minutes"]);
    }
}
