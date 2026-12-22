//! Bounded simulation host. A sealed segment ends with a cold-startable
//! checkpoint. Day hashes cover ordered engine facts only, never CPU or I/O.
mod partitions;
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use meridian_world::{
    calibration::{self, Inputs, Segment},
    digest,
    history::{Config, History, Proxy, date},
};
use partitions::{Day, Month};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

const VERSION: u8 = 1;
const MIB: u64 = 1024 * 1024;
const START: i32 = -365;
const END: i32 = 366;
const RECOVERY_RESERVE: u64 = 16 * 1024;

fn pair(s: &str) -> Result<[u16; 2]> {
    let (sea, msp) = s
        .split_once(',')
        .context("expected two comma-separated integers")?;
    Ok([sea.parse()?, msp.parse()?])
}

fn nearest_market(population: &BTreeMap<String, u64>) -> Result<Proxy> {
    let get = |code: &str| {
        population
            .get(code)
            .copied()
            .context("missing proxy catchment")
    };
    let target = get("JFK")?;
    Ok(
        if target.abs_diff(get("SEA")?) < target.abs_diff(get("MSP")?) {
            Proxy::Sea
        } else {
            Proxy::Msp
        },
    )
}

#[derive(Subcommand)]
pub enum Command {
    /// Warm from 2023-01-01, or use an explicit cold start for scale trials.
    Run {
        #[command(flatten)]
        options: Options,
        #[arg(long, default_value = "2023-01-01")]
        start: String,
        #[arg(long, default_value_t = 10000)]
        agents: u32,
        /// Opportunity rate multiplier, in basis points.
        #[arg(long, default_value_t = 10000)]
        demand_bps: u32,
        /// Bound peaks at summer intensity and set SEA,MSP destination weights in basis points.
        #[arg(long, value_parser = pair)]
        profile_v2: Option<[u16; 2]>,
        /// Transfer the closest training catchment and set ordinary,peak intensity percentages.
        #[arg(long, value_parser = pair, requires = "profile_v2")]
        seasons_v3: Option<[u16; 2]>,
        /// Sensitivity control using the nearest scheduled duration (MSP).
        #[arg(long, requires = "seasons_v3")]
        duration_proxy: bool,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long)]
        no_storm: bool,
    },
    /// Restore into a new output tree, leaving parent files untouched.
    Resume {
        #[command(flatten)]
        options: Options,
        #[arg(long)]
        checkpoint: PathBuf,
    },
}

#[derive(Args, Serialize)]
pub struct Options {
    #[arg(long)]
    #[serde(skip)]
    out: PathBuf,
    /// Directory of pinned normalized sources. Defaults to the embedded fixture.
    #[arg(long)]
    #[serde(skip)]
    inputs: Option<PathBuf>,
    /// Exclusive ISO date, through 2025-01-01.
    #[arg(long, default_value = "2025-01-01")]
    end: String,
    #[arg(long, default_value_t = 1)]
    workers: usize,
    #[arg(long)]
    wall_seconds: u64,
    #[arg(long)]
    memory_mib: u64,
    #[arg(long)]
    storage_mib: u64,
}
fn day_for(s: &str) -> Result<i32> {
    (START..=END)
        .find(|d| date(*d) == s)
        .context("date must be 2023-01-01 through 2025-01-01")
}
fn engine() -> String {
    sha(concat!(
        include_str!("../../world/src/history.rs"),
        include_str!("../../world/src/history/calendar.rs"),
        include_str!("../../world/src/history/choice.rs"),
        include_str!("../../world/src/history/operations.rs"),
        include_str!("../../world/src/calibration.rs"),
        include_str!("../../world/src/connecting.rs"),
        include_str!("../../airline/src/booking.rs"),
        include_str!("../../domain/src/lib.rs"),
    )
    .as_bytes())
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot<T> {
    version: u8,
    baseline_id: String,
    initialized: i32,
    checksum: String,
    state: T,
}
#[derive(Serialize)]
struct Entry {
    date: String,
    path: String,
    bytes: u64,
    sha256: String,
    pending: usize,
    points: u64,
    repeat_travelers: u32,
    future_bookings: usize,
}
fn baseline(state: &History, refs: &Inputs, initialized: i32) -> String {
    digest(&(
        VERSION,
        engine(),
        &refs.manifest,
        initialized,
        &state.config,
    ))
}
fn restore(bytes: &[u8], refs: &Inputs) -> Result<(History, i32)> {
    let saved: Snapshot<History> = serde_json::from_slice(bytes)?;
    ensure!(
        saved.version == VERSION
            && (START..=END).contains(&saved.initialized)
            && (saved.initialized..=END).contains(&saved.state.day)
            && saved.baseline_id == baseline(&saved.state, refs, saved.initialized)
            && saved.checksum == digest(&(&saved.baseline_id, &saved.state)),
        "checkpoint does not match pinned engine, references or state"
    );
    saved.state.validate()?;
    Ok((saved.state, saved.initialized))
}
impl Command {
    pub fn run(self) -> Result<()> {
        let start = Instant::now();
        let options = match &self {
            Self::Run { options, .. } | Self::Resume { options, .. } => options,
        };
        ensure!(
            (1..=64).contains(&options.workers),
            "workers outside 1..=64"
        );
        let end = day_for(&options.end)?;
        let refs = match &options.inputs {
            Some(root) => Inputs::load(|name| Ok(fs::read_to_string(root.join(name))?))?,
            None => calibration::fixture()?,
        };
        let (state, initialized, parent) = match &self {
            Self::Run {
                start,
                agents,
                seed,
                no_storm,
                demand_bps,
                profile_v2,
                seasons_v3,
                duration_proxy,
                ..
            } => {
                let first = day_for(start)?;
                let config = Config {
                    agents: *agents,
                    seed: *seed,
                    storm: !*no_storm,
                    fare_cents: refs.fare_cents,
                    demand_bps: *demand_bps,
                    profile_v2: *profile_v2,
                    seasons_v3: *seasons_v3,
                    proxy_v3: match (seasons_v3, duration_proxy) {
                        (None, _) => None,
                        (Some(_), true) => Some(Proxy::Msp),
                        (Some(_), false) => Some(nearest_market(&refs.coverage.population)?),
                    },
                };
                let h = History::cold(config, first)?;
                (h, first, None)
            }
            Self::Resume { checkpoint, .. } => {
                let bytes = fs::read(checkpoint)?;
                let (h, first) = restore(&bytes, &refs)?;
                (h, first, Some(sha(&bytes)))
            }
        };
        ensure!(state.day < end, "empty or reversed time window");
        state.validate()?;
        let mut host = Host::open(options, start)?;
        let result = host.publish(state, initialized, parent, end, &refs);
        // Only the fresh, host-owned staging directory can be discarded.
        let staging = options.out.join(".staging");
        if staging.exists() {
            fs::remove_dir_all(staging)?;
        }
        // A manifest may exhaust the last bytes after the closing checkpoint.
        // Return the previous opening so replay can still produce the missing segment.
        if result.is_err() && host.catalog.last().is_some_and(|e| e.date == options.end) {
            let end = host.catalog.pop().unwrap();
            fs::remove_file(options.out.join(end.path))?;
            let previous = host.catalog.last().expect("nonempty simulation window");
            let segment = options.out.join(format!("facts/segment={}", previous.date));
            if segment.exists() {
                fs::remove_dir_all(segment)?;
            }
        }
        if let Err(e) = &result
            && let Some(saved) = host.catalog.last()
        {
            let progress = json!({"version":VERSION,"reason":e.to_string(),"last_checkpoint":saved.path,
            "sha256":saved.sha256,"next_date":saved.date,"status":"incomplete"});
            let bytes = serde_json::to_vec(&progress)?;
            if bytes.len() as u64 <= RECOVERY_RESERVE {
                atomic(&options.out.join("progress.json"), &bytes)?;
            }
        }
        result
    }
}

fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = File::create_new(&tmp)?;
    let publish = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        File::open(path.parent().unwrap())?.sync_all()?;
        Ok(())
    })();
    if publish.is_err() {
        let _ = fs::remove_file(tmp);
    }
    publish
}

#[cfg(target_os = "linux")]
fn rss() -> Result<u64> {
    let status = fs::read_to_string("/proc/self/status")?;
    Ok(status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|s| s.split_whitespace().next())
        .context("unavailable process high-water mark")?
        .parse::<u64>()?
        * 1024)
}
#[cfg(not(target_os = "linux"))]
fn rss() -> Result<u64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()?;
    ensure!(output.status.success(), "cannot measure resident memory");
    Ok(std::str::from_utf8(&output.stdout)?.trim().parse::<u64>()? * 1024)
}
struct Host<'a> {
    options: &'a Options,
    started: Instant,
    peak: u64,
    bytes: u64,
    catalog: Vec<Entry>,
    routes: BTreeMap<(u8, String), (u64, u64)>,
}
impl<'a> Host<'a> {
    fn open(options: &'a Options, started: Instant) -> Result<Self> {
        let out = &options.out;
        if let Some(p) = out.parent() {
            fs::create_dir_all(p)?;
        }
        fs::create_dir(out).context("history output must be a fresh directory")?;
        fs::create_dir(out.join("facts"))?;
        fs::create_dir(out.join("checkpoints"))?;
        Ok(Self {
            options,
            started,
            peak: 0,
            bytes: 0,
            catalog: vec![],
            routes: BTreeMap::new(),
        })
    }
    fn observe(&mut self) -> Result<()> {
        self.peak = self.peak.max(rss()?);
        ensure!(
            self.peak <= self.options.memory_mib.saturating_mul(MIB),
            "memory budget exceeded"
        );
        ensure!(
            self.started.elapsed().as_secs() < self.options.wall_seconds,
            "wall-time budget exceeded"
        );
        Ok(())
    }
    fn reserve(&mut self, bytes: usize) -> Result<()> {
        let total = self
            .bytes
            .checked_add(bytes as u64)
            .context("storage counter overflow")?;
        ensure!(
            total.saturating_add(RECOVERY_RESERVE) <= self.options.storage_mib.saturating_mul(MIB),
            "storage budget exceeded"
        );
        self.bytes = total;
        Ok(())
    }
    fn seal(&mut self, state: &History, baseline_id: &str, initialized: i32) -> Result<()> {
        state.validate()?;
        let snapshot = Snapshot {
            version: VERSION,
            baseline_id: baseline_id.to_owned(),
            initialized,
            checksum: digest(&(baseline_id, state)),
            state,
        };
        let bytes = serde_json::to_vec(&snapshot)?;
        self.reserve(bytes.len())?;
        let date = date(state.day);
        let path = format!("checkpoints/{date}.json");
        atomic(&self.options.out.join(&path), &bytes)?;
        self.catalog.push(Entry {
            date,
            path,
            bytes: bytes.len() as u64,
            sha256: sha(&bytes),
            pending: state.pending(),
            points: state.points(),
            future_bookings: state.future_bookings(),
            repeat_travelers: state.repeat_travelers(),
        });
        Ok(())
    }
    fn publish(
        &mut self,
        mut state: History,
        initialized: i32,
        parent: Option<String>,
        end: i32,
        refs: &Inputs,
    ) -> Result<()> {
        let start = state.day;
        let id = baseline(&state, refs, initialized);
        self.seal(&state, &id, initialized)
            .context("could not reserve opening checkpoint")?;
        // Keep only aggregate fitting statistics for the pre-report window.
        let mut training = BTreeMap::<String, [u64; 2]>::new();
        let mut days = Vec::<Day>::new();
        let mut months = Vec::<Month>::new();
        let staging = self.options.out.join(".staging");
        while state.day < end {
            self.observe()?;
            let opening = date(state.day);
            let month = &opening[..7];
            let mut summary = Month::new(month);
            fs::create_dir(&staging)?;
            let prefix = format!("facts/segment={opening}");
            while state.day < end && date(state.day).starts_with(month) {
                self.observe()?;
                let today = state.day;
                let facts = state.advance(self.options.workers)?;
                ensure!(state.day == today + 1, "engine skipped date");
                self.observe()?;
                if today < 0 {
                    for fact in &facts {
                        let key = match fact.kind.as_str() {
                            "departure" => 0,
                            "board" => 1,
                            _ => continue,
                        };
                        training
                            .entry(format!("{month}/{}", fact.route))
                            .or_default()[key] += u64::from(fact.units);
                    }
                }
                if today >= 0 {
                    days.push(self.write_day(&prefix, today, &facts, &mut summary)?);
                }
            }
            self.observe()?;
            if !opening.starts_with("2023") {
                fs::rename(&staging, self.options.out.join(&prefix))?;
                months.push(summary);
            } else {
                fs::remove_dir(&staging)?;
            }
            if let Err(e) = self.seal(&state, &id, initialized) {
                let segment = self.options.out.join(&prefix);
                if segment.exists() {
                    fs::remove_dir_all(segment)?;
                }
                return Err(e);
            }
        }
        // Do not compare a partial simulation interval with full-month references.
        let window_start = date(start);
        let window_end = date(end);
        let actual = self
            .routes
            .iter()
            .filter(|((month, _), _)| {
                let opens = format!("2024-{month:02}-01");
                let closes = if *month == 12 {
                    String::from("2025-01-01")
                } else {
                    format!("2024-{:02}-01", month + 1)
                };
                window_start <= opens && window_end >= closes
            })
            .map(|((month, route), &(seats, boardings))| {
                let (from, to) = route.split_once('-').context("invalid route")?;
                Ok(Segment {
                    month: *month,
                    from: from.into(),
                    to: to.into(),
                    seats,
                    boardings,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let quality = refs.evaluate(&actual);
        let canonical_digest = digest(
            &days
                .iter()
                .map(|d| (&d.date, &d.digest))
                .collect::<Vec<_>>(),
        );
        let origin = if parent.is_some() {
            "regenerated"
        } else {
            "original"
        };
        let events: usize = days.iter().map(|d| d.events).sum();
        self.observe()?;
        let manifest = json!({
            "schema_version":VERSION,"flagship":"DTW","baseline_id":id,"canonical_digest":canonical_digest,
            "engine":engine(),"references":refs.manifest,"quality":quality,"classification":"exploratory",
            "international":"unvalidated synthetic assumptions","config":state.config,
            "origin":origin,"parent_checkpoint":parent,"initialized":date(initialized),"start":date(start),"end":date(end),
            "training_seats_boardings":training,"warmup_days":end.min(0)-start.min(0),"days":days,"months":months,"events":events,"checkpoints":self.catalog,
            "limits":self.options,"telemetry":{"workers":self.options.workers,"wall_ms":self.started.elapsed().as_millis(),
            "peak_rss_bytes":self.peak,"payload_bytes":self.bytes}
        });
        let bytes = serde_json::to_vec(&manifest)?;
        self.reserve(bytes.len())?;
        self.observe()?;
        atomic(&self.options.out.join("manifest.json"), &bytes)?;
        println!(
            "{}",
            json!({"baseline_id":id,"canonical_digest":canonical_digest,"events":events,"days":days.len(),"bytes":self.bytes,"peak_rss_bytes":self.peak,"wall_ms":self.started.elapsed().as_millis()})
        );
        Ok(())
    }
}
