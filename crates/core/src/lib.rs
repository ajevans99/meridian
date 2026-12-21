//! Portable client session. Only receipts change confirmed state.
use meridian_domain::*;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub actor: Passenger,
    pub status: Status,
    pub in_flight: Option<Command>,
}
#[derive(Debug, Clone, Copy)]
pub enum Action {
    Select(Tick),
    Pay,
    Received(Receipt),
    Synced(Status),
}
impl Session {
    pub fn new(actor: Passenger) -> Self {
        Self {
            actor,
            status: Status::default(),
            in_flight: None,
        }
    }
    pub fn reduce(&mut self, action: Action) -> Option<Command> {
        self.in_flight = match action {
            Action::Synced(status) => {
                self.status = status;
                None
            }
            Action::Received(r) => {
                self.status = r.status;
                None
            }
            Action::Select(until) if self.in_flight.is_none() && self.status.hold.is_none() => {
                Some(Command::Hold { until })
            }
            Action::Pay if self.in_flight.is_none() && self.status.hold == Some(Hold::Held) => {
                Some(Command::Checkout)
            }
            Action::Select(_) | Action::Pay => return None,
        };
        self.in_flight
    }
}

pub mod booking;
