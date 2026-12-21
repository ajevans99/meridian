//! One UTC day's facts in memory. Global sequence numbers survive partitioning.
use super::{Host, atomic, sha};
use anyhow::{Result, bail, ensure};
use arrow_array::{ArrayRef, Int32Array, RecordBatch, StringArray, UInt32Array, UInt64Array};
use meridian_world::{
    digest,
    history::{Fact, date},
};
use parquet::arrow::ArrowWriter;
use serde::Serialize;
use std::{collections::BTreeMap, fs, sync::Arc};

#[derive(Serialize)]
struct Partition {
    path: String,
    family: &'static str,
    bytes: u64,
    rows: usize,
    sha256: String,
}
#[derive(Serialize)]
pub(super) struct Day {
    pub date: String,
    pub events: usize,
    pub digest: String,
    bytes: u64,
    kinds: BTreeMap<String, u64>,
    files: Vec<Partition>,
}
#[derive(Default, Serialize)]
pub(super) struct Month {
    month: String,
    events: usize,
    bytes: u64,
    kinds: BTreeMap<String, u64>,
    fares: u64,
    refunds: u64,
    seats: u64,
    boardings: u64,
    points: u64,
}
impl Month {
    pub fn new(month: &str) -> Self {
        Self {
            month: month.to_owned(),
            ..Self::default()
        }
    }
}

fn parquet(rows: &[&Fact]) -> Result<Vec<u8>> {
    let columns: [(&str, ArrayRef); 10] = [
        (
            "seq",
            Arc::new(UInt64Array::from_iter_values(rows.iter().map(|r| r.seq))),
        ),
        (
            "day",
            Arc::new(Int32Array::from_iter_values(rows.iter().map(|r| r.day))),
        ),
        (
            "kind",
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.kind.as_str()),
            )),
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
            "flight",
            Arc::new(UInt64Array::from_iter_values(rows.iter().map(|r| r.flight))),
        ),
        (
            "route",
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.route.as_str()),
            )),
        ),
        (
            "cents",
            Arc::new(UInt64Array::from_iter_values(rows.iter().map(|r| r.cents))),
        ),
        (
            "units",
            Arc::new(UInt32Array::from_iter_values(rows.iter().map(|r| r.units))),
        ),
        (
            "detail",
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.detail.as_str()),
            )),
        ),
    ];
    let batch = RecordBatch::try_from_iter(columns)?;
    let mut writer = ArrowWriter::try_new(Vec::new(), batch.schema(), None)?;
    writer.write(&batch)?;
    Ok(writer.into_inner()?)
}
impl Host<'_> {
    pub(super) fn write_day(
        &mut self,
        prefix: &str,
        day: i32,
        facts: &[Fact],
        summary: &mut Month,
    ) -> Result<Day> {
        let date = date(day);
        let month: u8 = date[5..7].parse()?;
        let mut result = Day {
            date: date.clone(),
            events: facts.len(),
            digest: digest(&facts),
            bytes: 0,
            kinds: BTreeMap::new(),
            files: vec![],
        };
        let mut families: BTreeMap<&'static str, Vec<&Fact>> = BTreeMap::new();
        for fact in facts {
            ensure!(day == fact.day, "unexpected fact date");
            let units = u64::from(fact.units);
            let family = match fact.kind.as_str() {
                "intent" | "search" | "wait" | "competitor" | "abandon" => "demand",
                "book" => {
                    summary.fares += fact.cents;
                    "sales"
                }
                "refund" => {
                    summary.refunds += fact.cents;
                    "outcomes"
                }
                "departure" | "board" => {
                    let segment = self.routes.entry((month, fact.route.clone())).or_default();
                    if fact.kind == "departure" {
                        summary.seats += units;
                        segment.0 += units;
                    } else {
                        summary.boardings += units;
                        segment.1 += units;
                    }
                    "operations"
                }
                "delay" | "cancel" => "operations",
                "loyalty" => {
                    summary.points += units;
                    "outcomes"
                }
                other => bail!("unrecognized event kind {other}"),
            };
            *summary.kinds.entry(fact.kind.clone()).or_default() += 1;
            *result.kinds.entry(fact.kind.clone()).or_default() += 1;
            families.entry(family).or_default().push(fact);
        }
        for (family, rows) in families {
            let contents = parquet(&rows)?;
            self.observe()?;
            self.reserve(contents.len())?;
            let dir = format!("date={date}/family={family}");
            let staging = self.options.out.join(".staging").join(&dir);
            fs::create_dir_all(&staging)?;
            atomic(&staging.join("part.parquet"), &contents)?;
            let bytes = contents.len() as u64;
            result.bytes += bytes;
            result.files.push(Partition {
                path: format!("{prefix}/{dir}/part.parquet"),
                family,
                rows: rows.len(),
                bytes,
                sha256: sha(&contents),
            });
        }
        summary.bytes += result.bytes;
        summary.events += result.events;
        Ok(result)
    }
}
