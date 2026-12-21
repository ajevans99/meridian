use anyhow::Result;
use meridian_world::experiment::{Manifest, template};
use std::{fs, process::Command};

#[test]
fn publish_once_and_cancel_without_partial_results() -> Result<()> {
    let root = std::env::temp_dir().join(format!("meridian-paired-{}", std::process::id()));
    fs::create_dir(&root)?;
    let manifest = template("pricing")?;
    fs::write(root.join("study.json"), manifest)?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_meridian"));
    cmd.current_dir(&root).args([
        "experiment",
        "--manifest",
        "study.json",
        "--out",
        "report.json",
        "--workers",
        "3",
        "--cancel-file",
        "stop",
    ]);
    fs::write(root.join("stop"), "")?;
    let cancelled = cmd.output()?;
    assert!(!cancelled.status.success());
    assert!(String::from_utf8_lossy(&cancelled.stderr).contains("cancelled"));
    let path = root.join("report.json");
    assert!(!path.exists());
    fs::remove_file(root.join("stop"))?;
    let finished = cmd.output()?;
    assert!(
        finished.status.success(),
        "{}",
        String::from_utf8_lossy(&finished.stderr)
    );
    let expected = serde_json::to_vec(&Manifest::parse(manifest)?.run_local()?)?;
    assert_eq!(fs::read(&path)?, expected);
    assert!(!cmd.output()?.status.success());
    assert_eq!(fs::read(&path)?, expected);
    fs::remove_dir_all(root)?;
    Ok(())
}
