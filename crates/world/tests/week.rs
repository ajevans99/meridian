use meridian_world::week::{Config, Kind, Week, draw};

fn run(agents: u32, storm: bool, price_bps: u32) -> Week {
    let mut w = Week::new(Config {
        agents,
        storm,
        price_bps,
        ..Config::default()
    })
    .unwrap();
    w.finish().unwrap();
    w
}

#[test]
fn v1_draws_are_addressable_and_reproducible() {
    // Independent SHA-256 reference over namespace + little endian QQB.
    assert_eq!(
        [0, 1, 7, 9].map(|stream| draw(42, 123, stream)),
        [
            14447007708938604059,
            16579539157290871875,
            5998446536823957708,
            8055369132229806263
        ]
    );
    assert_ne!(draw(42, 123, 0), draw(43, 123, 0));
    assert_ne!(draw(42, 123, 0), draw(42, 124, 0));
    let w = Week::new(Config::default()).unwrap();
    assert_eq!(w.travelers.len(), 10_000);
}

#[test]
fn replay_resume_and_control() {
    let uninterrupted = run(300, true, 10_000);
    let mut mid = Week::new(uninterrupted.config).unwrap();
    mid.mid_storm().unwrap();
    assert!(mid.network.legs.values().any(|l| l.cancelled));
    assert!(mid.travelers.iter().all(|t| t.points == 0));
    let checkpoint = serde_json::to_vec(&mid).unwrap();
    let mut restored: Week = serde_json::from_slice(&checkpoint).unwrap();
    restored.finish().unwrap();
    assert_eq!(restored, uninterrupted);
    assert!(restored.finish().is_err());
    let mut future = serde_json::to_value(mid).unwrap();
    future["version"] = 2.into();
    assert!(
        serde_json::from_value::<Week>(future)
            .unwrap()
            .finish()
            .is_err()
    );

    let control = run(300, false, 10_000);
    let normal = control.reconcile().unwrap();
    let storm = uninterrupted.reconcile().unwrap();
    assert_eq!(normal.fares, storm.fares);
    assert!(normal.supply > storm.supply);
    assert_eq!(
        (normal.rebooked, normal.unresolved, normal.service),
        (0, 0, 0)
    );
    assert!(storm.rebooked >= 2 && storm.service > 0);
    let substitute: Vec<_> = uninterrupted
        .facts
        .iter()
        .filter(|f| f.kind == "boarding" && f.flight == Some(3701))
        .map(|f| f.traveler)
        .collect();
    assert_eq!(substitute, [1, 2]);
    for a in [1, 3] {
        let history = &uninterrupted.travelers[a - 1].history;
        assert!(history.iter().any(|(_, k)| *k == Kind::Delay));
        assert_eq!(history.last().unwrap().1, Kind::Outcome);
    }
}

#[test]
fn higher_own_fare_reduces_conversion_on_fixed_demand() {
    let low = run(600, false, 8_000);
    let high = run(600, false, 13_000);
    assert_eq!(low.opportunities, high.opportunities);
    let count = |w: &Week, k: &str| w.facts.iter().filter(|f| f.kind == k).count();
    assert!(count(&high, "purchase") < count(&low, "purchase"));
    assert!(count(&high, "competitor") > count(&low, "competitor"));
    assert_eq!(
        count(&low, "search"),
        low.opportunities.len() + count(&low, "wait")
    );
    for tag in [
        "expired",
        "no_purchase",
        "missed",
        "competitor",
        "wait",
        "hold",
        "loyalty",
    ] {
        assert!(count(&low, tag) > 0, "expected {tag}");
    }
    for t in &low.travelers {
        assert!(!t.history.is_empty());
        assert!(
            t.history
                .iter()
                .all(|(seq, _)| low.facts[*seq as usize].opportunity == u64::from(t.household))
        );
    }
}

#[test]
fn reconciliation_rejects_mutated_ledgers() {
    let mut w = run(200, true, 10_000);
    for kind in [
        "supply", "purchase", "loyalty", "boarding", "outcome", "service", "missed",
    ] {
        let i = w.facts.iter().position(|f| f.kind == kind).unwrap();
        w.facts[i].kind = "removed".into();
        assert!(w.reconcile().is_err(), "unnoticed mutation of {kind}");
        w.facts[i].kind = kind.into();
    }
    w.travelers[0].points -= 100;
    w.travelers[1].points += 100;
    assert!(w.reconcile().is_err());
}
