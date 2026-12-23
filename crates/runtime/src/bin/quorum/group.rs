//! Shadow group commit under continuous demand. Arrivals follow a seeded
//! open-loop schedule that never waits for replies, so delay is not hidden.
//! One committer drains a bounded queue into synced journal records.
use super::*;
use meridian_runtime::store::Store;
use std::{collections::VecDeque, time::Duration};

pub(super) const DEPTH: usize = 64;
const SEED: u64 = 0x4d45_5249_4449_414e;
const LOADS: [f64; 4] = [0.5, 2.0, 4.0, 8.0];
const POLICIES: [Policy; 3] = [
    Policy {
        limit: 1,
        wait_ns: 0,
    },
    Policy {
        limit: 8,
        wait_ns: 0,
    },
    Policy {
        limit: 8,
        wait_ns: 1_000_000,
    },
];

/// Close a batch at `limit` commands, or once the oldest has waited `wait_ns`
/// while the committer is idle. A busy committer takes the backlog when free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Policy {
    pub limit: usize,
    pub wait_ns: u64,
}
/// Who an arrival serves. Cleanup frees inventory or settles state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Class {
    Cleanup,
    Hot,
    Other,
}
/// Queue slots open to new shopping and to the hot departure. Cleanup may
/// always use the whole queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Admission {
    pub shopping: usize,
    pub hot: usize,
}
pub(super) const FIFO: Admission = Admission {
    shopping: DEPTH,
    hot: DEPTH,
};
/// The arrivals a trial offers, by position in the schedule.
pub(super) trait Workload {
    fn catalogue(&self) -> Writer;
    fn class(&self, i: usize) -> Class;
    /// The earlier arrival whose booking this one acts on.
    fn target(&self, i: usize) -> Option<usize>;
    fn input(&self, i: usize, keys: &[Option<u64>]) -> Input;
}
pub(super) trait Clock {
    fn now(&self) -> u64;
    fn wait_until(&mut self, at: u64);
}
pub(super) struct Real(pub Instant);
impl Clock for Real {
    fn now(&self) -> u64 {
        self.0.elapsed().as_nanos() as u64
    }
    // A host wakes on arrival. macOS adds timer slack of about a quarter of a
    // sleep, so sleep half the remainder and yield for the last 400 µs.
    fn wait_until(&mut self, at: u64) {
        while let Some(left) = at.checked_sub(self.now()).filter(|&n| n > 0) {
            if left > 400_000 {
                std::thread::sleep(Duration::from_nanos(left / 2));
            } else {
                std::thread::yield_now();
            }
        }
    }
}

pub(super) fn distribution(times: Vec<u64>) -> Value {
    match times.is_empty() {
        true => Value::Null,
        false => load::distribution(times),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fate {
    /// The queue was full at arrival. Never counted as completed.
    Shed,
    /// A release whose hold was shed. The client never received a booking.
    Withdrawn,
    Done {
        queue: u64,
        latency: u64,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Close {
    Full,
    Deadline,
    Backlog,
}
#[derive(Debug)]
struct Batch {
    size: usize,
    close: Close,
    commit: u64,
    apply: u64,
    late: u64,
}
#[derive(Debug)]
pub(super) struct Run {
    pub log: Vec<Event>,
    /// The arrival behind each journal entry.
    pub order: Vec<usize>,
    pub decisions: Vec<Decision>,
    pub fates: Vec<Fate>,
    batches: Vec<Batch>,
    pub finished: u64,
}

/// Eight arrivals: three holds on 12A, two on 12B, releases of the first hold
/// on each seat and a timer. Every hold spans both legs of the hot departure.
pub(super) struct Sale;
impl Workload for Sale {
    fn catalogue(&self) -> Writer {
        catalogue()
    }
    fn class(&self, i: usize) -> Class {
        match i % 8 {
            4 | 6 | 7 => Class::Cleanup,
            _ => Class::Hot,
        }
    }
    fn target(&self, i: usize) -> Option<usize> {
        matches!(i % 8, 4 | 6).then(|| i - 4)
    }
    fn input(&self, i: usize, keys: &[Option<u64>]) -> Input {
        let id = i as u32 + 1;
        match i % 8 {
            0 | 1 | 3 => hold(id, "12A"),
            2 | 5 => hold(id, "12B"),
            4 | 6 => Input::Release(keys[i - 4].expect("released hold commits first")),
            _ => Input::Timer,
        }
    }
}
/// Poisson arrivals in nanoseconds from a fixed seed.
pub(super) fn arrivals(rate: f64, seconds: f64, seed: u64) -> Vec<u64> {
    let (mut state, mut t, mut out) = (seed, 0.0, vec![]);
    loop {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let u = ((z >> 11) + 1) as f64 / (1u64 << 53) as f64;
        t -= u.ln() / rate;
        if t >= seconds {
            return out;
        }
        out.push((t * 1e9) as u64);
    }
}

pub(super) fn run<C: Clock>(
    work: &impl Workload,
    admission: Admission,
    arrivals: &[u64],
    policy: Policy,
    clock: &mut C,
    mut commit: impl FnMut(&mut C, u64, &[Event]) -> Result<()>,
) -> Result<Run> {
    ensure!(policy.limit >= 1 && policy.limit <= DEPTH);
    ensure!(admission.hot <= admission.shopping && admission.shopping <= DEPTH);
    let mut writer = work.catalogue().with_index();
    let (mut log, mut order, mut decisions, mut batches) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut fates = vec![None; arrivals.len()];
    let mut keys = vec![None; arrivals.len()];
    let mut queue = VecDeque::new();
    let (mut next, mut free, mut hot) = (0, 0, 0);
    loop {
        let now = clock.now();
        while next < arrivals.len() && arrivals[next] <= now {
            let i = next;
            next += 1;
            let class = work.class(i);
            let open = match class {
                Class::Cleanup => DEPTH,
                Class::Hot if hot >= admission.hot => 0,
                Class::Hot | Class::Other => admission.shopping,
            };
            if work.target(i).is_some_and(|t| fates[t] == Some(Fate::Shed)) {
                fates[i] = Some(Fate::Withdrawn);
            } else if queue.len() < open {
                queue.push_back(i);
                hot += usize::from(class == Class::Hot);
            } else {
                fates[i] = Some(Fate::Shed);
            }
        }
        let Some(&oldest) = queue.front() else {
            if next == arrivals.len() {
                break;
            }
            clock.wait_until(arrivals[next]);
            continue;
        };
        // The schedule is known, so the committer sleeps until the batch
        // would fill or the oldest command reaches the maximum wait.
        let fill = match policy.limit.checked_sub(queue.len() + 1) {
            None => now,
            Some(more) => arrivals.get(next + more).copied().unwrap_or(u64::MAX),
        };
        let due = fill.min(arrivals[oldest].saturating_add(policy.wait_ns));
        if now < due {
            clock.wait_until(due);
            continue;
        }
        let size = queue.len().min(policy.limit);
        let close = if size == policy.limit {
            Close::Full
        } else if free > due {
            Close::Backlog
        } else {
            Close::Deadline
        };
        let late = now - due.max(free);
        let batch: Vec<_> = queue.drain(..size).collect();
        let prior = log.len();
        for &i in &batch {
            let key = log.len() as u64 + 1;
            keys[i] = Some(key);
            hot -= usize::from(work.class(i) == Class::Hot);
            order.push(i);
            log.push(Event {
                key,
                at: Tick(key),
                input: work.input(i, &keys),
            });
        }
        commit(clock, batches.len() as u64 + 1, &log[prior..])?;
        let committed = clock.now();
        decisions.extend(log[prior..].iter().map(|e| writer.apply(e.clone())));
        free = clock.now();
        for i in batch {
            fates[i] = Some(Fate::Done {
                queue: now - arrivals[i],
                latency: free - arrivals[i],
            });
        }
        batches.push(Batch {
            size,
            close,
            commit: committed - now,
            apply: free - committed,
            late,
        });
    }
    let mut replayed = work.catalogue();
    let expected: Vec<_> = log.iter().map(|e| replayed.apply(e.clone())).collect();
    ensure!(
        writer == replayed && decisions == expected,
        "replay diverged"
    );
    Ok(Run {
        log,
        order,
        decisions,
        fates: fates.into_iter().map(Option::unwrap).collect(),
        batches,
        finished: free,
    })
}

pub(super) fn summary(
    load: f64,
    rate: f64,
    policy: Policy,
    run: &Run,
    bytes: u64,
) -> Result<Value> {
    let count = |f: Fate| run.fates.iter().filter(|x| **x == f).count();
    let (shed, withdrawn) = (count(Fate::Shed), count(Fate::Withdrawn));
    let (queue, latency): (Vec<_>, Vec<_>) = run
        .fates
        .iter()
        .filter_map(|f| match f {
            Fate::Done { queue, latency } => Some((*queue, *latency)),
            _ => None,
        })
        .unzip();
    let offered = run.fates.len() - withdrawn;
    ensure!(offered - shed == latency.len() && latency.len() == run.log.len());
    let closed = |c| run.batches.iter().filter(|b| b.close == c).count();
    let field = |f: fn(&Batch) -> u64| distribution(run.batches.iter().map(f).collect());
    Ok(json!({
        "load":load,"offered_per_second":rate.round(),"limit":policy.limit,"max_wait_ns":policy.wait_ns,
        "scheduled":run.fates.len(),"offered":offered,"withdrawn":withdrawn,"shed":shed,
        "admitted":offered-shed,"completed":latency.len(),
        "business_rejections":run.decisions.iter().filter(|d| d.is_err()).count(),
        "finished_ns":run.finished,
        "completed_per_second":(latency.len() as u64 * 1_000_000_000).checked_div(run.finished),
        "latency_ns":distribution(latency),"queue_ns":distribution(queue),
        "batches":run.batches.len(),"closed_full":closed(Close::Full),
        "closed_deadline":closed(Close::Deadline),"closed_backlog":closed(Close::Backlog),
        "batch_size":field(|b| b.size as u64),"commit_per_batch_ns":field(|b| b.commit),
        "apply_per_batch_ns":field(|b| b.apply),"late_start_ns":field(|b| b.late),
        "record_bytes":bytes,
    }))
}

pub(super) fn calibrate(dir: &Path) -> Result<Vec<u64>> {
    let disk = Store::open(dir)?;
    let mut times = Vec::new();
    for n in 1..=220 {
        let event = [Event {
            key: n,
            at: Tick(n),
            input: hold(n as u32, "12A"),
        }];
        let t = Instant::now();
        disk.commit(n, &&event[..])?;
        if n > 20 {
            times.push(t.elapsed().as_nanos() as u64);
        }
    }
    drop(disk);
    fs::remove_dir_all(dir)?;
    Ok(times)
}

/// One real trial in a fresh journal. Returns the run and its record bytes
/// after checking the journal read back from disk.
pub(super) fn trial(
    dir: &Path,
    work: &impl Workload,
    admission: Admission,
    schedule: &[u64],
    policy: Policy,
) -> Result<(Run, u64)> {
    let disk = Store::open(dir)?;
    let result = run(
        work,
        admission,
        schedule,
        policy,
        &mut Real(Instant::now()),
        |_, n, events| disk.commit(n, &events),
    )?;
    ensure!(
        disk.load::<Vec<Event>>()?
            .into_iter()
            .flatten()
            .eq(result.log.iter().cloned()),
        "journal differs from acknowledged log"
    );
    let mut bytes = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().extension().is_some_and(|e| e == "record") {
            bytes += entry.metadata()?.len();
        }
    }
    drop(disk);
    fs::remove_dir_all(dir)?;
    Ok((result, bytes))
}

pub fn bench(root: &Path, seconds: f64, rounds: usize) -> Result<Value> {
    fs::create_dir(root)?;
    let single = calibrate(&root.join("calibration"))?;
    let median = distribution(single.clone())["p50"].as_u64().unwrap();
    let capacity = 1e9 / median as f64;
    let (mut rows, mut pairs, mut serial) = (Vec::new(), Vec::new(), 0);
    for round in 0..rounds {
        for (n, &load) in LOADS.iter().enumerate() {
            let rate = capacity * load;
            let schedule = arrivals(rate, seconds, SEED ^ ((round as u64) << 8 | n as u64));
            let mut runs = Vec::new();
            // Rotate the order so no policy always runs first.
            for k in 0..POLICIES.len() {
                let policy = POLICIES[(k + round) % POLICIES.len()];
                serial += 1;
                let dir = root.join(format!("trial-{serial:03}"));
                let (result, bytes) = trial(&dir, &Sale, FIFO, &schedule, policy)?;
                let mut row = summary(load, rate, policy, &result, bytes)?;
                row["round"] = json!(round);
                row["order"] = json!(k);
                rows.push(row);
                runs.push((policy, result));
            }
            // Policies that admitted every arrival must produce identical
            // journals and decisions.
            runs.retain(|(_, r)| r.fates.iter().all(|f| matches!(f, Fate::Done { .. })));
            if let Some(((_, first), rest)) = runs.split_first() {
                for (_, r) in rest {
                    ensure!(r.log == first.log && r.decisions == first.decisions);
                }
            }
            let identical: Vec<_> = runs
                .iter()
                .map(|(p, _)| json!({"limit":p.limit,"max_wait_ns":p.wait_ns}))
                .collect();
            pairs.push(json!({"round":round,"load":load,"scheduled":schedule.len(),
                "identical_complete_policies":identical}));
        }
    }
    Ok(json!({
        "version":1,"storage":"local","os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "logical_cpus":std::thread::available_parallelism().map(usize::from).ok(),
        "seconds":seconds,"rounds":rounds,"queue_limit":DEPTH,"seed":SEED,
        "single_commit_ns":distribution(single),"single_capacity_per_second":capacity.round(),
        "policies":POLICIES.iter().map(|p| json!({"limit":p.limit,"max_wait_ns":p.wait_ns})).collect::<Vec<_>>(),
        "rows":rows,"pairs":pairs,
    }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub const MS: u64 = 1_000_000;
    pub struct Sim(pub u64);
    impl Clock for Sim {
        fn now(&self) -> u64 {
            self.0
        }
        fn wait_until(&mut self, at: u64) {
            self.0 = self.0.max(at)
        }
    }
    /// Each record takes a fixed time to become durable.
    fn simulate(arrivals: &[u64], limit: usize, wait_ns: u64, cost: u64) -> Run {
        let policy = Policy { limit, wait_ns };
        run(&Sale, FIFO, arrivals, policy, &mut Sim(0), |c, _, _| {
            c.0 += cost;
            Ok(())
        })
        .unwrap()
    }
    fn sizes(run: &Run) -> Vec<usize> {
        run.batches.iter().map(|b| b.size).collect()
    }
    fn every(gap: u64, n: u64) -> Vec<u64> {
        (0..n).map(|i| i * gap).collect()
    }

    #[test]
    fn batches_close_at_limit_deadline_or_backlog() {
        let steady = every(MS, 20);
        let single = simulate(&steady, 1, 0, 5 * MS);
        assert_eq!(sizes(&single), vec![1; 20]);
        // No wait: the first command commits alone and later ones queue
        // behind the in-flight record.
        let eager = simulate(&steady, 8, 0, 5 * MS);
        assert_eq!(sizes(&eager), [1, 5, 5, 5, 4]);
        // A 2 ms wait gathers the first three, then the backlog drives batches.
        let patient = simulate(&steady, 8, 2 * MS, 5 * MS);
        assert_eq!(sizes(&patient), [3, 5, 5, 5, 2]);
        assert_eq!(patient.batches[0].close, Close::Deadline);
        assert_eq!(patient.batches[1].close, Close::Backlog);
        let Fate::Done { queue, .. } = patient.fates[0] else {
            panic!()
        };
        assert_eq!(queue, 2 * MS);
        // A full batch closes before the wait expires.
        let dense = simulate(&every(MS / 10, 8), 8, 2 * MS, 5 * MS);
        assert_eq!(sizes(&dense), [8]);
        assert_eq!(dense.batches[0].close, Close::Full);
        assert_eq!(
            dense.fates[0],
            Fate::Done {
                queue: 7 * MS / 10,
                latency: 57 * MS / 10
            }
        );
        for run in [single, eager, patient, dense] {
            assert!(run.batches.iter().all(|b| b.late == 0));
        }
    }

    #[test]
    fn equal_admitted_traffic_gives_identical_decisions() {
        let steady = every(MS, 40);
        let single = simulate(&steady, 1, 0, 500_000);
        assert!(single.decisions.iter().any(|d| d.is_err()));
        for (limit, wait) in [(8, 0), (8, MS), (64, 10 * MS)] {
            let other = simulate(&steady, limit, wait, 5 * MS);
            assert!(sizes(&other).iter().any(|&n| n > 1));
            assert_eq!(
                (&other.log, &other.decisions),
                (&single.log, &single.decisions)
            );
        }
    }

    #[test]
    fn full_queue_sheds_and_withdraws_dependent_releases() {
        let run = simulate(&[0; 100], 1, 0, MS);
        let count = |f| run.fates.iter().filter(|x| **x == f).count();
        assert_eq!(run.log.len(), DEPTH);
        assert_eq!((count(Fate::Shed), count(Fate::Withdrawn)), (28, 8));
        assert!(
            run.fates[..DEPTH]
                .iter()
                .all(|f| matches!(f, Fate::Done { .. }))
        );
        assert_eq!(
            summary(
                4.0,
                1.0,
                Policy {
                    limit: 1,
                    wait_ns: 0
                },
                &run,
                0
            )
            .unwrap()["admitted"],
            DEPTH
        );
    }

    #[test]
    fn schedule_is_seeded_and_increasing() {
        let a = arrivals(1_000.0, 1.0, SEED);
        assert_eq!(a, arrivals(1_000.0, 1.0, SEED));
        assert!(a.windows(2).all(|w| w[0] <= w[1]) && (900..1_100).contains(&a.len()));
    }

    #[test]
    fn local_journal_matches_acknowledged_log() {
        let root = std::env::temp_dir().join(format!("meridian-group-{}", std::process::id()));
        let result = bench(&root, 0.05, 1);
        let _ = fs::remove_dir_all(&root);
        let result = result.unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), 12);
    }
}
