use meridian_world::calibration::{Inputs, Segment, fixture};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;

// Simulate a new version of a single excerpt, explicitly pinning its bytes.
// Only test data is modified and changes live in memory.
fn replace(name: &str, old: &str, new: &str) -> anyhow::Result<Inputs> {
    let mut manifest = serde_json::to_value(fixture()?.manifest)?;
    let read = |file: &str| {
        fs::read_to_string(format!(
            "{}/../../fixtures/history/v1/{file}",
            env!("CARGO_MANIFEST_DIR")
        ))
    };
    let original = read(name)?;
    let changed = original.replace(old, new);
    assert_ne!(original, changed);
    manifest["sources"][name]["sha256"] =
        Value::from(format!("{:x}", Sha256::digest(changed.as_bytes())));
    Inputs::load(|file| {
        if file == name {
            Ok(changed.clone())
        } else if file == "manifest.json" {
            Ok(manifest.to_string())
        } else {
            Ok(read(file)?)
        }
    })
}

#[test]
fn service_day_folds_gaps_and_missing_observations() {
    let inputs = fixture().unwrap();
    let times = &inputs.scheduled_utc;
    assert_eq!(times[&2] - times[&1], 1);
    assert_eq!(times[&4] - times[&3], 60);
    assert_eq!(times[&5], 366 * 1440 + 470);
    assert_eq!(
        inputs.coverage.quarantine["performance.jsonl"],
        ["6 invalid local time", "7 duplicate"]
    );
    assert_eq!(inputs.coverage.cancellations, 1);
    assert_eq!(inputs.coverage.diversions, 1);
    assert_eq!(
        inputs.coverage.quarantine["noaa.jsonl"],
        ["4 stale station"]
    );
    assert_eq!(inputs.coverage.missing_wind, 1);
    assert_eq!(inputs.wind_knots("DTW", 97634), None);
    assert_eq!(inputs.wind_knots("DTW", 97635), Some(13));
    assert_eq!(inputs.wind_knots("DTW", 97699), Some(13));
    assert_eq!(inputs.wind_knots("DTW", 97700), None);
    assert_eq!(inputs.wind_knots("MSP", 97700), None);
    assert_eq!(inputs.coverage.population["DTW"], 1_500_000);
}

#[test]
fn fail_closed_on_drift_or_unsupported_version() {
    let mut manifest = fixture().unwrap().manifest;
    manifest.schema += 1;
    assert!(
        Inputs::load(|_| Ok(serde_json::to_string(&manifest)?))
            .unwrap_err()
            .to_string()
            .contains("unsupported")
    );
    manifest.schema -= 1;
    assert!(
        Inputs::load(|file| if file == "manifest.json" {
            Ok(serde_json::to_string(&manifest)?)
        } else {
            Ok(String::new())
        })
        .unwrap_err()
        .to_string()
        .contains("checksum")
    );
    assert!(
        replace("db1b.jsonl", "22000", "null")
            .unwrap_err()
            .to_string()
            .contains("accepted count")
    );
    assert!(
        replace("noaa.jsonl", "OLD", "KMSP")
            .unwrap_err()
            .to_string()
            .contains("accepted count")
    );
}

#[test]
fn split_by_market_and_time_before_fit() {
    let inputs = fixture().unwrap();
    assert_eq!(inputs.fare_cents, 18_000);
    assert_eq!(inputs.coverage.training_direct_weight, 30);
    assert_eq!(inputs.coverage.weighted_journeys, 60);
    assert_eq!(inputs.coverage.weighted_coupons, 70);
    for excluded in ["19500", "22000", "26500"] {
        let changed = replace("db1b.jsonl", excluded, "89999").unwrap();
        assert_eq!(changed.fare_cents, inputs.fare_cents);
    }
    assert_eq!(
        replace("db1b.jsonl", "20000", "23000").unwrap().fare_cents,
        19_000
    );
    let first = inputs.evaluate(&[]);
    assert_eq!(first.missing_or_thin, 72);
    assert_eq!(first.cells.iter().filter(|c| c.unseen_market).count(), 24);
    assert!(!first.beats_or_ties_reference);
    assert_eq!(first.reference_bps, 6796);
    let unseen = replace("t100.jsonl", r#""boardings":859"#, r#""boardings":700"#)
        .unwrap()
        .evaluate(&[]);
    assert_eq!(unseen.reference_bps, first.reference_bps);
    assert_ne!(unseen.cells, first.cells);
    let changed = replace("t100.jsonl", r#""boardings":736"#, r#""boardings":700"#).unwrap();
    assert_ne!(changed.evaluate(&[]).reference_bps, first.reference_bps);
}

#[test]
fn comparison_and_critical_misses_use_all_directed_months() {
    let inputs = fixture().unwrap();
    let cells = inputs.evaluate(&[]).cells;
    let mut samples: Vec<_> = cells
        .iter()
        .map(|cell| {
            let (a, b) = cell.route.split_once('-').unwrap();
            Segment {
                month: cell.month,
                from: a.into(),
                to: b.into(),
                seats: 10000,
                boardings: cell.target_bps.into(),
            }
        })
        .collect();
    let perfect = inputs.evaluate(&samples);
    assert!(perfect.beats_or_ties_reference && perfect.exploratory);
    assert_eq!(perfect.critical_misses, 0);
    assert_eq!(perfect.simulated_mae_bps, Some(0));
    assert!(perfect.reference_mae_bps.unwrap() > 0);
    samples[0].boardings -= 1000;
    assert_eq!(inputs.evaluate(&samples).critical_misses, 0);
    samples[0].boardings -= 1;
    assert_eq!(inputs.evaluate(&samples).critical_misses, 1);
    samples[1].seats = 99;
    samples[1].boardings = 10;
    samples.push(samples[2].clone());
    let partial = inputs.evaluate(&samples);
    assert_eq!(partial.missing_or_thin, 2);
    assert!(!partial.beats_or_ties_reference);
    assert_eq!(partial.cells[1].absolute_error_bps, None);
}
