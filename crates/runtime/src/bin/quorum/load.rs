//! Shadow comparison. Replay identical deterministic waves without dispatching effects.
use super::*;
use meridian_runtime::store::Store;

const WAVE: usize = 64;
const SAMPLES: usize = 32;
pub fn distribution(mut times: Vec<u64>) -> Value {
    times.sort_unstable();
    let p = |m: usize| times[(m * times.len()).div_ceil(1000) - 1];
    json!({"p50":p(500),"p95":p(950),"p99":p(990),"p999":p(999),"n":times.len()})
}
#[derive(Default)]
struct Stats {
    latency: Vec<u64>,
    commit: Vec<u64>,
    wait: Vec<u64>,
    apply: Vec<u64>,
    elapsed: u64,
    rejected: usize,
    bytes: u64,
}
fn wave(root: &Path, mode: &str, batch: usize, depth: usize, stats: &mut Stats) -> Result<Writer> {
    let disk = Store::open(&root.join("single"))?;
    let mut replicas = nodes(&root.join("voters"))?;
    let mut leader = Leader::elect(&mut replicas, &ALL, 1)?;
    let mut writer = catalogue();
    let mut log = Vec::new();
    // Each group of eight includes two successful holds, three competing
    // claims, two releases and a timer. Every successful sale spans both legs.
    let inputs: Vec<_> = (0..depth)
        .map(|i| {
            let id = i as u64 + 1;
            match i % 8 {
                0 | 1 | 3 => hold(id as u32, "12A"),
                2 | 5 => hold(id as u32, "12B"),
                4 => Input::Release(id - 4),
                6 => Input::Release(id - 4),
                _ => Input::Timer,
            }
        })
        .collect();
    let start = Instant::now();
    for chunk in inputs.chunks(batch) {
        let queued = start.elapsed().as_nanos() as u64;
        let t = Instant::now();
        let prior = log.len();
        for input in chunk {
            let key = log.len() as u64 + 1;
            log.push(Event {
                key,
                at: Tick(key),
                input: input.clone(),
            });
        }
        match mode {
            "memory" => (),
            "local" => disk.commit(log.len().div_ceil(batch) as u64, &&log[prior..])?,
            "quorum" => {
                leader.current(&mut replicas, &ALL)?;
                ensure!(votes(&mut replicas, &ALL, Rpc::Install(leader.term, log.clone()))? >= 2);
                leader.log = log.clone();
            }
            _ => unreachable!(),
        }
        stats.commit.push(t.elapsed().as_nanos() as u64);
        let applied = Instant::now();
        for e in &log[prior..] {
            stats.rejected += usize::from(writer.apply(e.clone()).is_err());
        }
        stats.apply.push(applied.elapsed().as_nanos() as u64);
        stats.latency.extend(std::iter::repeat_n(
            start.elapsed().as_nanos() as u64,
            chunk.len(),
        ));
        stats.wait.extend(std::iter::repeat_n(queued, chunk.len()));
    }
    stats.elapsed += start.elapsed().as_nanos() as u64;
    ensure!(writer == replay(&log));
    match mode {
        "quorum" => {
            for node in &mut replicas {
                ensure!(node.image()?.log == log);
            }
        }
        "local" => ensure!(
            disk.load::<Vec<Event>>()?
                .into_iter()
                .flatten()
                .eq(log.iter().cloned())
        ),
        _ => (),
    }
    // Logical event bytes, not file-system traffic, IPC or full prefix rewrites.
    stats.bytes += serde_json::to_vec(&log)?.len() as u64;
    Ok(writer)
}
pub fn bench(root: &Path) -> Result<Value> {
    fs::create_dir(root)?;
    let mut rows = Vec::new();
    for depth in [WAVE, 16] {
        let mut reference = None;
        for mode in ["memory", "local", "quorum"] {
            for batch in [1, 8] {
                let mut stats = Stats::default();
                for i in 0..=SAMPLES {
                    let tmp = root.join("trial");
                    let writer = wave(&tmp, mode, batch, depth, &mut stats)?;
                    ensure!(reference.get_or_insert_with(|| writer.clone()) == &writer);
                    fs::remove_dir_all(tmp)?;
                    if i == 0 {
                        stats = Stats::default();
                    }
                }
                let n = SAMPLES * depth;
                rows.push(json!({"mode":mode,"batch":batch,"queue_limit":depth,"offered":SAMPLES*WAVE,
                    "admitted":n,"completed":stats.latency.len(),"shed":SAMPLES*WAVE-n,"business_rejections":stats.rejected,
                    "elapsed_ns":stats.elapsed,"commands_per_second":n as u64*1_000_000_000/stats.elapsed,
                    "latency_ns":distribution(stats.latency),"queue_ns":distribution(stats.wait),
                    "commit_per_batch_ns":distribution(stats.commit),"apply_per_batch_ns":distribution(stats.apply),
                    "logical_bytes":stats.bytes}));
            }
        }
    }
    Ok(json!({"version":1,"waves":SAMPLES,"warmup_waves":1,"wave_size":WAVE,"rows":rows}))
}
