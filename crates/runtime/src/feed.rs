//! Indicative inventory only. Each short read pins one immutable resource version.
//! The HTTP host checks access before every poll, including reconnects.
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, RwLock};

const RETAIN: usize = 8;

#[derive(Clone)]
struct Change {
    base: u64,
    revision: u64,
    available: Arc<[String]>,
}

#[derive(Clone)]
struct Snapshot {
    revision: u64,
    available: Arc<[String]>,
    changes: VecDeque<Change>,
}

#[derive(Clone)]
pub struct Feed {
    epoch: u64,
    index: Arc<RwLock<BTreeMap<String, Arc<Snapshot>>>>,
}

impl Feed {
    pub fn new(epoch: u64) -> Self {
        Self {
            epoch,
            index: Arc::default(),
        }
    }

    /// Only the projection publisher calls this after applying durable state.
    /// A revision can skip unrelated journal entries. Each change identifies
    /// its actual predecessor so a client can detect a missing update.
    pub fn publish(&self, key: &str, available: Vec<String>, revision: u64) {
        let available = Arc::from(available);
        let mut index = self.index.write().expect("projection lock");
        let mut changes = VecDeque::new();
        if let Some(prev) = index.get(key) {
            if revision <= prev.revision {
                return;
            }
            changes = prev.changes.clone();
            if changes.len() == RETAIN {
                changes.pop_front();
            }
            changes.push_back(Change {
                base: prev.revision,
                revision,
                available: Arc::clone(&available),
            });
        }
        index.insert(
            key.to_owned(),
            Arc::new(Snapshot {
                revision,
                available,
                changes,
            }),
        );
    }

    fn pin(&self, key: &str) -> Option<Arc<Snapshot>> {
        self.index
            .read()
            .expect("projection lock")
            .get(key)
            .cloned()
    }

    pub(super) fn revision(&self, key: &str) -> Option<u64> {
        self.pin(key).map(|v| v.revision)
    }

    pub fn read(&self, key: &str, epoch: Option<u64>, after: Option<u64>) -> Value {
        let Some(view) = self.pin(key) else {
            return json!({"error": "unknown_resource"});
        };
        let revision = view.revision;
        let mut response = json!({
            "key": key, "epoch": self.epoch, "revision": revision,
            "manifest": {
                "schema": 1, "watermark": revision, "seat_count": view.available.len(),
                "floor": view.changes.front().map_or(revision, |c| c.base)
            },
            "price_version": 1, "unit_cents": 18000
        });
        let reason = match (epoch, after) {
            (Some(e), _) if e != self.epoch => "epoch",
            (Some(_), Some(cursor)) if cursor > revision => "ahead",
            (Some(_), Some(cursor)) => {
                let start = if cursor == revision {
                    Some(view.changes.len())
                } else {
                    view.changes.iter().position(|c| c.base == cursor)
                };
                if let Some(start) = start {
                    response["kind"] = json!("delta");
                    response["reason"] = json!(if cursor == revision {
                        "current"
                    } else {
                        "resume"
                    });
                    response["changes"] = Value::Array(view.changes.iter().skip(start).map(|c| {
                        json!({"base":c.base, "revision":c.revision, "available":c.available.as_ref()})
                    }).collect());
                    return response;
                }
                "gap"
            }
            _ => "initial",
        };
        response["kind"] = json!("snapshot");
        response["reason"] = json!(reason);
        response["available"] = json!(view.available.as_ref());
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SEA: &str = "DTW-SEA";
    const MSP: &str = "DTW-MSP";

    #[test]
    fn reconnect_two_changes_behind_preserves_key_and_order() {
        let feed = Feed::new(12);
        let reader = feed.clone();
        feed.publish(SEA, vec!["12A".into(), "12B".into()], 0);
        let old = reader.pin(SEA).unwrap();
        feed.publish(SEA, vec!["12B".into()], 1);
        feed.publish(MSP, vec!["3D".into()], 2);
        feed.publish(SEA, vec![], 3);
        feed.publish(SEA, vec!["12A".into()], 3);
        feed.publish(SEA, vec!["12A".into()], 0);
        assert_eq!(old.available.len(), 2);
        let update = reader.read(SEA, Some(12), Some(0));
        assert_eq!(
            update["changes"],
            json!([
                {"base":0, "revision":1, "available":["12B"]},
                {"base":1, "revision":3, "available":[]}
            ])
        );
        assert_eq!(update["manifest"]["seat_count"], 0);
        assert_eq!(reader.read(SEA, Some(12), Some(2))["reason"], "gap");
        assert_eq!(reader.read(SEA, Some(12), Some(3))["changes"], json!([]));
        assert_eq!(reader.read(MSP, None, None)["available"], json!(["3D"]));
    }

    #[test]
    fn a_slow_reader_resets_without_retaining_its_own_queue() {
        let feed = Feed::new(5);
        for n in 0..=10 {
            feed.publish(SEA, vec![format!("{n}A")], n);
        }
        let boundary = feed.read(SEA, Some(5), Some(2));
        assert_eq!(boundary["changes"].as_array().unwrap().len(), RETAIN);
        for (epoch, after, reason) in [
            (Some(5), Some(1), "gap"),
            (Some(4), Some(10), "epoch"),
            (Some(5), Some(11), "ahead"),
            (None, Some(9), "initial"),
            (Some(5), None, "initial"),
        ] {
            let v = feed.read(SEA, epoch, after);
            assert_eq!(v["kind"], "snapshot");
            assert_eq!(v["reason"], reason);
            assert_eq!(v["available"], json!(["10A"]));
            assert_eq!(v["manifest"]["floor"], 2);
            assert_eq!(v["manifest"]["watermark"], 10);
            assert!(v.get("changes").is_none());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "standalone process memory measurement"]
    fn measure_index_swap_rss() {
        fn report(stage: &str) {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            for line in status
                .lines()
                .filter(|s| s.starts_with("VmHWM:") || s.starts_with("VmRSS:"))
            {
                eprintln!("{stage} {line}");
            }
        }
        let feed = Feed::new(1);
        let seats = || {
            (1..=30)
                .flat_map(|r| ('A'..='F').map(move |s| format!("{r}{s}")))
                .collect()
        };
        report("start");
        for n in 0..=8 {
            for key in [SEA, MSP] {
                feed.publish(key, seats(), n);
            }
        }
        let readers = [feed.pin(SEA).unwrap(), feed.pin(MSP).unwrap()];
        report("warm");
        for n in 9..10_009 {
            feed.publish(if n % 2 == 0 { SEA } else { MSP }, seats(), n);
        }
        report("swapped");
        assert!(readers.iter().all(|v| v.revision == 8));
        assert_eq!(feed.pin(SEA).unwrap().revision, 10_008);
    }
}
