//! Portable Seat 12A session. The transport and persistence adapters live outside Rust.
use serde::{Deserialize, Serialize};

macro_rules! contract {
    ($($name:ident { $($variant:ident),+ $(,)? }),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { $($variant),+ }
    )+};
}

// scripts/contract.py reads this declaration and the wire structs below.
contract! {
    Stage { Browsing, Selected, Pending, Unknown, Confirmed, Offline, Expired, Declined, Stale, Conflict, Unsupported, Reauthenticate },
    Intent { Select, Buy, Lost, Resume, Background, SignIn, LocalLoss, Offline },
    Operation { Purchase, Query, Recover },
    ResultCode { Confirmed, Missing, Expired, Declined, Stale, Conflict },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u8,
    pub operation: Operation,
    pub id: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: u8,
    pub id: String,
    pub result: ResultCode,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub snapshot: String,
    pub stage: Stage,
    pub draft: String,
    pub effect: Option<Request>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabResult {
    pub server: String,
    pub reply: Reply,
}

/// A single synthetic offer and account. IDs exceed JavaScript's exact integer range.
pub const PURCHASE_ID: &str = "9007199254740993";
pub const RECOVERY_ID: &str = "9007199254740994";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    version: u8,
    intent: Intent,
    draft: Option<String>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    User(Action),
    Response(Reply),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    revision: String,
    stage: Stage,
    draft: String,
    offline: bool,
    ledger: Option<Request>,
    confirmed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    version: u8,
    seat: String,
}
impl Snapshot {
    fn new(stage: Stage) -> Self {
        Self {
            version: 2,
            revision: "0".into(),
            stage,
            draft: String::new(),
            offline: false,
            ledger: None,
            confirmed: false,
        }
    }
    fn read(data: &str) -> Option<Self> {
        if data.is_empty() {
            return Some(Self::new(Stage::Browsing));
        }
        if let Ok(v) = serde_json::from_str::<Legacy>(data) {
            if v.version != 1 || v.seat != "12A" {
                return None;
            }
            return Some(Self {
                draft: v.seat,
                ..Self::new(Stage::Selected)
            });
        }
        let state: Self = serde_json::from_str(data).ok()?;
        if state.version != 2 || !state.valid() {
            return None;
        }
        Some(state)
    }
    fn valid(&self) -> bool {
        use Stage::*;
        let draft = self.draft.as_str();
        let operation = match &self.ledger {
            Some(r)
                if r.version == 1
                    && (if r.operation == Operation::Recover {
                        RECOVERY_ID
                    } else {
                        PURCHASE_ID
                    }) == r.id =>
            {
                Some(r.operation)
            }
            Some(_) => return false,
            None => None,
        };
        if self.confirmed && self.stage != Confirmed && operation != Some(Operation::Query) {
            return false;
        }
        match self.stage {
            Browsing | Reauthenticate | Unsupported | Expired | Declined | Stale | Conflict => {
                draft.is_empty() && operation.is_none()
            }
            Selected => draft == "12A" && operation.is_none(),
            Pending | Unknown => match operation {
                Some(Operation::Recover) => draft.is_empty(),
                Some(Operation::Query | Operation::Purchase) => draft == "12A",
                None => false,
            },
            Confirmed => self.confirmed && draft == "12A" && operation.is_none(),
            Offline => false, // Connectivity is an overlay, never a replacement for the ledger.
        }
    }
    fn issue(&mut self, operation: Operation) -> Option<Request> {
        let id = if operation == Operation::Recover {
            RECOVERY_ID
        } else {
            PURCHASE_ID
        };
        let request = Request {
            version: 1,
            id: id.into(),
            operation,
        };
        self.ledger = Some(request.clone());
        self.stage = Stage::Pending;
        self.offline = false;
        Some(request)
    }
    fn user(&mut self, a: Action) -> Option<Request> {
        use Intent::*;
        use Stage::{Browsing, Pending, Reauthenticate, Selected, Unknown};
        let selectable = matches!(
            self.stage,
            Browsing | Selected | Stage::Expired | Stage::Declined | Stage::Stale | Stage::Conflict
        );
        match a.intent {
            LocalLoss => *self = Self::new(Reauthenticate),
            SignIn if self.stage == Reauthenticate => return self.issue(Operation::Recover),
            Select if selectable && !self.offline => {
                self.stage = Selected;
                self.draft = a.draft.unwrap_or_else(|| "12A".into())
            }
            Buy if self.stage == Selected && !self.offline => {
                return self.issue(Operation::Purchase);
            }
            Lost if self.stage == Pending => self.stage = Unknown,
            Resume => {
                self.offline = false;
                if matches!(self.stage, Pending | Unknown | Stage::Confirmed) {
                    let recover = self
                        .ledger
                        .as_ref()
                        .is_some_and(|r| r.operation == Operation::Recover);
                    return self.issue(if recover {
                        Operation::Recover
                    } else {
                        Operation::Query
                    });
                }
            }
            Offline if !matches!(self.stage, Stage::Unsupported | Reauthenticate) => {
                self.offline = true
            }
            Background | Offline | SignIn | Select | Buy | Lost => {} // Inapplicable UI actions are idempotent no-ops.
        }
        None
    }
    fn receive(&mut self, reply: Reply) -> Option<Request> {
        let request = self.ledger.as_ref()?;
        if reply.id != request.id {
            return None;
        }
        let op = request.operation;
        self.offline = false;
        if self.confirmed && reply.result != ResultCode::Confirmed {
            // A contradictory read must never authorize a second purchase.
            self.stage = Stage::Unknown;
            return None;
        }
        if reply.result == ResultCode::Missing {
            match op {
                Operation::Query => return self.issue(Operation::Purchase),
                Operation::Recover => self.stage = Stage::Browsing,
                Operation::Purchase => {
                    self.stage = Stage::Unknown;
                    return None;
                }
            }
        } else {
            self.stage = match reply.result {
                ResultCode::Confirmed => Stage::Confirmed,
                ResultCode::Declined => Stage::Declined,
                ResultCode::Expired => Stage::Expired,
                ResultCode::Stale => Stage::Stale,
                ResultCode::Conflict => Stage::Conflict,
                ResultCode::Missing => unreachable!(),
            }
        }
        self.confirmed = self.stage == Stage::Confirmed;
        self.ledger = None;
        self.draft = if self.stage == Stage::Confirmed {
            "12A".into()
        } else {
            String::new()
        };
        None
    }
    fn screen(self, effect: Option<Request>) -> Screen {
        Screen {
            snapshot: serde_json::to_string(&self).unwrap(),
            stage: if self.offline {
                Stage::Offline
            } else {
                self.stage
            },
            draft: self.draft,
            effect,
        }
    }
}
pub fn transition(snapshot: &str, action: &str) -> Screen {
    let unsupported = || Snapshot::new(Stage::Unsupported).screen(None);
    let Ok(action) = serde_json::from_str::<Input>(action) else {
        return unsupported();
    };
    let mut state = Snapshot::read(snapshot).unwrap_or_else(|| Snapshot::new(Stage::Unsupported));
    let Some(revision) = state
        .revision
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_add(1))
    else {
        return unsupported();
    };
    let effect = match action {
        Input::User(a)
            if a.version == 1
                && a.draft
                    .as_ref()
                    .is_none_or(|s| a.intent == Intent::Select && s == "12A") =>
        {
            state.user(a)
        }
        Input::Response(r)
            if r.version == 1
                && r.id
                    .parse::<u64>()
                    .is_ok_and(|id| id > 0 && id.to_string() == r.id) =>
        {
            state.receive(r)
        }
        Input::User(_) | Input::Response(_) => return unsupported(),
    };
    state.revision = revision.to_string();
    state.screen(effect)
}
