//! Versioned, bounded paired experiments over synthetic, immutable inputs.
//! The native runner partitions **seeds**, never customers or treatments.
mod policies;
use anyhow::{Result, ensure};
use policies::{Policy, Pool, Proposal, Study};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub max_seeds: usize,
    pub max_workers: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Guardrail {
    pub metric: String,
    pub min_difference: i32,
    pub max_difference: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Design {
    schema_version: u16,
    dataset_id: String,
    study: Study,
    mode: String,
    fork_minute: i32,
    horizon_minute: i32,
    hypothesis: String,
    population: String,
    pool: Pool,
    cohort_fields: Vec<String>,
    tie_break: String,
    policy_version: u16,
    baseline: Policy,
    candidate: Policy,
    baseline_protected_seats: u16,
    seeds: Vec<u32>,
    replication_unit: String,
    stopping_rule: String,
    sensitivities: Vec<u16>,
    sensitivity_unit: String,
    metric_definitions: BTreeMap<String, String>,
    primary_outcome: String,
    guardrails: Vec<Guardrail>,
    limits: Limits,
    evidence: Vec<String>,
    provenance: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Report {
    pub manifest: Manifest,
    pub manifest_sha256: String,
    pub replications: Vec<Pair>,
    pub metrics: Vec<Estimate>,
    /// Number of paired branches differing in any decision or measurement.
    pub semantic_differences: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Pair {
    pub seed: u32,
    pub sensitivity: u16,
    pub baseline: Proposal,
    pub candidate: Proposal,
    pub changed_ids: Vec<u64>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Estimate {
    pub study: Study,
    pub sensitivity: u16,
    pub metric: String,
    pub n: usize,
    pub baseline: f64,
    pub candidate: f64,
    pub difference: f64,
    /// Sample variance and standard error of paired differences, across seeds.
    pub variance: Option<f64>,
    pub standard_error: Option<f64>,
    pub min: i64,
    pub max: i64,
    pub guardrail_passed: Option<bool>,
}

pub fn template(study: &str) -> Result<&'static str> {
    match study {
        "rebooking" => Ok(include_str!("../../../fixtures/rebooking.json")),
        "upgrades" => Ok(include_str!("../../../fixtures/upgrades.json")),
        "pricing" => Ok(include_str!("../../../fixtures/pricing.json")),
        _ => anyhow::bail!("unknown study"),
    }
}

/// Validated before any worker can access a seed. The private inner type
/// prevents callers from deserializing directly into an executable design.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct Manifest(Design);

impl Manifest {
    /// Pin the dataset, fork, modes, instrumentation, baseline and policy version
    /// to the reviewed v1 design. Only the following controls are configurable.
    pub fn parse(input: &str) -> Result<Self> {
        ensure!(input.len() <= 65536, "manifest exceeds 64 KiB");
        let m: Design = serde_json::from_str(input)?;
        let key = match m.study {
            Study::Rebooking => "rebooking",
            Study::Upgrades => "upgrades",
            Study::Pricing => "pricing",
        };
        let mut design: Design = serde_json::from_str(template(key)?)?;
        ensure!(
            m.pool == policies::pool(m.study),
            "eligible pool or seat budget mismatch"
        );
        ensure!(
            matches!(
                (m.study, m.candidate),
                (Study::Rebooking, Policy::Greedy | Policy::Assignment)
                    | (
                        Study::Upgrades,
                        Policy::Loyalty {
                            tenure_weight: 0..=100
                        }
                    )
                    | (
                        Study::Pricing,
                        Policy::Pricing {
                            protected_seats: 0..=12
                        }
                    )
            ),
            "incompatible candidate"
        );
        ensure!(
            (1..=1024).contains(&m.limits.max_seeds)
                && (1..=8).contains(&m.limits.max_workers)
                && (1..=m.limits.max_seeds).contains(&m.seeds.len())
                && m.seeds.iter().collect::<BTreeSet<_>>().len() == m.seeds.len(),
            "invalid budget or seeds"
        );
        for (rule, expected) in m.guardrails.iter().zip(&mut design.guardrails) {
            ensure!(
                rule.min_difference <= rule.max_difference,
                "invalid guardrail interval"
            );
            expected.min_difference = rule.min_difference;
            expected.max_difference = rule.max_difference;
        }
        design.candidate = m.candidate;
        design.seeds.clone_from(&m.seeds);
        design.limits.clone_from(&m.limits);
        ensure!(
            design == m,
            "manifest differs from the supported {key} v1 design"
        );
        Ok(Self(m))
    }

    pub fn run_local(&self) -> Result<Report> {
        ensure!(
            self.0.seeds.len() <= 16,
            "use native workers for more than 16 seeds"
        );
        Ok(self.0.report(self.0.batch(&self.0.seeds, &|| Ok(false))?))
    }

    /// Join contiguous seed ranges in manifest order. A cancelled or failed
    /// worker aborts the entire comparison instead of shortening the sample.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run_workers(
        &self,
        workers: usize,
        cancelled: impl Fn() -> Result<bool> + Sync,
    ) -> Result<Report> {
        ensure!(
            (1..=self.0.limits.max_workers).contains(&workers),
            "worker count outside declared budget"
        );
        let cancelled = &cancelled;
        let pairs = std::thread::scope(|scope| -> Result<_> {
            let jobs: Vec<_> = self
                .0
                .seeds
                .chunks(self.0.seeds.len().div_ceil(workers))
                .map(|seeds| scope.spawn(move || self.0.batch(seeds, cancelled)))
                .collect();
            let mut pairs = Vec::new();
            for job in jobs {
                pairs.extend(
                    job.join()
                        .map_err(|_| anyhow::anyhow!("worker panicked"))??,
                );
            }
            Ok(pairs)
        })?;
        let report = self.0.report(pairs);
        ensure!(!cancelled()?, "experiment cancelled");
        Ok(report)
    }
}

impl Design {
    fn branch(&self, policy: Policy, seed: u32, sensitivity: u16) -> Result<Proposal> {
        let p = policies::evaluate(policy, &self.pool, seed.into(), sensitivity)?;
        ensure!(
            p.metrics.keys().eq(self.metric_definitions.keys()),
            "metric schema mismatch"
        );
        ensure!(
            p.decisions
                .iter()
                .all(|d| self.fork_minute < d.minute && d.minute <= self.horizon_minute),
            "decision outside treatment window"
        );
        Ok(p)
    }

    fn batch(&self, seeds: &[u32], cancelled: &impl Fn() -> Result<bool>) -> Result<Vec<Pair>> {
        let mut pairs = Vec::new();
        for &seed in seeds {
            for &sensitivity in &self.sensitivities {
                ensure!(!cancelled()?, "experiment cancelled");
                let baseline = self.branch(self.baseline, seed, sensitivity)?;
                let candidate = self.branch(self.candidate, seed, sensitivity)?;
                let final_outcomes = |p: &Proposal| {
                    p.decisions
                        .iter()
                        .map(|d| (d.id, (d.outcome.clone(), d.value)))
                        .collect::<BTreeMap<_, _>>()
                };
                let before = final_outcomes(&baseline);
                let after = final_outcomes(&candidate);
                let mut changed_ids = Vec::new();
                for t in &self.pool.travelers {
                    ensure!(
                        before.contains_key(&t.id) && after.contains_key(&t.id),
                        "missing final outcome"
                    );
                    if before[&t.id] != after[&t.id] {
                        changed_ids.push(t.id);
                    }
                }
                pairs.push(Pair {
                    seed,
                    sensitivity,
                    baseline,
                    candidate,
                    changed_ids,
                });
            }
        }
        Ok(pairs)
    }

    fn report(&self, replications: Vec<Pair>) -> Report {
        let mut metrics = Vec::new();
        for &sensitivity in &self.sensitivities {
            for &metric in policies::metrics(self.study) {
                let samples: Vec<_> = replications
                    .iter()
                    .filter(|p| p.sensitivity == sensitivity)
                    .map(|p| (p.baseline.metrics[metric], p.candidate.metrics[metric]))
                    .collect();
                let n = samples.len();
                let count = n as f64;
                let deltas: Vec<_> = samples.iter().map(|(a, b)| b - a).collect();
                let difference = deltas.iter().sum::<i64>() as f64 / count;
                let variance = (n > 1).then(|| {
                    deltas
                        .iter()
                        .map(|&d| (d as f64 - difference).powi(2))
                        .sum::<f64>()
                        / (count - 1.0)
                });
                metrics.push(Estimate {
                    study: self.study,
                    sensitivity,
                    metric: metric.to_owned(),
                    n,
                    baseline: samples.iter().map(|v| v.0).sum::<i64>() as f64 / count,
                    candidate: samples.iter().map(|v| v.1).sum::<i64>() as f64 / count,
                    difference,
                    variance,
                    standard_error: variance.map(|v| (v / count).sqrt()),
                    min: *deltas.iter().min().unwrap(),
                    max: *deltas.iter().max().unwrap(),
                    guardrail_passed: self.guardrails.iter().find(|r| r.metric == metric).map(
                        |r| {
                            (r.min_difference as f64..=r.max_difference as f64)
                                .contains(&difference)
                        },
                    ),
                });
            }
        }
        Report {
            manifest: Manifest(self.clone()),
            manifest_sha256: crate::digest(self),
            semantic_differences: replications
                .iter()
                .filter(|p| p.baseline != p.candidate)
                .count(),
            replications,
            metrics,
        }
    }
}
