//! Offline v1 synthetic reference adapters. The host supplies pinned JSON lines.
//! Only the fitted direct fare crosses into the operating model.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub terms: String,
    pub geography: String,
    pub vintage: String,
    pub retrieved_utc: String,
    pub sources: BTreeMap<String, Source>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub rows: usize,
    pub accepted: usize,
    pub sha256: String,
    pub transform: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub month: u8,
    pub from: String,
    pub to: String,
    pub seats: u64,
    pub boardings: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub month: u8,
    pub route: String,
    pub unseen_market: bool,
    pub target_seats: u64,
    pub simulated_seats: Option<u64>,
    pub target_bps: u32,
    pub reference_error_bps: u32,
    pub simulated_bps: Option<u32>,
    pub absolute_error_bps: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub protocol: u32,
    pub exploratory: bool,
    pub unsupported: Vec<String>,
    pub coverage: Coverage,
    pub fare_cents: u32,
    pub reference_bps: u32,
    pub tolerance_bps: u32,
    pub minimum_seats: u64,
    pub critical_misses: usize,
    pub missing_or_thin: usize,
    pub simulated_mae_bps: Option<u32>,
    pub reference_mae_bps: Option<u32>,
    pub beats_or_ties_reference: bool,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub quarantine: BTreeMap<String, Vec<String>>,
    pub cancellations: usize,
    pub diversions: usize,
    pub weighted_journeys: u64,
    pub weighted_coupons: u64,
    pub training_direct_weight: u64,
    pub missing_wind: usize,
    pub stations: BTreeSet<String>,
    pub population: BTreeMap<String, u64>,
}

#[derive(Clone, Debug)]
pub struct Inputs {
    pub manifest: Manifest,
    pub fare_cents: u32,
    pub coverage: Coverage,
    pub scheduled_utc: BTreeMap<u32, u32>,
    weather: Vec<Observation>,
    reference_bps: u32,
    targets: Vec<Segment>,
}

macro_rules! embedded {
    ($name:literal) => {
        include_str!(concat!("../../../fixtures/history/v1/", $name))
    };
}

pub fn fixture() -> Result<Inputs> {
    Inputs::load(|name| {
        Ok(match name {
            "manifest.json" => embedded!("manifest.json"),
            "performance.jsonl" => embedded!("performance.jsonl"),
            "t100.jsonl" => embedded!("t100.jsonl"),
            "db1b.jsonl" => embedded!("db1b.jsonl"),
            "noaa.jsonl" => embedded!("noaa.jsonl"),
            "census.jsonl" => embedded!("census.jsonl"),
            _ => anyhow::bail!("unknown reference"),
        }
        .to_owned())
    })
}

fn rows<T: DeserializeOwned, K: Ord>(
    manifest: &Manifest,
    name: &str,
    data: String,
    coverage: &mut Coverage,
    key: impl Fn(&T) -> std::result::Result<K, &'static str>,
) -> Result<Vec<T>> {
    let pin = &manifest.sources[name];
    ensure!(
        format!("{:x}", Sha256::digest(data.as_bytes())) == pin.sha256,
        "{name}: checksum"
    );
    ensure!(data.lines().count() == pin.rows, "{name}: row count");
    let mut seen = BTreeSet::new();
    let mut clean = Vec::new();
    for (i, line) in data.lines().enumerate() {
        let record = serde_json::from_str::<T>(line)
            .map_err(|_| "malformed")
            .and_then(|row| {
                if seen.insert(key(&row)?) {
                    Ok(row)
                } else {
                    Err("duplicate")
                }
            });
        match record {
            Ok(row) => clean.push(row),
            Err(reason) => coverage
                .quarantine
                .entry(name.to_owned())
                .or_default()
                .push(format!("{} {reason}", i + 1)),
        }
    }
    ensure!(
        !clean.is_empty() && clean.len() == pin.accepted,
        "{name}: accepted count"
    );
    Ok(clean)
}

fn route(a: &str, b: &str) -> bool {
    let spoke = |x: &str| matches!(x, "SEA" | "JFK" | "MSP");
    (a == "DTW" && spoke(b)) || (b == "DTW" && spoke(a))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flight {
    id: u32,
    carrier: String,
    from: String,
    to: String,
    day: u32,
    minute: u32,
    offset: i32,
    // Explicit null means cancellation. Missing field is malformed.
    landing: serde_json::Value,
}
impl Flight {
    fn utc(&self) -> Option<u32> {
        if !(1..=366).contains(&self.day) || self.minute >= 1440 {
            return None;
        }
        let standard = match self.from.as_str() {
            "SEA" => -480,
            "MSP" => -360,
            "DTW" | "JFK" => -300,
            _ => return None,
        };
        // UTC transition instants expressed in minutes relative to the service day.
        // The offset check rejects the spring gap and resolves both fall folds.
        if !(standard..=standard + 60).contains(&self.offset) {
            return None;
        }
        let utc = self.minute as i32 - self.offset;
        let dst = (70, 120 - standard)..(308, 60 - standard);
        let expected = standard + 60 * i32::from(dst.contains(&(self.day, utc)));
        (self.offset == expected).then_some((self.day - 1) * 1440 + utc as u32)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Traffic {
    year: u16,
    month: u8,
    origin: String,
    destination: String,
    performed: u32,
    seats: u32,
    boardings: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Purchase {
    id: u32,
    year: u16,
    quarter: u8,
    path: Vec<String>,
    fare_cents: u32,
    weight: u16,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    station: String,
    observed: u32,
    available: u32,
    wind_knots: Option<u16>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct County {
    county: String,
    airport: String,
    population: u32,
}

fn occupancy(boardings: u64, seats: u64) -> u32 {
    ((u128::from(boardings) * 10_000) / u128::from(seats)) as u32
}

impl Inputs {
    /// Only fixed filenames reach the reader. V1 permits synthetic redistribution only.
    pub fn load(mut read: impl FnMut(&str) -> Result<String>) -> Result<Self> {
        let manifest: Manifest =
            serde_json::from_str(&read("manifest.json")?).context("reference manifest")?;
        let schema: Manifest = serde_json::from_str(embedded!("manifest.json"))?;
        ensure!(
            manifest.schema == schema.schema
                && manifest.terms == schema.terms
                && manifest.geography == schema.geography
                && manifest.vintage == schema.vintage
                && manifest.retrieved_utc == schema.retrieved_utc
                && manifest.sources.keys().eq(schema.sources.keys()),
            "unsupported synthetic reference manifest"
        );
        for (name, source) in &manifest.sources {
            ensure!(
                source.transform == schema.sources[name].transform && source.rows <= 100_000,
                "{name}: unsupported transform or excerpt size"
            );
        }
        let mut coverage = Coverage::default();
        let mut scheduled_utc = BTreeMap::new();
        let flights = rows(
            &manifest,
            "performance.jsonl",
            read("performance.jsonl")?,
            &mut coverage,
            |f: &Flight| {
                if f.carrier != "MN"
                    || !route(&f.from, &f.to)
                    || !(f.landing.is_null()
                        || matches!(f.landing.as_str(), Some("DTW" | "JFK" | "MSP" | "SEA")))
                {
                    return Err("unknown operating key");
                }
                f.utc().ok_or("invalid local time")?;
                Ok(f.id)
            },
        )?;
        for f in flights {
            scheduled_utc.insert(f.id, f.utc().unwrap());
            if f.landing.is_null() {
                coverage.cancellations += 1
            } else if f.landing != f.to {
                coverage.diversions += 1
            }
        }

        let traffic = rows(
            &manifest,
            "t100.jsonl",
            read("t100.jsonl")?,
            &mut coverage,
            |r: &Traffic| {
                if !(2023..=2024).contains(&r.year)
                    || !(1..=12).contains(&r.month)
                    || !route(&r.origin, &r.destination)
                    || r.performed == 0
                    || r.seats < r.performed
                    || r.boardings > r.seats
                {
                    return Err("invalid performed segment");
                }
                Ok((r.year, r.month, r.origin.clone(), r.destination.clone()))
            },
        )?;
        let mut targets = Vec::new();
        let (mut boarded, mut offered) = (0u64, 0u64);
        for r in traffic {
            if r.year == 2023 {
                if r.origin != "JFK" && r.destination != "JFK" {
                    boarded += u64::from(r.boardings);
                    offered += u64::from(r.seats);
                }
            } else {
                targets.push(Segment {
                    month: r.month,
                    from: r.origin,
                    to: r.destination,
                    seats: r.seats.into(),
                    boardings: r.boardings.into(),
                });
            }
        }
        ensure!(
            offered > 0 && targets.len() == 72,
            "need training and all 72 holdout cells"
        );

        let purchases = rows(
            &manifest,
            "db1b.jsonl",
            read("db1b.jsonl")?,
            &mut coverage,
            |r: &Purchase| {
                if !(2023..=2024).contains(&r.year)
                    || !(1..=4).contains(&r.quarter)
                    || !(2..=3).contains(&r.path.len())
                    || r.path.first() == r.path.last()
                    || !r.path.windows(2).all(|ab| route(&ab[0], &ab[1]))
                    || r.weight == 0
                    || !(1..=1_000_000).contains(&r.fare_cents)
                {
                    return Err("invalid journey");
                }
                Ok((r.year, r.quarter, r.id))
            },
        )?;
        let mut weighted_fares = 0u64;
        for r in purchases {
            let weight = u64::from(r.weight);
            coverage.weighted_journeys += weight;
            coverage.weighted_coupons += weight * (r.path.len() - 1) as u64;
            if r.year == 2023 && r.path.len() == 2 && !r.path.iter().any(|a| a == "JFK") {
                coverage.training_direct_weight += weight;
                weighted_fares += weight * u64::from(r.fare_cents);
            }
        }
        ensure!(
            coverage.training_direct_weight > 0,
            "missing direct fare training"
        );
        let fare_cents = (weighted_fares / coverage.training_direct_weight) as u32;

        let weather = rows(
            &manifest,
            "noaa.jsonl",
            read("noaa.jsonl")?,
            &mut coverage,
            |r: &Observation| {
                if !matches!(r.station.as_str(), "KDTW" | "KSEA" | "KJFK" | "KMSP") {
                    return Err("stale station");
                }
                if r.observed >= 366 * 1440
                    || !r.observed.is_multiple_of(60)
                    || r.available < r.observed
                {
                    return Err("invalid observation time");
                }
                Ok((r.station.clone(), r.observed))
            },
        )?;
        for r in &weather {
            coverage.stations.insert(r.station.clone());
            coverage.missing_wind += usize::from(r.wind_knots.is_none());
        }
        let population = rows(
            &manifest,
            "census.jsonl",
            read("census.jsonl")?,
            &mut coverage,
            |r: &County| {
                if !matches!(
                    (r.county.as_str(), r.airport.as_str()),
                    ("26163", "DTW") | ("53033", "SEA") | ("27053", "MSP") | ("36081", "JFK")
                ) || r.population == 0
                {
                    return Err("invalid catchment");
                }
                Ok(r.county.clone())
            },
        )?;
        for r in population {
            *coverage.population.entry(r.airport).or_default() += u64::from(r.population);
        }
        Ok(Self {
            manifest,
            coverage,
            scheduled_utc,
            weather,
            targets,
            fare_cents,
            reference_bps: occupancy(boarded, offered),
        })
    }

    pub fn wind_knots(&self, airport: &str, as_of: u32) -> Option<u16> {
        self.weather
            .iter()
            .filter(|r| r.station.strip_prefix('K') == Some(airport) && r.available <= as_of)
            .max_by_key(|r| r.observed)?
            .wind_knots
    }

    /// Evaluate only complete, unambiguous route-months. Missing or thin groups
    /// fail the gate rather than silently improving aggregate error.
    pub fn evaluate(&self, actual: &[Segment]) -> Report {
        const TOLERANCE: u32 = 1_000;
        const MINIMUM: u64 = 100;
        let mut cells = Vec::new();
        let mut missing_or_thin = 0;
        let mut critical_misses = 0;
        let mut simulated_sum = 0;
        let mut reference_sum = 0;
        for target in &self.targets {
            let target_bps = occupancy(target.boardings, target.seats);
            let mut matching = actual
                .iter()
                .filter(|r| r.month == target.month && r.from == target.from && r.to == target.to);
            let unique = matching.next().filter(|_| matching.next().is_none());
            let simulated_bps = unique
                .filter(|r| r.seats >= MINIMUM && target.seats >= MINIMUM && r.boardings <= r.seats)
                .map(|r| occupancy(r.boardings, r.seats));
            let absolute_error_bps = simulated_bps.map(|value| value.abs_diff(target_bps));
            let reference_error_bps = self.reference_bps.abs_diff(target_bps);
            if let Some(error) = absolute_error_bps {
                critical_misses += usize::from(error > TOLERANCE);
                simulated_sum += error;
                reference_sum += reference_error_bps;
            } else {
                missing_or_thin += 1
            }
            cells.push(Cell {
                month: target.month,
                route: format!("{}-{}", target.from, target.to),
                unseen_market: target.from == "JFK" || target.to == "JFK",
                target_seats: target.seats,
                simulated_seats: unique.map(|r| r.seats),
                target_bps,
                reference_error_bps,
                simulated_bps,
                absolute_error_bps,
            });
        }
        let n = (cells.len() - missing_or_thin) as u32;
        Report {
            protocol: 1,
            exploratory: true,
            unsupported: [
                "international demand",
                "real airline calibration",
                "rejected offers and willingness to pay",
                "weather and population response",
            ]
            .map(String::from)
            .into(),
            coverage: self.coverage.clone(),
            fare_cents: self.fare_cents,
            reference_bps: self.reference_bps,
            tolerance_bps: TOLERANCE,
            minimum_seats: MINIMUM,
            critical_misses,
            missing_or_thin,
            simulated_mae_bps: simulated_sum.checked_div(n),
            reference_mae_bps: reference_sum.checked_div(n),
            beats_or_ties_reference: missing_or_thin == 0 && simulated_sum <= reference_sum,
            cells,
        }
    }
}
