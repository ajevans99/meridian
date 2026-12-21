//! Transport-free commands and receipts for one seat.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd, Default)]
pub struct Tick(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd)]
pub struct Passenger(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Hold { until: Tick },
    Checkout,
    Expire,
    Approved,
    Captured,
    Voided,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd)]
pub enum Effect {
    Authorize,
    Capture,
    Void,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Hold {
    Held,
    Authorizing,
    Expired,
    Consumed,
    Released,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Order {
    PendingAuth,
    PendingCapture,
    PaymentReview,
    Confirmed,
    Cancelled,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub hold: Option<Hold>,
    pub order: Option<Order>,
    pub pending: Option<Effect>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Granted,
    Unavailable,
    Started,
    Released,
    Ignored,
    CaptureRequested,
    VoidRequested,
    Settled,
    Voided,
    Invalid,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub decision: Decision,
    pub status: Status,
    pub emit: Option<Effect>,
}
