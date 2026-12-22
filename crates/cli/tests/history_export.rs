//! Exercise the publication boundary in fresh processes, including cold restore.
use anyhow::Result;
use arrow_array::UInt64Array;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::Value;
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
};

struct Lab(PathBuf);
impl Lab {
    fn new(name: &str) -> Result<Self> {
        let p = std::env::temp_dir().join(format!("history-{name}-{}", std::process::id()));
        fs::create_dir(&p)?;
        Ok(Self(p))
    }
    fn call(&self, out: &str, args: &[&str], limits: [&str; 3], ok: bool) -> Result<Value> {
        let r = Command::new(env!("CARGO_BIN_EXE_meridian"))
            .current_dir(&self.0)
            .arg("history")
            .args(args)
            .args([
                "--out",
                out,
                "--wall-seconds",
                limits[0],
                "--memory-mib",
                limits[1],
                "--storage-mib",
                limits[2],
            ])
            .output()?;
        let error = String::from_utf8_lossy(&r.stderr);
        assert_eq!(r.status.success(), ok, "{error}");
        assert!(!error.contains("panicked"), "{error}");
        if ok {
            Ok(serde_json::from_slice(&fs::read(
                self.0.join(out).join("manifest.json"),
            )?)?)
        } else {
            Ok(Value::Null)
        }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const GENEROUS: [&str; 3] = ["120", "512", "128"];
const TINY: [&str; 7] = [
    "run",
    "--agents",
    "80",
    "--start",
    "2024-02-28",
    "--end",
    "2024-03-02",
];

fn inspect(out: &Path, day: &Value) -> Result<()> {
    let mut seq = vec![];
    for part in day["files"].as_array().unwrap() {
        let path = out.join(part["path"].as_str().unwrap());
        assert_eq!(fs::metadata(&path)?.len(), part["bytes"]);
        let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?.build()?;
        for rows in reader {
            let batch = rows?;
            let column = batch
                .column_by_name("seq")
                .unwrap()
                .as_any()
                .downcast_ref::<UInt64Array>()
                .unwrap();
            seq.extend_from_slice(column.values());
        }
    }
    seq.sort_unstable();
    assert_eq!(seq.len(), day["events"]);
    assert!(seq.windows(2).all(|s| s[0] + 1 == s[1]));
    Ok(())
}

#[test]
fn isolated_checkpoint_replays_day_sequence() -> Result<()> {
    let lab = Lab::new("replay")?;
    let a = lab.call("a", &TINY, GENEROUS, true)?;
    assert_eq!(a["days"].as_array().unwrap().len(), 3);
    assert_eq!(a["days"][1]["date"], "2024-02-29");
    assert_eq!(a["months"].as_array().unwrap().len(), 2);
    assert_eq!(a["origin"], "original");
    for day in a["days"].as_array().unwrap() {
        inspect(&lab.0.join("a"), day)?;
    }
    // Deliberately remove every parent artifact except the detached checkpoint.
    fs::copy(
        lab.0.join("a/checkpoints/2024-03-01.json"),
        lab.0.join("cold.json"),
    )?;
    fs::remove_dir_all(lab.0.join("a"))?;
    let replay = [
        "resume",
        "--checkpoint",
        "cold.json",
        "--workers",
        "2",
        "--end",
        "2024-03-02",
    ];
    let b = lab.call("b", &replay, GENEROUS, true)?;
    assert_eq!(b["baseline_id"], a["baseline_id"]);
    assert_eq!(b["parent_checkpoint"], a["checkpoints"][1]["sha256"]);
    assert_eq!(b["origin"], "regenerated");
    assert_eq!(b["days"][0], a["days"][2]);
    assert_eq!(b["checkpoints"][1], a["checkpoints"][2]);
    lab.call("b", &TINY, GENEROUS, false)?;
    let mut data: Value = serde_json::from_slice(&fs::read(lab.0.join("cold.json"))?)?;
    data["state"]["day"] = 0.into();
    fs::write(lab.0.join("cold.json"), serde_json::to_vec(&data)?)?;
    lab.call("tamper", &replay, GENEROUS, false)?;
    assert!(!lab.0.join("tamper").exists());
    Ok(())
}

#[test]
fn budgets_leave_safe_restart_points() -> Result<()> {
    let lab = Lab::new("budgets")?;
    let run = [
        "run",
        "--agents",
        "120",
        "--start",
        "2024-01-01",
        "--end",
        "2024-05-01",
    ];
    for (out, limits, expected) in [
        ("deadline", ["0", "512", "8"], "wall-time"),
        ("memory", ["120", "1", "8"], "memory"),
        ("storage", ["120", "512", "1"], "storage"),
    ] {
        lab.call(out, &run, limits, false)?;
        let root = lab.0.join(out);
        assert!(!root.join("manifest.json").exists() && !root.join(".staging").exists());
        let progress: Value = serde_json::from_slice(&fs::read(root.join("progress.json"))?)?;
        assert!(progress["reason"].as_str().unwrap().contains(expected));
        let checkpoint = root.join(progress["last_checkpoint"].as_str().unwrap());
        let next = progress["next_date"].as_str().unwrap();
        let end = match next {
            "2024-01-01" => "2024-01-02",
            "2024-02-01" => "2024-02-02",
            "2024-03-01" => "2024-03-02",
            "2024-04-01" => "2024-04-02",
            _ => panic!("bad restart date"),
        };
        let b = lab.call(
            &format!("{out}-child"),
            &[
                "resume",
                "--checkpoint",
                checkpoint.to_str().unwrap(),
                "--end",
                end,
            ],
            GENEROUS,
            true,
        )?;
        assert_eq!(b["days"][0]["date"], next);
        assert_eq!(b["parent_checkpoint"], progress["sha256"]);
    }
    Ok(())
}

#[test]
fn market_profile_is_validated_pinned_and_restored() -> Result<()> {
    let lab = Lab::new("profile")?;
    let original = lab.call("original", &TINY, GENEROUS, true)?;
    let mut command = TINY.to_vec();
    command.extend(["--profile-v2", "12000,8500"]);
    let fitted = lab.call("fit", &command, GENEROUS, true)?;
    assert_ne!(original["baseline_id"], fitted["baseline_id"]);
    assert!(original["config"].get("profile_v2").is_none());
    assert_eq!(
        fitted["config"]["profile_v2"],
        serde_json::json!([12000, 8500])
    );
    let resumed = lab.call(
        "resumed",
        &[
            "resume",
            "--checkpoint",
            "fit/checkpoints/2024-03-01.json",
            "--end",
            "2024-03-02",
        ],
        GENEROUS,
        true,
    )?;
    assert_eq!(resumed["config"], fitted["config"]);
    assert_eq!(resumed["days"][0], fitted["days"][2]);
    for invalid in ["0,9000", "10000,20001", "10000", "1,2,3"] {
        *command.last_mut().unwrap() = invalid;
        lab.call("bad", &command, GENEROUS, false)?;
        assert!(!lab.0.join("bad").exists());
    }
    Ok(())
}

#[test]
fn seasons_require_a_market_model_and_restore_both_parameters() -> Result<()> {
    let lab = Lab::new("seasons")?;
    let mut command = TINY.to_vec();
    command.extend(["--seasons-v3", "100,125"]);
    lab.call("missing", &command, GENEROUS, false)?;
    command.extend(["--profile-v2", "12000,8500"]);
    let fitted = lab.call("fit", &command, GENEROUS, true)?;
    assert_eq!(fitted["config"]["proxy_v3"], "Sea");
    let mut variant = command.clone();
    variant.push("--duration-proxy");
    let control = lab.call("duration", &variant, GENEROUS, true)?;
    assert_eq!(control["config"]["proxy_v3"], "Msp");
    assert_ne!(control["baseline_id"], fitted["baseline_id"]);
    assert_eq!(
        fitted["config"]["seasons_v3"],
        serde_json::json!([100, 125])
    );
    let resumed = lab.call(
        "resumed",
        &[
            "resume",
            "--checkpoint",
            "fit/checkpoints/2024-03-01.json",
            "--end",
            "2024-03-02",
        ],
        GENEROUS,
        true,
    )?;
    assert_eq!(resumed["config"], fitted["config"]);
    assert_eq!(resumed["days"][0], fitted["days"][2]);
    assert_eq!(resumed["baseline_id"], fitted["baseline_id"]);
    for invalid in ["0,100", "110,110", "150,125", "125,261", "125"] {
        command[TINY.len() + 1] = invalid;
        lab.call("bad", &command, GENEROUS, false)?;
        assert!(!lab.0.join("bad").exists());
    }
    Ok(())
}
