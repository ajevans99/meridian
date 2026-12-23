//! Itinerary authority. The booking is the allocation, so a swap has one commit point.
pub use meridian_domain::{Effect, Hold, Order, Passenger, Status, Tick};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

pub type Id = u64;
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Resource {
    pub operation: u32,
    pub day: u32,
    pub cabin: u8,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub version: u32,
    pub seats: Set<String>,
    pub limit: u16,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    pub from: String,
    pub to: String,
    pub layout: Layout,
    pub stopped: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub leg: Resource,
    pub layout: u32,
    pub claims: Vec<(Passenger, String)>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trip {
    pub from: String,
    pub to: String,
    pub party: Set<Passenger>,
    pub legs: Vec<Segment>,
    pub price_version: u32,
    pub cents: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ActionId(pub Id, pub Effect);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Success(u64),
    Failure,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Reserve(Trip, Tick),
    Release(Id),
    Checkout(Id),
    Timer,
    Report(ActionId, Outcome),
    Reprice {
        path: Vec<Resource>,
        version: u32,
        unit_cents: u64,
    },
    Change(Resource, Option<Layout>),
    Rebook(Id, Trip),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub key: Id,
    pub at: Tick,
    pub input: Input,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reject {
    KeyConflict,
    Stale,
    Journey,
    PriceChanged,
    InvalidSeat,
    SeatTaken,
    Short(Resource),
    Stopped,
    InvalidState,
    UnexpectedReport,
    Conflict,
}
pub type Decision = Result<Option<Status>, Reject>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booking {
    pub trip: Trip,
    pub until: Tick,
    pub status: Status,
    pub review_since: Option<Tick>,
    pub payment: Option<u64>,
}
impl Booking {
    pub fn live(&self) -> bool {
        matches!(
            self.status.hold,
            Some(Hold::Held | Hold::Authorizing | Hold::Consumed)
        ) && self.status.order != Some(Order::Cancelled)
    }
    fn expire(&mut self, now: Tick) {
        if now >= self.until && matches!(self.status.hold, Some(Hold::Held | Hold::Authorizing)) {
            self.status.hold = Some(Hold::Expired);
            self.status.order = self.status.order.map(|_| Order::Cancelled);
            // Keep an outstanding authorization discoverable for reconciliation.
        }
    }
}
fn lapses(b: &Booking) -> bool {
    matches!(b.status.hold, Some(Hold::Held | Hold::Authorizing))
}
/// Where a booking appears in the derived index: its expiry if a hold can
/// still lapse, every leg it claims while live, its outstanding effect and
/// whether it awaits payment review or holds a capture reference.
#[derive(Debug, PartialEq, Eq)]
struct Footprint {
    until: Option<Tick>,
    legs: Vec<Resource>,
    pending: Option<Effect>,
    review: bool,
    paid: bool,
}
fn footprint(b: &Booking) -> Footprint {
    Footprint {
        until: lapses(b).then_some(b.until),
        legs: match b.live() {
            true => b.trip.legs.iter().map(|s| s.leg).collect(),
            false => vec![],
        },
        pending: b.status.pending,
        review: b.review_since.is_some(),
        paid: b.payment.is_some(),
    }
}
/// The booking an input can change. Other inputs leave every footprint as is.
fn subject(key: Id, input: &Input) -> Option<Id> {
    match input {
        Input::Reserve(..) => Some(key),
        Input::Release(id) | Input::Checkout(id) | Input::Rebook(id, _) => Some(*id),
        Input::Report(action, _) => Some(action.0),
        Input::Timer | Input::Reprice { .. } | Input::Change(..) => None,
    }
}
/// Expiry queue, live claims by leg, outstanding effects, payment reviews and
/// confirmations. Derived from bookings, never journaled.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Index {
    expiry: Set<(Tick, Id)>,
    live: Map<Resource, Set<Id>>,
    pending: Set<ActionId>,
    review: Set<Id>,
    paid: Set<Id>,
}
impl Index {
    fn build(bookings: &Map<Id, Booking>) -> Self {
        let mut index = Self::default();
        for (&id, b) in bookings {
            index.add(id, &footprint(b))
        }
        index
    }
    fn add(&mut self, id: Id, f: &Footprint) {
        if let Some(until) = f.until {
            self.expiry.insert((until, id));
        }
        for r in &f.legs {
            self.live.entry(*r).or_default().insert(id);
        }
        if let Some(effect) = f.pending {
            self.pending.insert(ActionId(id, effect));
        }
        if f.review {
            self.review.insert(id);
        }
        if f.paid {
            self.paid.insert(id);
        }
    }
    fn remove(&mut self, id: Id, f: &Footprint) {
        if let Some(until) = f.until {
            self.expiry.remove(&(until, id));
        }
        for r in &f.legs {
            if let Some(ids) = self.live.get_mut(r) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.live.remove(r);
                }
            }
        }
        if let Some(effect) = f.pending {
            self.pending.remove(&ActionId(id, effect));
        }
        self.review.remove(&id);
        self.paid.remove(&id);
    }
}
#[derive(Debug, Default, Clone)]
pub struct Writer {
    now: Tick,
    legs: Map<Resource, Leg>,
    fares: Map<Vec<Resource>, (u32, u64)>,
    bookings: Map<Id, Booking>,
    receipts: Map<Id, (Input, Decision)>,
    terminal: Map<ActionId, Outcome>,
    conflicts: Set<ActionId>,
    index: Option<Index>,
}
/// Equal authority state. The optional index is derived and ignored.
impl PartialEq for Writer {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            now,
            legs,
            fares,
            bookings,
            receipts,
            terminal,
            conflicts,
            index: _,
        } = self;
        *now == other.now
            && *legs == other.legs
            && *fares == other.fares
            && *bookings == other.bookings
            && *receipts == other.receipts
            && *terminal == other.terminal
            && *conflicts == other.conflicts
    }
}
impl Eq for Writer {}
impl Writer {
    /// The catalogue lists allowed journeys and the price per traveler.
    pub fn new(legs: Map<Resource, Leg>, fares: Map<Vec<Resource>, (u32, u64)>) -> Self {
        assert!(
            legs.values()
                .all(|l| usize::from(l.layout.limit) <= l.layout.seats.len())
        );
        Self {
            legs,
            fares,
            ..Self::default()
        }
    }
    /// Shadow candidate from decision 0009: replace the expiry and claim scans
    /// with an index rebuilt from the current bookings. Decisions are unchanged.
    pub fn with_index(mut self) -> Self {
        self.index = Some(Index::build(&self.bookings));
        self
    }
    pub fn indexed(&self) -> bool {
        self.index.is_some()
    }
    /// True unless an enabled index differs from a rebuild from bookings.
    pub fn index_consistent(&self) -> bool {
        self.index
            .as_ref()
            .is_none_or(|index| *index == Index::build(&self.bookings))
    }
    pub fn now(&self) -> Tick {
        self.now
    }
    /// Bookings in ID order, visiting only `pick` when indexed.
    fn select<'a>(
        &'a self,
        pick: impl FnOnce(&'a Index) -> &'a Set<Id>,
    ) -> impl Iterator<Item = (Id, &'a Booking)> + 'a {
        let scan = self.index.is_none().then(|| self.bookings.iter());
        let indexed = self
            .index
            .as_ref()
            .map(|index| pick(index).iter().map(|id| (id, &self.bookings[id])));
        scan.into_iter()
            .flatten()
            .chain(indexed.into_iter().flatten())
            .map(|(&id, b)| (id, b))
    }
    /// One logical confirmation per order. A consumer deduplicates by order ID.
    pub fn confirmations(&self) -> impl Iterator<Item = (Id, u64)> + '_ {
        self.select(|index| &index.paid)
            .filter_map(|(id, b)| b.payment.map(|reference| (id, reference)))
    }
    pub fn bookings(&self) -> &Map<Id, Booking> {
        &self.bookings
    }
    pub fn leg(&self, r: Resource) -> &Leg {
        &self.legs[&r]
    }
    pub fn conflicts(&self) -> &Set<ActionId> {
        &self.conflicts
    }
    pub fn pending(&self) -> impl Iterator<Item = ActionId> + '_ {
        let scan = self.index.is_none().then(|| {
            self.bookings
                .iter()
                .filter_map(|(&id, b)| b.status.pending.map(|e| ActionId(id, e)))
        });
        let indexed = self
            .index
            .as_ref()
            .map(|index| index.pending.iter().copied());
        scan.into_iter()
            .flatten()
            .chain(indexed.into_iter().flatten())
    }
    /// The earliest time a held or authorizing booking lapses.
    pub fn next_expiry(&self) -> Option<Tick> {
        match &self.index {
            Some(index) => index.expiry.first().map(|&(until, _)| until),
            None => self
                .bookings
                .values()
                .filter(|b| lapses(b))
                .map(|b| b.until)
                .min(),
        }
    }
    /// Seats on the current layout that no live booking claims.
    pub fn open_seats(&self, r: Resource) -> Set<String> {
        let mut seats = self.leg(r).layout.seats.clone();
        for (_, _, segment) in self.claims(r, None) {
            for (_, seat) in &segment.claims {
                seats.remove(seat);
            }
        }
        seats
    }
    pub fn alerts(&self, max_age: u64, max_cents: u64) -> (Vec<Id>, bool) {
        let mut ids = vec![];
        let mut exposure = 0u128;
        for (id, b) in self.select(|index| &index.review) {
            if let Some(t) = b.review_since {
                if self.now.0 - t.0 >= max_age {
                    ids.push(id)
                }
                exposure += u128::from(b.trip.cents);
            }
        }
        (ids, exposure > u128::from(max_cents))
    }
    fn claims(
        &self,
        r: Resource,
        exclude: Option<Id>,
    ) -> impl Iterator<Item = (Id, &Booking, &Segment)> {
        let scan = self.index.is_none().then(|| self.bookings.iter());
        let indexed = self
            .index
            .as_ref()
            .and_then(|index| index.live.get(&r))
            .into_iter()
            .flatten()
            .map(|id| (id, &self.bookings[id]));
        scan.into_iter()
            .flatten()
            .chain(indexed)
            .filter(move |(id, b)| Some(**id) != exclude && b.live())
            .filter_map(move |(&id, b)| b.trip.legs.iter().find(|s| s.leg == r).map(|s| (id, b, s)))
    }
    pub fn used(&self, r: Resource) -> usize {
        self.claims(r, None)
            .map(|(_, b, _)| b.trip.party.len())
            .sum()
    }
    pub fn deficit(&self, r: Resource) -> usize {
        self.used(r).saturating_sub(self.leg(r).layout.limit.into())
    }
    pub fn displaced(&self, r: Resource) -> Vec<(Id, Passenger)> {
        if !self.leg(r).stopped {
            return vec![];
        }
        self.claims(r, None)
            .flat_map(|(id, b, _)| b.trip.party.iter().map(move |p| (id, *p)))
            .collect()
    }
    fn validate(&self, t: &Trip, replacing: Option<Id>) -> Result<(), Reject> {
        use Reject::*;
        let path: Vec<_> = t.legs.iter().map(|s| s.leg).collect();
        let &(version, unit) = self.fares.get(&path).ok_or(Journey)?;
        if path.is_empty() || t.party.is_empty() || path.windows(2).any(|p| p[0].day > p[1].day) {
            return Err(Journey);
        }
        if version != t.price_version || unit.checked_mul(t.party.len() as u64) != Some(t.cents) {
            return Err(PriceChanged);
        }
        let mut last = &t.from;
        let mut seen = Set::new();
        for s in &t.legs {
            let r = s.leg;
            let l = self.legs.get(&r).ok_or(Journey)?;
            if last != &l.from || !seen.insert((r.operation, r.day)) {
                return Err(Journey);
            }
            last = &l.to;
            if l.stopped {
                return Err(Stopped);
            }
            if s.layout != l.layout.version {
                return Err(InvalidSeat);
            }
            let mut people = Set::new();
            let mut seats = Set::new();
            for (p, seat) in &s.claims {
                if !t.party.contains(p)
                    || !people.insert(p)
                    || !seats.insert(seat)
                    || !l.layout.seats.contains(seat)
                {
                    return Err(InvalidSeat);
                }
            }
            let mut count = t.party.len();
            for (_, other, seg) in self.claims(r, replacing) {
                count += other.trip.party.len();
                if seg.claims.iter().any(|(_, seat)| seats.contains(seat)) {
                    return Err(SeatTaken);
                }
            }
            if count > usize::from(l.layout.limit) {
                return Err(Short(r));
            }
        }
        if last != &t.to {
            return Err(Journey);
        }
        Ok(())
    }
    pub fn apply(&mut self, event: Event) -> Decision {
        let Event { key, at, input } = event;
        if let Some((old, result)) = self.receipts.get(&key) {
            return if old == &input {
                *result
            } else {
                Err(Reject::KeyConflict)
            };
        }
        let result = if at < self.now {
            Err(Reject::Stale)
        } else {
            self.now = at;
            match self.index.as_mut() {
                None => {
                    for b in self.bookings.values_mut() {
                        b.expire(at)
                    }
                }
                Some(index) => {
                    while let Some(&(until, id)) = index.expiry.first() {
                        if until > at {
                            break;
                        }
                        let b = self.bookings.get_mut(&id).expect("indexed booking");
                        let before = footprint(b);
                        b.expire(at);
                        let after = footprint(b);
                        assert!(after.until.is_none(), "a due hold lapses");
                        index.remove(id, &before);
                        index.add(id, &after);
                    }
                }
            }
            let id = self.index.as_ref().and_then(|_| subject(key, &input));
            let before = id.and_then(|id| self.bookings.get(&id)).map(footprint);
            let result = self.transition(key, &input);
            if let (Some(id), Some(index)) = (id, self.index.as_mut()) {
                let after = self.bookings.get(&id).map(footprint);
                if before != after {
                    if let Some(f) = &before {
                        index.remove(id, f)
                    }
                    if let Some(f) = &after {
                        index.add(id, f)
                    }
                }
            }
            result
        };
        self.receipts.insert(key, (input, result));
        result
    }
    fn transition(&mut self, key: Id, input: &Input) -> Decision {
        use Input::*;
        use Reject::*;
        match input {
            Timer => Ok(None),
            Reprice {
                path,
                version,
                unit_cents,
            } => {
                let fare = self.fares.get_mut(path).ok_or(Journey)?;
                if *version <= fare.0 {
                    return Err(InvalidState);
                }
                *fare = (*version, *unit_cents);
                Ok(None)
            }
            Reserve(t, until) => {
                if *until <= self.now {
                    return Err(InvalidState);
                }
                self.validate(t, None)?;
                let status = Status {
                    hold: Some(Hold::Held),
                    ..Status::default()
                };
                self.bookings.insert(
                    key,
                    Booking {
                        trip: t.clone(),
                        until: *until,
                        status,
                        review_since: None,
                        payment: None,
                    },
                );
                Ok(Some(status))
            }
            Release(id) | Checkout(id) => {
                let b = self.bookings.get_mut(id).ok_or(InvalidState)?;
                if b.status.hold != Some(Hold::Held) {
                    return Err(InvalidState);
                }
                b.status = if matches!(input, Release(_)) {
                    Status {
                        hold: Some(Hold::Released),
                        ..Status::default()
                    }
                } else {
                    Status {
                        hold: Some(Hold::Authorizing),
                        order: Some(Order::PendingAuth),
                        pending: Some(Effect::Authorize),
                    }
                };
                Ok(Some(b.status))
            }
            Rebook(id, t) => {
                let old = self.bookings.get(id).ok_or(InvalidState)?;
                if old.status.order != Some(Order::Confirmed)
                    || old.trip.party != t.party
                    || old.trip.from != t.from
                    || old.trip.to != t.to
                    || old.trip.cents != t.cents
                {
                    return Err(InvalidState);
                }
                self.validate(t, Some(*id))?;
                let b = self.bookings.get_mut(id).unwrap();
                b.trip = t.clone();
                Ok(Some(b.status))
            }
            Change(r, new) => {
                let l = self.legs.get_mut(r).ok_or(Journey)?;
                if let Some(map) = new {
                    if map.version <= l.layout.version
                        || usize::from(map.limit) > map.seats.len()
                        || l.layout.limit == 0
                    {
                        return Err(InvalidState);
                    }
                    l.layout = map.clone();
                } else {
                    l.layout.limit = 0;
                    l.layout.seats.clear()
                }
                l.stopped = true;
                match &self.index {
                    None => {
                        for b in self.bookings.values_mut().filter(|b| b.live()) {
                            for seg in b.trip.legs.iter_mut().filter(|s| s.leg == *r) {
                                seg.claims.clear()
                            }
                        }
                    }
                    Some(index) => {
                        for id in index.live.get(r).into_iter().flatten() {
                            let b = self.bookings.get_mut(id).expect("indexed booking");
                            for seg in b.trip.legs.iter_mut().filter(|s| s.leg == *r) {
                                seg.claims.clear()
                            }
                        }
                    }
                }
                Ok(None)
            }
            Report(action, outcome) => self.report(*action, *outcome),
        }
    }
    fn report(&mut self, a: ActionId, out: Outcome) -> Decision {
        use Effect::*;
        use Outcome::*;
        let b = self
            .bookings
            .get_mut(&a.0)
            .ok_or(Reject::UnexpectedReport)?;
        if let Some(old) = self.terminal.get(&a) {
            if out != Unknown && *old != out {
                self.conflicts.insert(a);
                return Err(Reject::Conflict);
            }
            return Ok(Some(b.status));
        }
        let s = &mut b.status;
        if s.pending != Some(a.1) {
            return Err(Reject::UnexpectedReport);
        }
        if out == Unknown || (a.1 == Void && out == Failure) {
            b.review_since.get_or_insert(self.now);
            if s.order != Some(Order::Cancelled) {
                s.order = Some(Order::PaymentReview)
            }
            return Ok(Some(*s));
        }
        self.terminal.insert(a, out);
        b.review_since = None;
        s.pending = None;
        match a.1 {
            Authorize if s.hold == Some(Hold::Expired) => {
                if matches!(out, Success(_)) {
                    s.pending = Some(Void)
                }
            }
            Authorize => {
                if out == Failure {
                    s.hold = Some(Hold::Released);
                    s.order = Some(Order::Cancelled)
                } else {
                    s.hold = Some(Hold::Consumed);
                    s.order = Some(Order::PendingCapture);
                    s.pending = Some(Capture)
                }
            }
            Capture => {
                if let Success(reference) = out {
                    b.payment = Some(reference);
                    s.order = Some(Order::Confirmed)
                } else {
                    s.order = Some(Order::Cancelled);
                    s.pending = Some(Void)
                }
            }
            Void => {}
        }
        Ok(Some(*s))
    }
}
