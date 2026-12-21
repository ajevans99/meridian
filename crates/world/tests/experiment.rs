use anyhow::Result;
use meridian_world::experiment::{Manifest, template};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn unchanged_branches_and_parent_are_identical() -> Result<()> {
    for study in ["rebooking", "upgrades", "pricing"] {
        let mut input: Value = serde_json::from_str(template(study)?)?;
        let parent = Manifest::parse(&input.to_string())?;
        let original = parent.run_local()?;
        input["candidate"] = input["baseline"].clone();
        let replay = Manifest::parse(&input.to_string())?.run_local()?;
        assert_eq!(replay.semantic_differences, 0);
        assert!(
            replay
                .metrics
                .iter()
                .all(|m| m.difference == 0.0 && m.variance == Some(0.0))
        );
        for (a, b) in replay.replications.iter().zip(&original.replications) {
            assert_eq!(a.baseline, b.baseline);
            assert_eq!(a.baseline, a.candidate);
            assert!(a.changed_ids.is_empty());
        }
        assert_ne!(original.manifest_sha256, replay.manifest_sha256);
        assert_eq!(
            serde_json::to_value(&parent)?,
            serde_json::from_str::<Value>(template(study)?)?
        );
        assert_eq!(original, parent.run_local()?);
        assert_eq!(original, parent.run_workers(3, || Ok(false))?);
    }
    Ok(())
}

#[test]
fn invalid_designs_rejected_before_execution() -> Result<()> {
    let input: Value = serde_json::from_str(template("pricing")?)?;
    for (field, invalid) in [
        ("/schema_version", json!(2)),
        ("/policy_version", json!(2)),
        ("/dataset_id", json!("other")),
        ("/mode", json!("Replay")),
        ("/fork_minute", json!(10)),
        ("/horizon_minute", json!(11)),
        ("/candidate", json!("Assignment")),
        ("/candidate/Pricing/protected_seats", json!(13)),
        ("/baseline_protected_seats", json!(1)),
        ("/pool/seat_budget", json!(30)),
        ("/pool/travelers/0/id", json!(99)),
        ("/seeds", json!([5, 5])),
        ("/seeds", json!([])),
        ("/limits/max_seeds", json!(2)),
        ("/cohort_fields", json!(["email"])),
        ("/guardrails", json!([])),
        ("/guardrails/0/min_difference", json!(5000)),
        ("/evidence", json!([])),
        ("/metric_definitions", json!({})),
        ("/primary_outcome", json!("unregistered")),
    ] {
        let mut bad = input.clone();
        *bad.pointer_mut(field).unwrap() = invalid;
        assert!(Manifest::parse(&bad.to_string()).is_err(), "{field}");
    }
    for key in input.as_object().unwrap().keys() {
        let mut bad = input.clone();
        bad.as_object_mut().unwrap().remove(key);
        assert!(Manifest::parse(&bad.to_string()).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn sampling_unit_is_one_seed_within_one_sensitivity() -> Result<()> {
    let mut input: Value = serde_json::from_str(template("pricing")?)?;
    input["seeds"] = json!([2, 1]);
    let paired = Manifest::parse(&input.to_string())?.run_local()?;
    assert_eq!(paired.replications.len(), 6);
    for estimate in &paired.metrics {
        assert_eq!(estimate.n, 2);
        let diff = |i: usize| {
            let p = &paired.replications[i];
            (p.candidate.metrics[&estimate.metric] - p.baseline.metrics[&estimate.metric]) as f64
        };
        let i = paired
            .replications
            .iter()
            .position(|p| p.sensitivity == estimate.sensitivity)
            .unwrap();
        let (a, b) = (diff(i), diff(i + 3));
        assert_eq!(estimate.difference, (a + b) / 2.0);
        assert_eq!(estimate.variance, Some((a - b).powi(2) / 2.0));
        assert_eq!(estimate.standard_error, Some((a - b).abs() / 2.0));
    }
    input["seeds"] = json!([1]);
    assert!(
        Manifest::parse(&input.to_string())?
            .run_local()?
            .metrics
            .iter()
            .all(|m| m.variance.is_none() && m.standard_error.is_none())
    );
    Ok(())
}

#[test]
fn native_budget_and_mid_batch_cancellation() -> Result<()> {
    let mut input: Value = serde_json::from_str(template("pricing")?)?;
    input["seeds"] = json!((0..32).collect::<Vec<_>>());
    let run = Manifest::parse(&input.to_string())?;
    assert!(run.run_local().is_err());
    for invalid in [0, 9] {
        assert!(run.run_workers(invalid, || Ok(false)).is_err());
    }
    let checks = AtomicUsize::new(0);
    let error = run
        .run_workers(2, || Ok(checks.fetch_add(1, Ordering::SeqCst) >= 4))
        .unwrap_err();
    assert!(error.to_string().contains("cancelled"));
    assert_eq!(run.run_workers(4, || Ok(false))?.replications.len(), 96);
    Ok(())
}
