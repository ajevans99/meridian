//! Shadow admission under continuous demand. The same arrivals reach a shared
//! first-come queue or one that keeps room for cleanup and caps the hot
//! departure. Shed commands are overload errors, never completed bookings.
use super::{
    group::{self, Admission, Class, FIFO, Fate, Policy, Run, Workload},
    *,
};

const SEED: u64 = 0x4144_4d49_5353_494f;
const LOADS: [f64; 3] = [2.0, 4.0, 8.0];
const COMMITS: [Policy; 2] = [
    Policy {
        limit: 1,
        wait_ns: 0,
    },
    Policy {
        limit: 8,
        wait_ns: 0,
    },
];
/// Sixteen of the 64 slots stay free for cleanup. Holds on the hot departure
/// may fill at most 16, so other markets keep the remaining shopping room.
const RESERVED: Admission = Admission {
    shopping: group::DEPTH - 16,
    hot: 16,
};
const ADMISSIONS: [(&str, Admission); 2] = [("shared", FIFO), ("reserved", RESERVED)];

fn market() -> Writer {
    let leg = |from: &str, to: &str, seats: &[&str]| Leg {
        from: from.into(),
        to: to.into(),
        layout: Layout {
            version: 1,
            seats: seats.iter().map(|s| s.to_string()).collect(),
            limit: seats.len() as u16,
        },
        stopped: false,
    };
    Writer::new(
        [
            (resource(1), leg("SEA", "DTW", &["12A", "12B"])),
            (resource(2), leg("DTW", "JFK", &["12A", "12B"])),
            (resource(3), leg("MSP", "DTW", &["9C"])),
        ]
        .into(),
        [
            (vec![resource(1), resource(2)], (1, 26100)),
            (vec![resource(3)], (1, 9900)),
        ]
        .into(),
    )
}
fn other(id: u32) -> Input {
    let p = Passenger(id);
    Input::Reserve(
        Trip {
            from: "MSP".into(),
            to: "DTW".into(),
            party: [p].into(),
            legs: vec![Segment {
                leg: resource(3),
                layout: 1,
                claims: vec![(p, "9C".into())],
            }],
            price_version: 1,
            cents: 9900,
        },
        Tick(1_000_000),
    )
}

/// Ten arrivals: two holds for each seat on the hot departure, one hold in an
/// unrelated one-seat market, then a release for each hold in the same order.
/// Every hold that wins a seat gives it back unless its release is shed.
struct Market;
impl Workload for Market {
    fn catalogue(&self) -> Writer {
        market()
    }
    fn class(&self, i: usize) -> Class {
        match i % 10 {
            3 => Class::Other,
            5.. => Class::Cleanup,
            _ => Class::Hot,
        }
    }
    fn target(&self, i: usize) -> Option<usize> {
        (i % 10 >= 5).then(|| i - 5)
    }
    fn input(&self, i: usize, keys: &[Option<u64>]) -> Input {
        let id = i as u32 + 1;
        match i % 10 {
            0 | 1 => hold(id, "12A"),
            2 | 4 => hold(id, "12B"),
            3 => other(id),
            _ => Input::Release(keys[i - 5].expect("hold commits first")),
        }
    }
}

/// Overload errors and business outcomes for each class. A shed release
/// strands a seat that its hold had won.
fn classes(work: &impl Workload, run: &Run) -> Value {
    let mut decided = vec![None; run.fates.len()];
    for (&i, d) in run.order.iter().zip(&run.decisions) {
        decided[i] = Some(*d);
    }
    let mut out = json!({});
    for (name, class) in [
        ("cleanup", Class::Cleanup),
        ("hot", Class::Hot),
        ("other", Class::Other),
    ] {
        let ids: Vec<_> = (0..run.fates.len())
            .filter(|&i| work.class(i) == class)
            .collect();
        let count = |f| ids.iter().filter(|&&i| run.fates[i] == f).count();
        let (shed, withdrawn) = (count(Fate::Shed), count(Fate::Withdrawn));
        let offered = ids.len() - withdrawn;
        let latency: Vec<_> = ids
            .iter()
            .filter_map(|&i| match run.fates[i] {
                Fate::Done { latency, .. } => Some(latency),
                _ => None,
            })
            .collect();
        let accepted = ids
            .iter()
            .filter(|&&i| decided[i].is_some_and(|d| d.is_ok()))
            .count();
        let stranded = ids
            .iter()
            .filter(|&&i| run.fates[i] == Fate::Shed)
            .filter_map(|&i| work.target(i))
            .filter(|&t| decided[t].is_some_and(|d| d.is_ok()))
            .count();
        out[name] = json!({
            "offered":offered,"withdrawn":withdrawn,"shed":shed,
            "shed_fraction":shed as f64 / offered.max(1) as f64,
            "within_0_1_percent":shed * 1000 <= offered,
            "completed":latency.len(),"accepted":accepted,"business_rejections":latency.len()-accepted,
            "stranded_holds":stranded,"latency_ns":group::distribution(latency),
        });
    }
    out
}

pub fn bench(root: &Path, seconds: f64, rounds: usize) -> Result<Value> {
    fs::create_dir(root)?;
    let single = group::calibrate(&root.join("calibration"))?;
    let median = group::distribution(single.clone())["p50"].as_u64().unwrap();
    let capacity = 1e9 / median as f64;
    let combos: Vec<_> = ADMISSIONS
        .iter()
        .flat_map(|&(name, admission)| COMMITS.map(|policy| (name, admission, policy)))
        .collect();
    let (mut rows, mut pairs, mut serial) = (Vec::new(), Vec::new(), 0);
    for round in 0..rounds {
        for (n, &load) in LOADS.iter().enumerate() {
            let rate = capacity * load;
            let schedule = group::arrivals(rate, seconds, SEED ^ ((round as u64) << 8 | n as u64));
            let mut runs = Vec::new();
            // Rotate the order so no combination always runs first.
            for k in 0..combos.len() {
                let (name, admission, policy) = combos[(k + round) % combos.len()];
                serial += 1;
                let dir = root.join(format!("trial-{serial:03}"));
                let (result, bytes) = group::trial(&dir, &Market, admission, &schedule, policy)?;
                let mut row = group::summary(load, rate, policy, &result, bytes)?;
                row["admission"] = json!(name);
                row["shopping_slots"] = json!(admission.shopping);
                row["hot_slots"] = json!(admission.hot);
                row["classes"] = classes(&Market, &result);
                row["round"] = json!(round);
                row["order"] = json!(k);
                rows.push(row);
                runs.push((name, policy, result));
            }
            // Runs that admitted every arrival must agree on every decision.
            runs.retain(|(.., r)| r.fates.iter().all(|f| matches!(f, Fate::Done { .. })));
            if let Some(((.., first), rest)) = runs.split_first() {
                for (.., r) in rest {
                    ensure!(r.log == first.log && r.decisions == first.decisions);
                }
            }
            let identical: Vec<_> = runs
                .iter()
                .map(|(name, p, _)| json!({"admission":name,"limit":p.limit}))
                .collect();
            pairs.push(json!({"round":round,"load":load,"scheduled":schedule.len(),
                "identical_complete_runs":identical}));
        }
    }
    Ok(json!({
        "version":1,"storage":"local","os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "logical_cpus":std::thread::available_parallelism().map(usize::from).ok(),
        "seconds":seconds,"rounds":rounds,"queue_limit":group::DEPTH,"seed":SEED,
        "single_commit_ns":group::distribution(single),"single_capacity_per_second":capacity.round(),
        "admissions":ADMISSIONS.iter().map(|(name, a)| json!({"name":name,"shopping_slots":a.shopping,"hot_slots":a.hot})).collect::<Vec<_>>(),
        "rows":rows,"pairs":pairs,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use group::tests::{MS, Sim};
    fn simulate(arrivals: &[u64], admission: Admission, cost: u64) -> Run {
        let policy = COMMITS[0];
        group::run(
            &Market,
            admission,
            arrivals,
            policy,
            &mut Sim(0),
            |c, _, _| {
                c.0 += cost;
                Ok(())
            },
        )
        .unwrap()
    }
    fn get(run: &Run, class: &str, field: &str) -> u64 {
        classes(&Market, run)[class][field].as_u64().unwrap()
    }

    #[test]
    fn reserved_admission_keeps_cleanup_and_caps_the_hot_departure() {
        // Expected counts come from a separate Python model of this burst,
        // not from this harness.
        let burst = [0; 100];
        let shared = simulate(&burst, FIFO, MS);
        assert_eq!(shared.log.len(), group::DEPTH);
        assert_eq!(get(&shared, "cleanup", "shed"), 4);
        assert_eq!(get(&shared, "cleanup", "stranded_holds"), 3);
        assert_eq!(get(&shared, "hot", "shed"), 13);
        assert_eq!(get(&shared, "hot", "accepted"), 14);
        assert_eq!(get(&shared, "other", "shed"), 3);
        let reserved = simulate(&burst, RESERVED, MS);
        assert_eq!(reserved.log.len(), 48);
        assert_eq!(get(&reserved, "cleanup", "shed"), 0);
        assert_eq!(get(&reserved, "cleanup", "stranded_holds"), 0);
        assert_eq!(get(&reserved, "hot", "completed"), 16);
        assert_eq!(get(&reserved, "hot", "shed"), 24);
        assert_eq!(get(&reserved, "other", "shed"), 2);
        assert_eq!(get(&reserved, "other", "accepted"), 8);
    }

    #[test]
    fn reserved_slots_admit_releases_under_sustained_overload() {
        // Ten arrivals per commit: shopping fills its share of the queue and
        // releases arrive behind it.
        let overload: Vec<_> = (0..400).map(|i| i * MS / 10).collect();
        let shared = simulate(&overload, FIFO, MS);
        assert!(get(&shared, "cleanup", "shed") > 0);
        assert!(get(&shared, "cleanup", "stranded_holds") > 0);
        let reserved = simulate(&overload, RESERVED, MS);
        assert!(get(&reserved, "hot", "shed") > get(&shared, "hot", "shed"));
        assert_eq!(get(&reserved, "cleanup", "shed"), 0);
        assert_eq!(get(&reserved, "cleanup", "stranded_holds"), 0);
    }

    #[test]
    fn admission_policies_agree_when_nothing_is_shed() {
        let steady: Vec<_> = (0..60).map(|i| i * MS).collect();
        let shared = simulate(&steady, FIFO, MS / 2);
        let reserved = simulate(&steady, RESERVED, MS / 2);
        assert!(shared.fates.iter().all(|f| matches!(f, Fate::Done { .. })));
        assert_eq!(
            (&reserved.log, &reserved.decisions),
            (&shared.log, &shared.decisions)
        );
        assert!(get(&shared, "other", "accepted") > 0 && get(&shared, "hot", "accepted") > 0);
    }

    #[test]
    fn local_admission_trial_runs() {
        let root = std::env::temp_dir().join(format!("meridian-admission-{}", std::process::id()));
        let result = bench(&root, 0.05, 1);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(result.unwrap()["rows"].as_array().unwrap().len(), 12);
    }
}
