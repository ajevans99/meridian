//! Local diagnostics for the connected host. No domain payload enters this module.
//! Metric cardinality is fixed at compile time. Export runs off the writer thread.
use serde::Serialize;
use std::{
    fmt::Write as _,
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const STAGES: [&str; 14] = [
    "client",
    "transport",
    "admission",
    "queue",
    "commit",
    "apply",
    "outbox",
    "provider",
    "reconciliation",
    "overload",
    "rejection",
    "lookup",
    "unknown",
    "replay",
];
const GAUGES: [&str; 6] = [
    "queue_depth",
    "pending_effects",
    "exposure_cents",
    "world_events",
    "world_wall_ms",
    "world_peak_rss_bytes",
];

#[derive(Default)]
struct Counts {
    spans: [AtomicU64; STAGES.len()],
    micros: [AtomicU64; STAGES.len()],
    gauges: [AtomicU64; GAUGES.len()],
    dropped: AtomicU64,
    exported: AtomicU64,
    export_micros: AtomicU64,
}

#[derive(Serialize)]
struct Span {
    trace: u64,
    stage: &'static str,
    ended_unix_us: u128,
    elapsed_us: u64,
}

#[derive(Clone)]
pub struct Telemetry {
    counts: Arc<Counts>,
    sink: Option<SyncSender<Span>>,
}

impl Telemetry {
    pub fn new(path: Option<PathBuf>) -> Self {
        let counts = Arc::new(Counts::default());
        let sink = path.map(|path| {
            let (tx, rx) = sync_channel::<Span>(256);
            let stats = counts.clone();
            // If thread creation fails the receiver disconnects. Each subsequent
            // try_send then records a dropped span without affecting admission.
            let _ = std::thread::Builder::new()
                .name("local-trace".into())
                .spawn(move || {
                    for span in rx {
                        let start = Instant::now();
                        let outcome = if append(&path, &span).is_ok() {
                            &stats.exported
                        } else {
                            &stats.dropped
                        };
                        stats
                            .export_micros
                            .fetch_add(micros(start.elapsed()), Relaxed);
                        outcome.fetch_add(1, Relaxed);
                    }
                });
            tx
        });
        Self { counts, sink }
    }

    /// Pass an opaque internal correlation number. Never use customer data.
    pub fn span(&self, trace: u64, stage: &'static str, elapsed: Duration) {
        let Some(i) = STAGES.iter().position(|&s| s == stage) else {
            return;
        };
        let elapsed_us = micros(elapsed);
        self.counts.micros[i].fetch_add(elapsed_us, Relaxed);
        self.counts.spans[i].fetch_add(1, Relaxed);
        if let Some(sink) = &self.sink {
            let span = Span {
                trace,
                stage,
                ended_unix_us: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros(),
                elapsed_us,
            };
            if sink.try_send(span).is_err() {
                self.counts.dropped.fetch_add(1, Relaxed);
            }
        }
    }

    pub fn gauge(&self, name: &'static str, value: u64) {
        if let Some(i) = GAUGES.iter().position(|&s| s == name) {
            self.counts.gauges[i].store(value, Relaxed);
        }
    }

    pub fn metrics(&self) -> String {
        let c = &self.counts;
        let mut out = String::new();
        for (name, values, divisor) in [
            ("stage_total", &c.spans, 1.0),
            ("stage_seconds_total", &c.micros, 1e6),
        ] {
            writeln!(out, "# TYPE meridian_{name} counter").unwrap();
            for (stage, count) in STAGES.iter().zip(values) {
                let value = count.load(Relaxed) as f64 / divisor;
                writeln!(out, "meridian_{name}{{stage=\"{stage}\"}} {value}").unwrap();
            }
        }
        for (name, gauge) in GAUGES.iter().zip(&c.gauges) {
            writeln!(out, "# TYPE meridian_{name} gauge").unwrap();
            writeln!(out, "meridian_{name} {}", gauge.load(Relaxed)).unwrap();
        }
        for (name, value, divisor) in [
            ("dropped_total", &c.dropped, 1.0),
            ("exported_total", &c.exported, 1.0),
            ("export_seconds_total", &c.export_micros, 1e6),
        ] {
            writeln!(out, "# TYPE meridian_trace_{name} counter").unwrap();
            writeln!(
                out,
                "meridian_trace_{name} {}",
                value.load(Relaxed) as f64 / divisor
            )
            .unwrap();
        }
        out
    }
}

fn micros(d: Duration) -> u64 {
    d.as_micros().try_into().unwrap_or(u64::MAX)
}

fn append(path: &Path, span: &Span) -> io::Result<()> {
    let mut line = serde_json::to_vec(span)?;
    line.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_payload_fields_or_unbounded_labels() {
        let (tx, rx) = sync_channel(1);
        let t = Telemetry {
            counts: Arc::default(),
            sink: Some(tx),
        };
        let secret = "Bearer fake-token/booking/412";
        t.span(421899, secret, Duration::ZERO);
        t.gauge(secret, 1);
        t.span(421899, "commit", Duration::from_millis(7));
        let json = serde_json::to_value(rx.try_recv().unwrap()).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 4);
        assert_eq!(json["trace"], 421899);
        assert_eq!(json["elapsed_us"], 7000);
        assert_eq!(json["stage"], "commit");
        assert!(json["ended_unix_us"].is_number());
        assert!(!json.to_string().contains(secret));
        for id in 0..10000 {
            t.span(id, "commit", Duration::ZERO);
        }
        t.clone().gauge("queue_depth", 3);
        let text = t.metrics();
        assert!(!text.contains(secret) && !text.contains("421899"));
        assert!(text.contains("meridian_queue_depth 3\n"));
        assert!(text.contains("meridian_stage_total{stage=\"commit\"} 10001\n"));
        assert!(text.contains("meridian_stage_seconds_total{stage=\"commit\"} 0.007\n"));
        assert_eq!(
            text.lines().filter(|line| !line.starts_with('#')).count(),
            37
        );
        // One span fits the queue. Nothing waits for the stalled receiver.
        assert!(text.contains("meridian_trace_dropped_total 9999\n"));
    }

    #[test]
    fn inaccessible_sink_preserves_metrics() {
        let t = Telemetry::new(Some(std::env::temp_dir()));
        t.span(1, "provider", Duration::ZERO);
        let start = Instant::now();
        while t.counts.dropped.load(Relaxed) == 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            t.metrics()
                .contains("meridian_stage_total{stage=\"provider\"} 1\n")
        );
    }
}
