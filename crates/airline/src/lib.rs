//! Single-writer seat authority. Each actor has one intent in this scenario.
use meridian_domain::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Airline {
    pub owner: Option<Passenger>,
    pub committed: bool,
    until: Option<Tick>,
    states: BTreeMap<Passenger, Status>,
    pub ledger: Vec<(Passenger, Effect)>,
}
impl Airline {
    pub fn status(&self, p: Passenger) -> Status {
        self.states.get(&p).copied().unwrap_or_default()
    }
    fn expire(&mut self, now: Tick) {
        if !self.committed && self.until.is_some_and(|d| now >= d) {
            let who = self.owner.take().expect("live hold");
            let s = self.states.get_mut(&who).expect("known holder");
            s.hold = Some(Hold::Expired);
            if s.order.is_some() {
                s.order = Some(Order::Cancelled)
            }
            self.until = None;
        }
    }
    pub fn apply(&mut self, p: Passenger, now: Tick, c: Command) -> Receipt {
        use Decision::*;
        let prior = self.status(p);
        self.expire(now);
        let s = self.states.entry(p).or_default();
        let mut emit = None;
        let decision = match c {
            Command::Hold { until } if until > now && s.hold.is_none() => {
                if self.owner.is_some() {
                    Unavailable
                } else {
                    self.owner = Some(p);
                    self.until = Some(until);
                    s.hold = Some(Hold::Held);
                    Granted
                }
            }
            Command::Checkout if s.hold == Some(Hold::Held) => {
                s.hold = Some(Hold::Authorizing);
                s.order = Some(Order::PendingAuth);
                emit = Some(Effect::Authorize);
                Started
            }
            Command::Expire if prior.hold != s.hold => Released,
            Command::Approved if s.pending == Some(Effect::Authorize) => {
                if s.hold == Some(Hold::Expired) {
                    emit = Some(Effect::Void);
                    VoidRequested
                } else {
                    s.hold = Some(Hold::Consumed);
                    s.order = Some(Order::PendingCapture);
                    self.committed = true;
                    self.until = None;
                    emit = Some(Effect::Capture);
                    CaptureRequested
                }
            }
            Command::Captured if s.pending == Some(Effect::Capture) => {
                s.pending = None;
                s.order = Some(Order::Confirmed);
                self.ledger.push((p, Effect::Capture));
                Settled
            }
            Command::Voided if s.pending == Some(Effect::Void) => {
                s.pending = None;
                self.ledger.push((p, Effect::Void));
                Voided
            }
            Command::Hold { .. } | Command::Checkout => Invalid,
            _ => Ignored,
        };
        if emit.is_some() {
            s.pending = emit
        }
        Receipt {
            decision,
            status: *s,
            emit,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_and_delayed_timer() {
        for tick in [9, 10, 11] {
            let mut a = Airline::default();
            let p = Passenger(42);
            a.apply(p, Tick(0), Command::Hold { until: Tick(10) });
            assert_eq!(
                a.apply(p, Tick(1), Command::Checkout).emit,
                Some(Effect::Authorize)
            );
            let r = a.apply(p, Tick(tick), Command::Approved);
            assert_eq!(
                r.status.order,
                Some(if tick < 10 {
                    Order::PendingCapture
                } else {
                    Order::Cancelled
                })
            );
            assert_eq!(a.apply(p, Tick(tick), Command::Approved).emit, None);
            let result = if tick < 10 {
                Command::Captured
            } else {
                Command::Voided
            };
            for _ in 0..2 {
                a.apply(p, Tick(12), result);
            }
            assert_eq!(a.ledger.len(), 1);
            assert_eq!(a.committed, tick < 10);
        }
    }
}
pub mod booking;
