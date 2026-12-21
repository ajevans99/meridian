//! Immutable synthetic runs. The manifest is published only after the checkpoint
//! and every partition have been flushed. Timing and memory stay outside hashes.
use anyhow::{Context, Result, ensure};
use arrow_array::{
    ArrayRef, Int64Array, RecordBatch, StringArray, UInt8Array, UInt32Array, UInt64Array,
};
use clap::Subcommand;
use meridian_world::{
    digest,
    week::{Config, Fact, Week},
};
use parquet::arrow::ArrowWriter;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

const VERSION: u8 = 1;
const POLICY: &str = "synthetic-week/earliest-arrival/no-split/v1";
const DATES: [&str; 7] = [
    "2026-10-29",
    "2026-10-30",
    "2026-10-31",
    "2026-11-01",
    "2026-11-02",
    "2026-11-03",
    "2026-11-04",
];

#[derive(Subcommand)]
pub enum Command {
    /// Simulate seven days including a recoverable day-three checkpoint.
    Run {
        #[arg(long)]
        out: PathBuf,
        #[arg(long,default_value_t=Config::default().seed)]
        seed: u64,
        #[arg(long, default_value_t = 10000)]
        agents: u32,
        #[arg(long, default_value_t = 10000)]
        price_bps: u32,
        #[arg(long)]
        no_storm: bool,
    },
    /// Finish an existing checkpoint into a fresh directory.
    Resume {
        #[arg(long)]
        checkpoint: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Print a single traveler's causal trace as Explorer JSON. Days are zero-based.
    Explain {
        #[arg(long)]
        checkpoint: PathBuf,
        #[arg(long)]
        traveler: u32,
        #[arg(long,value_parser=clap::value_parser!(u8).range(0..=6))]
        day: u8,
    },
}

impl Command {
    pub fn run(self) -> Result<()> {
        match self {
            Self::Run {
                out,
                seed,
                agents,
                price_bps,
                no_storm,
            } => {
                let mut week = Week::new(Config {
                    seed,
                    agents,
                    price_bps,
                    storm: !no_storm,
                })?;
                week.mid_storm()?;
                publish(week, &out, None)
            }
            Self::Resume { checkpoint, out } => {
                let (week, parent) = restore(&checkpoint)?;
                publish(week, &out, Some(parent))
            }
            Self::Explain {
                checkpoint,
                traveler,
                day,
            } => {
                let (mut week, source) = restore(&checkpoint)?;
                ensure!(
                    traveler > 0 && traveler <= week.config.agents,
                    "traveler out of range"
                );
                week.finish()?;
                // Household-level decisions belong to every member. The ledger
                // records them once against the lead, unlike individual boardings.
                let events: Vec<_> = week.travelers[(traveler - 1) as usize]
                    .history
                    .iter()
                    .map(|(seq, _)| &week.facts[*seq as usize])
                    .filter(|e| e.day == day)
                    .collect();
                println!(
                    "{}",
                    json!({"schema_version":VERSION,"source":"synthetic","checkpoint":source,"day":day,"traveler":traveler,"events":events})
                );
                Ok(())
            }
        }
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn engine() -> String {
    sha(concat!(
        include_str!("../../world/src/week.rs"),
        include_str!("../../world/src/week/sales.rs"),
        include_str!("../../world/src/network.rs"),
        include_str!("../../world/src/network/operations.rs"),
        include_str!("../../world/src/network/timetable.rs"),
        include_str!("../../world/src/connecting.rs"),
        include_str!("../../airline/src/booking.rs")
    )
    .as_bytes())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    version: u8,
    revision: String,
    offset: usize,
    checksum: String,
    week: Week,
}
impl Checkpoint {
    fn new(week: Week) -> Self {
        let revision = engine();
        let offset = week.facts.len();
        let checksum = digest(&(VERSION, &revision, POLICY, offset, &week));
        Self {
            version: VERSION,
            revision,
            offset,
            checksum,
            week,
        }
    }
}
fn restore(path: &Path) -> Result<(Week, String)> {
    let saved: Checkpoint = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        saved.version == VERSION && saved.revision == engine(),
        "incompatible week checkpoint"
    );
    ensure!(
        saved.offset == saved.week.facts.len()
            && saved.checksum
                == digest(&(VERSION, &saved.revision, POLICY, saved.offset, &saved.week)),
        "checkpoint integrity failure"
    );
    Ok((saved.week, saved.checksum))
}

fn family(kind: &str) -> Result<&'static str> {
    Ok(match kind {
        "opportunity" | "search" | "quote" | "competitor" | "wait" | "no_purchase" | "missed" => {
            "demand"
        }
        "hold" | "expired" | "purchase" | "booked" => "sales",
        "supply" | "boarding" | "delay" | "cancelled" => "operations",
        "reaccommodation" | "hotel" | "service" | "refund" => "recovery",
        "loyalty" | "outcome" => "outcomes",
        _ => anyhow::bail!("unknown week fact {kind}"),
    })
}

fn batch(rows: &[&Fact], week: &Week) -> Result<RecordBatch> {
    let legs = rows
        .iter()
        .map(|r| r.flight.map(|id| &week.network.legs[&id]));
    let columns: [(&str, ArrayRef); 14] = [
        (
            "seq",
            Arc::new(UInt64Array::from_iter_values(rows.iter().map(|r| r.seq))),
        ),
        (
            "day",
            Arc::new(UInt8Array::from_iter_values(rows.iter().map(|r| r.day))),
        ),
        (
            "traveler",
            Arc::new(UInt32Array::from_iter_values(
                rows.iter().map(|r| r.traveler),
            )),
        ),
        (
            "opportunity",
            Arc::new(UInt64Array::from_iter_values(
                rows.iter().map(|r| r.opportunity),
            )),
        ),
        (
            "kind",
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.kind.as_str()),
            )),
        ),
        (
            "flight",
            Arc::new(UInt32Array::from_iter(rows.iter().map(|r| r.flight))),
        ),
        (
            "origin",
            Arc::new(StringArray::from_iter(
                legs.clone().map(|leg| leg.map(|l| l.from.as_str())),
            )),
        ),
        (
            "destination",
            Arc::new(StringArray::from_iter(
                legs.clone().map(|leg| leg.map(|l| l.to.as_str())),
            )),
        ),
        (
            "tail",
            Arc::new(StringArray::from_iter(
                legs.clone().map(|leg| leg.map(|l| l.tail.as_str())),
            )),
        ),
        (
            "scheduled_min",
            Arc::new(arrow_array::Int32Array::from_iter(
                legs.clone().map(|leg| leg.map(|l| l.departure)),
            )),
        ),
        (
            "departed_min",
            Arc::new(arrow_array::Int32Array::from_iter(legs.map(|leg| {
                leg.filter(|l| !l.cancelled).map(|l| l.actual_departure)
            }))),
        ),
        (
            "cents",
            Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.cents))),
        ),
        (
            "points",
            Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.points))),
        ),
        (
            "detail",
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.detail.as_str()),
            )),
        ),
    ];
    // Force a uniform nullable flight column, including all-present batches.
    Ok(RecordBatch::try_from_iter_with_nullable(
        columns.into_iter().map(|(name, array)| {
            (
                name,
                array,
                matches!(
                    name,
                    "flight" | "origin" | "destination" | "tail" | "scheduled_min" | "departed_min"
                ),
            )
        }),
    )?)
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn publish(week: Week, out: &Path, parent: Option<String>) -> Result<()> {
    let snapshot = Checkpoint::new(week);
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::create_dir(out).context("week output must be a fresh directory")?;
    let encoded = serde_json::to_vec(&snapshot)?;
    save(&out.join("checkpoint.json"), &encoded)?;
    let checkpoint_hash = sha(&encoded);
    drop(encoded);
    let mut week = snapshot.week;
    week.finish()?;
    let totals = week.reconcile()?;
    let mut partitions = BTreeMap::new();
    for (i, row) in week.facts.iter().enumerate() {
        ensure!(row.seq == i as u64, "week sequence gap at {i}");
        let day = if let Some(id) = row.flight {
            let leg = week.network.legs.get(&id).context("unknown fact flight")?;
            usize::try_from(leg.departure.div_euclid(1440))?
        } else {
            usize::from(row.day)
        };
        let date = DATES.get(day).context("invalid opportunity date")?;
        partitions
            .entry((date, family(&row.kind)?))
            .or_insert_with(Vec::new)
            .push(row);
    }
    let mut bytes_by_family = BTreeMap::new();
    let mut files = vec![];
    for ((date, family), rows) in partitions {
        let rel = format!("facts/date={date}/family={family}/part-0.parquet");
        let path = out.join(&rel);
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let file = File::create_new(&path)?;
        let data = batch(&rows, &week)?;
        let mut writer = ArrowWriter::try_new(&file, data.schema(), None)?;
        writer.write(&data)?;
        writer.close()?;
        file.sync_all()?;
        let contents = fs::read(&path)?;
        *bytes_by_family.entry(family).or_insert(0usize) += contents.len();
        files.push(
            json!({"path":rel,"bytes":contents.len(),"rows":rows.len(),"sha256":sha(&contents)}),
        );
    }
    let hash = digest(&week.facts);
    let manifest = json!({
        "schema_version":VERSION,"dataset":"synthetic-week","engine_revision":snapshot.revision,
        "codec":"serde-json-v1/sha256","policy":POLICY,"config":week.config,"input_sha256":digest(&week.config),
        "checkpoint":{"path":"checkpoint.json","sha256":checkpoint_hash,"offset":snapshot.offset,"id":snapshot.checksum},
        "parent_checkpoint":parent,"rows":week.facts.len(),"facts_sha256":hash,
        "totals":totals,"bytes_by_family":bytes_by_family,"files":files,
        "partition_basis":"scheduled UTC departure date for flight records, opportunity date otherwise","utc_minute_epoch":"2026-10-29T00:00:00Z"
    });
    save(
        &out.join("manifest.tmp"),
        &serde_json::to_vec_pretty(&manifest)?,
    )?;
    fs::rename(out.join("manifest.tmp"), out.join("manifest.json"))?;
    #[cfg(unix)]
    File::open(out)?.sync_all()?;
    println!(
        "{}",
        json!({"rows":week.facts.len(),"facts_sha256":hash,"totals":totals,"bytes_by_family":bytes_by_family})
    );
    Ok(())
}
