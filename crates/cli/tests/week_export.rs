//! Read published files with an independent reader and check CLI provenance.
use anyhow::Result;
use arrow_array::UInt64Array;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::Value;
use std::{
    fs::{self, File},
    path::Path,
    process::Command,
};

fn week(dir: &Path, args: &[&str], ok: bool) -> Result<Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_meridian"))
        .current_dir(dir)
        .arg("week")
        .args(args)
        .output()?;
    assert_eq!(
        output.status.success(),
        ok,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if ok {
        Ok(serde_json::from_slice(&output.stdout)?)
    } else {
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
        Ok(Value::Null)
    }
}
#[test]
fn verify_partitions_and_resume() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("meridian-week-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let args = ["run", "--agents", "32", "--out", "fresh"];
    let expected = week(&dir, &args, true)?;
    week(&dir, &args, false)?;
    let root = dir.join("fresh");
    let manifest: Value = serde_json::from_slice(&fs::read(root.join("manifest.json"))?)?;
    let mut keys = vec![];
    for part in manifest["files"].as_array().unwrap() {
        let file = File::open(root.join(part["path"].as_str().unwrap()))?;
        let reader = ParquetRecordBatchReaderBuilder::try_new(file)?.build()?;
        let start = keys.len();
        for data in reader {
            let data = data?;
            let seq = data
                .column_by_name("seq")
                .unwrap()
                .as_any()
                .downcast_ref::<UInt64Array>()
                .unwrap();
            keys.extend_from_slice(seq.values());
        }
        assert_eq!(part["rows"], keys.len() - start);
    }
    keys.sort_unstable();
    assert_eq!(manifest["rows"], keys.len());
    assert_eq!(keys, (0..keys.len() as u64).collect::<Vec<_>>());
    let resume = [
        "resume",
        "--checkpoint",
        "fresh/checkpoint.json",
        "--out",
        "child",
    ];
    let child = week(&dir, &resume, true)?;
    assert_eq!(child, expected);
    let story = week(
        &dir,
        &[
            "explain",
            "--checkpoint",
            "fresh/checkpoint.json",
            "--traveler",
            "2",
            "--day",
            "3",
        ],
        true,
    )?;
    let events = story["events"].as_array().unwrap();
    assert!(events.iter().any(|e| e["kind"] == "purchase"));
    assert!(events.iter().any(|e| e["kind"] == "outcome"));
    assert!(events.iter().all(|e| e["day"] == 3));
    let path = root.join("checkpoint.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path)?)?;
    for key in ["checksum", "version"] {
        let old = data[key].take();
        data[key] = if key == "version" {
            Value::from(2)
        } else {
            Value::from("changed")
        };
        fs::write(&path, serde_json::to_vec(&data)?)?;
        week(
            &dir,
            &[
                "resume",
                "--checkpoint",
                "fresh/checkpoint.json",
                "--out",
                "invalid",
            ],
            false,
        )?;
        assert!(!dir.join("invalid").exists());
        data[key] = old;
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
