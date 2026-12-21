//! Native worker host. Cancellation is external to simulated time and results.
use anyhow::{Context, Result, ensure};
use meridian_world::experiment::Manifest;
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
};

#[derive(clap::Args)]
pub struct Command {
    #[arg(long)]
    manifest: PathBuf,
    /// Fresh JSON output file.
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 1)]
    workers: usize,
    /// Create this file to cancel. No partial comparison will be published.
    #[arg(long)]
    cancel_file: Option<PathBuf>,
}

impl Command {
    pub fn run(self) -> Result<()> {
        let mut input = String::new();
        fs::File::open(&self.manifest)?
            .take(65537)
            .read_to_string(&mut input)?;
        let manifest = Manifest::parse(&input)?;
        ensure!(!self.out.try_exists()?, "choose a fresh output path");
        let cancelled = || {
            Ok(match &self.cancel_file {
                Some(path) => path.try_exists()?,
                None => false,
            })
        };
        let report = manifest.run_workers(self.workers, cancelled)?;
        let bytes = serde_json::to_vec(&report)?;
        let mut pending = self.out.as_os_str().to_owned();
        pending.push(format!(".{}.pending", std::process::id()));
        if let Some(dir) = self.out.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = fs::File::create_new(&pending)?;
        let publish = (|| -> Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            ensure!(!cancelled()?, "experiment cancelled");
            fs::hard_link(&pending, &self.out).context("publish to a fresh output file")?;
            Ok(())
        })();
        fs::remove_file(pending)?;
        publish?;
        println!(
            "{} · {} pairs · {} changed",
            report.manifest_sha256,
            report.replications.len(),
            report.semantic_differences
        );
        Ok(())
    }
}
