//! Virtual-time driver for a single-seat competition. No I/O or external dispatch.
pub mod calibration;
pub mod history;
pub mod network;
pub mod week;

/// Policy studies run on isolated synthetic worlds.
pub mod experiment;

use anyhow::{Result, ensure};
use meridian_airline::Airline;
use meridian_core::{Action, Session};
use meridian_domain::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Clone, Serialize, Deserialize)]
pub struct Inputs {
    pub flight: Flight,
    pub t0: String,
    pub time_zone: String,
    pub maya_hold_s: u64,
    pub maya_checkout_s: u64,
    pub leo_attempt_s: u64,
    pub leo_retries: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Flight {
    pub number: String,
    pub seat: String,
    pub initial_capacity: Capacity,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Capacity {
    free: u32,
    held: u32,
    committed: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    pub hold_s: u64,
    pub reply_s: u64,
}
#[derive(Deserialize)]
pub struct Fixture {
    pub schema_version: u8,
    pub scenario_id: String,
    pub inputs: Inputs,
    pub cases: Vec<Case>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trigger {
    Expiry,
    Reply,
    Select,
    Pay,
    Compete,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct World {
    pub inputs: Inputs,
    pub case: Case,
    queue: BTreeSet<(Tick, Trigger)>,
    now: Tick,
    maya: Session,
    leo: Session,
    airline: Airline,
    pub step: usize,
}
pub fn digest(x: &impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(x).expect("serializable world"))
    )
}
impl World {
    pub fn new(i: Inputs, c: Case) -> Result<Self> {
        let a = &i.flight.initial_capacity;
        ensure!(
            (a.free, a.held, a.committed) == (1, 0, 0)
                && !i.flight.seat.is_empty()
                && i.leo_retries == 0,
            "requires one last seat and no retries"
        );
        let expiry = i
            .maya_hold_s
            .checked_add(c.hold_s)
            .ok_or_else(|| anyhow::anyhow!("deadline overflow"))?;
        ensure!(
            i.maya_hold_s < i.maya_checkout_s
                && i.maya_checkout_s < expiry.min(c.reply_s).min(i.leo_attempt_s)
                && i.leo_attempt_s < u64::MAX,
            "invalid scenario timing"
        );
        // Each trigger occurs once. Discriminant order breaks ties deterministically.
        let queue = BTreeSet::from([
            (Tick(i.maya_hold_s), Trigger::Select),
            (Tick(i.maya_checkout_s), Trigger::Pay),
            (Tick(expiry), Trigger::Expiry),
            (Tick(c.reply_s), Trigger::Reply),
            (Tick(i.leo_attempt_s), Trigger::Compete),
        ]);
        Ok(Self {
            inputs: i,
            case: c,
            queue,
            now: Tick(0),
            maya: Session::new(Passenger(1)),
            leo: Session::new(Passenger(2)),
            airline: Airline::default(),
            step: 0,
        })
    }
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
    fn send(&mut self, first: bool, cmd: Command, log: &mut Vec<Value>) -> Decision {
        let session = if first { &mut self.maya } else { &mut self.leo };
        let id = session.actor;
        let r = self.airline.apply(id, self.now, cmd);
        log.push(json!({"index":log.len(),"actor":id,"command":cmd,"receipt":r}));
        session.reduce(Action::Received(r));
        r.decision
    }
    fn user(&mut self, first: bool, action: Action, log: &mut Vec<Value>) -> Decision {
        let s = if first { &mut self.maya } else { &mut self.leo };
        let cmd = s.reduce(action).expect("valid session action");
        self.send(first, cmd, log)
    }
    fn owner(&self) -> &'static str {
        match self.airline.owner {
            None => "open",
            Some(_) if !self.airline.committed => "held",
            Some(p) if p == self.maya.actor => "maya",
            _ => "leo",
        }
    }
    fn actor(&self, p: Passenger) -> &'static str {
        if p == self.maya.actor { "maya" } else { "leo" }
    }
    fn projection(&self) -> Value {
        json!({"seat":self.owner(),"maya_hold":self.maya.status.hold,"maya_order":self.maya.status.order,"leo_order":self.leo.status.order})
    }
    pub fn summary(&self) -> Value {
        let mut v = self.projection();
        let ledger = |effect| {
            self.airline
                .ledger
                .iter()
                .filter(|(_, e)| *e == effect)
                .map(|(p, _)| self.actor(*p))
                .collect::<Vec<_>>()
        };
        v["captures"] = json!(ledger(Effect::Capture));
        v["voids"] = json!(ledger(Effect::Void));
        v["capacity"] = json!({"free":u8::from(self.airline.owner.is_none()),"held":u8::from(self.owner()=="held"),"committed":u8::from(self.airline.committed)});
        v
    }
    pub fn advance(&mut self) -> Option<Value> {
        let (time, trigger) = self.queue.pop_first()?;
        self.now = time;
        self.step += 1;
        let mut log = vec![];
        let start = self.airline.ledger.len();
        let (key, why) = match trigger {
            Trigger::Select => {
                self.user(
                    true,
                    Action::Select(Tick(time.0 + self.case.hold_s)),
                    &mut log,
                );
                ("hold", "Maya reserves the last seat.")
            }
            Trigger::Pay => {
                self.user(true, Action::Pay, &mut log);
                ("pay", "Checkout starts without extending the hold.")
            }
            Trigger::Expiry => match self.send(true, Command::Expire, &mut log) {
                Decision::Released => (
                    "expire",
                    "Maya's deadline passes before approval. The seat is free.",
                ),
                _ => ("timer_noop", "The deadline cannot undo a completed sale."),
            },
            Trigger::Reply => match self.send(true, Command::Approved, &mut log) {
                Decision::CaptureRequested => {
                    self.send(true, Command::Captured, &mut log);
                    (
                        "capture",
                        "Maya's approval arrived in time. Payment captured.",
                    )
                }
                Decision::VoidRequested => {
                    self.send(true, Command::Voided, &mut log);
                    (
                        if self.owner() == "leo" {
                            "void_after_leo"
                        } else {
                            "void"
                        },
                        "Maya's approval arrived too late and was voided.",
                    )
                }
                _ => unreachable!("one scheduled bank reply"),
            },
            Trigger::Compete => {
                match self.user(false, Action::Select(Tick(time.0 + 1)), &mut log) {
                    Decision::Granted => {
                        self.user(false, Action::Pay, &mut log);
                        self.send(false, Command::Approved, &mut log);
                        self.send(false, Command::Captured, &mut log);
                        ("leo_books", "Leo buys the available seat immediately.")
                    }
                    _ if self.airline.committed => (
                        "leo_blocked_by_booking",
                        "Leo cannot select an already sold seat.",
                    ),
                    _ => (
                        "leo_blocked_by_hold",
                        "Maya's hold is still active when Leo asks.",
                    ),
                }
            }
        };
        let mut frame = self.projection();
        frame["elapsed_s"] = json!(time);
        frame["outcome"] = json!(key);
        frame["effects"] = json!(
            self.airline.ledger[start..]
                .iter()
                .map(|(p, e)| format!("{e:?}_{}", self.actor(*p)).to_lowercase())
                .collect::<Vec<_>>()
        );
        Some(
            json!({"step":self.step,"trigger":trigger,"frame":frame,"why":why,"decisions":log,"state_digest":digest(self),"queue_depth":self.pending()}),
        )
    }
    pub fn run_until(&mut self, limit: Tick) -> Vec<Value> {
        let mut out = vec![];
        while self.queue.first().is_some_and(|(t, _)| *t <= limit) {
            out.push(self.advance().unwrap())
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world() -> World {
        let fixture: Fixture =
            serde_json::from_str(include_str!("../../../fixtures/seat-12a/scenario.json")).unwrap();
        World::new(
            fixture.inputs,
            Case {
                id: "tie".into(),
                hold_s: 300,
                reply_s: 300,
            },
        )
        .unwrap()
    }
    #[test]
    fn queue_insertion_does_not_control_ties() {
        let mut a = world();
        let mut b = world();
        b.queue = a.queue.iter().rev().copied().collect();
        assert_eq!(a.run_until(Tick(310)), b.run_until(Tick(310)));
        assert_eq!(a.pending(), 0);
    }
    #[test]
    fn restore_between_same_tick_inputs() {
        let mut w = world();
        w.run_until(Tick(299));
        assert_eq!(w.advance().unwrap()["frame"]["outcome"], "expire");
        let mut restored: World = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        assert_eq!(restored.advance().unwrap()["frame"]["outcome"], "void");
        assert_eq!(restored.now, Tick(300));
        assert_eq!(restored.airline.ledger.len(), 1);
    }
}
pub mod connecting;
