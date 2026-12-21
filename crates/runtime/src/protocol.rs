use meridian_airline::booking::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const KEYS: [&str; 2] = ["DTW-SEA", "DTW-MSP"];
pub fn resource(key: &str) -> Resource {
    Resource {
        operation: if key == KEYS[0] { 3102 } else { 3202 },
        day: 1,
        cabin: 1,
    }
}
pub fn catalogue() -> Writer {
    let legs = KEYS.map(|key| {
        (
            resource(key),
            Leg {
                from: "DTW".into(),
                to: key[4..].into(),
                stopped: false,
                layout: Layout {
                    limit: 3,
                    version: 1,
                    seats: ["12A", "12B", "12C"].map(String::from).into(),
                },
            },
        )
    });
    Writer::new(
        legs.into(),
        KEYS.map(|key| (vec![resource(key)], (1, 18000))).into(),
    )
}
pub fn valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    Reserve {
        version: u8,
        id: String,
        key: String,
        seat: String,
        price_version: u32,
        cents: u64,
    },
    Checkout {
        version: u8,
        id: String,
        booking: u64,
    },
    Release {
        version: u8,
        id: String,
        booking: u64,
    },
}
impl Command {
    pub fn id(&self) -> &str {
        match self {
            Self::Reserve { id, .. } | Self::Checkout { id, .. } | Self::Release { id, .. } => id,
        }
    }
    pub fn valid(&self) -> bool {
        valid_id(self.id())
            && match self {
                Self::Reserve {
                    version, key, seat, ..
                } => {
                    *version == 2
                        && KEYS.contains(&key.as_str())
                        && matches!(seat.as_bytes(), [b'0'..=b'9', b'0'..=b'9', b'A'..=b'Z'])
                }
                Self::Checkout { version, .. } | Self::Release { version, .. } => *version == 2,
            }
    }
    pub fn target(&self) -> Option<u64> {
        match self {
            Self::Reserve { .. } => None,
            Self::Checkout { booking, .. } | Self::Release { booking, .. } => Some(*booking),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Reserve { .. } => "reserve",
            Self::Release { .. } => "release",
            Self::Checkout { .. } => "checkout",
        }
    }
    pub fn input(&self, at: u64, caller: u32) -> Input {
        match self {
            Self::Reserve {
                seat,
                key,
                price_version,
                cents,
                ..
            } => {
                let person = Passenger(caller);
                Input::Reserve(
                    Trip {
                        from: "DTW".into(),
                        to: key[4..].into(),
                        party: [person].into(),
                        legs: vec![Segment {
                            leg: resource(key),
                            layout: 1,
                            claims: vec![(person, seat.clone())],
                        }],
                        price_version: *price_version,
                        cents: *cents,
                    },
                    Tick(at + 300000),
                )
            }
            Self::Checkout { booking, .. } => Input::Checkout(*booking),
            Self::Release { booking, .. } => Input::Release(*booking),
        }
    }
}
pub type Reply = (u16, Value);
pub fn error(code: u16, message: &str) -> Reply {
    (code, json!({"version":2,"error":message}))
}
pub fn missing() -> Reply {
    error(404, "unknown")
}
pub fn busy() -> Reply {
    error(503, "unresolved")
}
pub fn view(id: u64, b: &Booking, at: u64, revision: u64) -> Value {
    json!({"version":2,"booking":id,"status":b.status,"until":b.until.0,"at":at,"revision":revision})
}
