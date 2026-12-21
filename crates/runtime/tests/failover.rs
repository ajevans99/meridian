//! Exercise real pipes and durable process restarts in the workspace suite.
use std::{fs, process::Command};

#[test]
fn acknowledged_itineraries_and_effects_survive_failover() {
    let root = std::env::temp_dir().join(format!("meridian-voters-{}", std::process::id()));
    let result = Command::new(env!("CARGO_BIN_EXE_quorum"))
        .arg("drill")
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let evidence: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(evidence["acknowledged"], 9);
    for field in ["lost", "duplicate_captures", "double_claims"] {
        assert_eq!(evidence[field], 0);
    }
    fs::remove_dir_all(root).unwrap();
}
