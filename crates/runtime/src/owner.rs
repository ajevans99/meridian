//! The only mutation owner. Caller IDs, outcomes and outbox intents follow one log.
use crate::{
    Args,
    feed::Feed,
    protocol::*,
    store::{self, Store},
    telemetry::Telemetry,
};
use anyhow::{Context, Result, ensure};
use meridian_airline::booking::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc::SyncSender,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot};

pub enum Request {
    Submit(Command),
    Lookup(String),
    Booking(u64),
    Wake,
    Callback(ActionId, Outcome),
}
pub struct Message {
    pub caller: u32,
    pub trace: u64,
    pub queued: Instant,
    pub request: Request,
    pub reply: Option<oneshot::Sender<Reply>>,
}
impl Message {
    pub fn internal(trace: u64, request: Request) -> Self {
        Self {
            caller: 0,
            trace,
            queued: Instant::now(),
            request,
            reply: None,
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Entry {
    version: u8,
    trace: u64,
    event: Event,
    origin: Option<(u32, Command)>,
}
type Identity = (u32, String);
struct Owner {
    writer: Writer,
    revision: u64,
    store: Store,
    feed: Feed,
    tele: Telemetry,
    history: BTreeMap<Identity, (Command, Reply)>,
    cache: BTreeMap<Identity, (u64, Reply)>,
    traces: BTreeMap<u64, u64>,
    sent: BTreeSet<ActionId>,
    effects: SyncSender<(ActionId, u64)>,
    projected: BTreeMap<String, Vec<String>>,
    args: Args,
}
impl Owner {
    fn now(&self) -> u64 {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.writer.now().0.max(ms + self.args.test_advance_ms)
    }
    fn apply(&mut self, e: Entry) -> Result<Option<Reply>> {
        ensure!(
            e.version == 2 && e.event.key == self.revision + 1,
            "incompatible log"
        );
        self.revision = e.event.key;
        let at = e.event.at.0;
        let result = self.writer.apply(e.event);
        let Some((caller, cmd)) = e.origin else {
            ensure!(result.is_ok(), "invalid internal transition");
            return Ok(None);
        };
        let id = cmd.id().to_owned();
        let reply = match result {
            Ok(_) => {
                let b = cmd.target().unwrap_or(self.revision);
                self.traces.insert(b, e.trace);
                let mut v = view(b, &self.writer.bookings()[&b], at, self.revision);
                v["id"] = json!(id);
                v["outcome"] = json!("accepted");
                (200, v)
            }
            Err(reason) => (
                422,
                json!({"version":2,"id":id,"outcome":"rejected","reason":format!("{reason:?}"),"at":at,"revision":self.revision}),
            ),
        };
        self.cache
            .insert((caller, id.clone()), (at + 86_400_000, reply.clone()));
        self.history.insert((caller, id), (cmd, reply.clone()));
        Ok(Some(reply))
    }
    fn commit(
        &mut self,
        trace: u64,
        input: Input,
        origin: Option<(u32, Command)>,
        at: u64,
    ) -> Result<Option<Reply>> {
        let event = Event {
            key: self.revision + 1,
            at: Tick(at),
            input,
        };
        let e = Entry {
            version: 2,
            event,
            trace,
            origin,
        };
        let t = Instant::now();
        self.store.commit(e.event.key, &e)?;
        self.tele.span(trace, "commit", t.elapsed());
        if e.origin
            .as_ref()
            .is_some_and(|(_, cmd)| Some(cmd.kind()) == self.args.crash_after.as_deref())
        {
            std::process::exit(86)
        }
        let t = Instant::now();
        let reply = self.apply(e)?;
        self.tele.span(trace, "apply", t.elapsed());
        self.project();
        Ok(reply)
    }
    fn project(&mut self) {
        for key in KEYS {
            let leg = resource(key);
            let mut seats = self.writer.leg(leg).layout.seats.clone();
            for b in self.writer.bookings().values().filter(|b| b.live()) {
                for s in b.trip.legs.iter().filter(|s| s.leg == leg) {
                    for (_, seat) in &s.claims {
                        seats.remove(seat);
                    }
                }
            }
            let seats = Vec::from_iter(seats);
            if self.projected.get(key) != Some(&seats) {
                self.feed.publish(key, seats.clone(), self.revision);
                self.projected.insert(key.to_owned(), seats);
            }
        }
    }
    fn owns(&self, caller: u32, b: u64) -> bool {
        self.writer
            .bookings()
            .get(&b)
            .is_some_and(|x| x.trip.party.contains(&Passenger(caller)))
    }
    fn expire(&mut self, now: u64, trace: u64) -> Result<()> {
        if self.writer.bookings().values().any(|b| {
            b.until.0 <= now && matches!(b.status.hold, Some(Hold::Held | Hold::Authorizing))
        }) {
            self.commit(trace, Input::Timer, None, now)?;
        }
        self.cache.retain(|_, (end, _)| *end > now);
        Ok(())
    }
    fn handle(&mut self, caller: u32, trace: u64, r: Request) -> Result<Reply> {
        let now = self.now();
        self.expire(now, trace)?;
        let started = Instant::now();
        Ok(match r {
            Request::Submit(cmd) => {
                let k = (caller, cmd.id().to_owned());
                if let Some((prior, decision)) = self.history.get(&k) {
                    if prior != &cmd {
                        return Ok(error(409, "conflict"));
                    }
                    if let Some((_, reply)) = self.cache.get(&k) {
                        self.tele.span(trace, "replay", started.elapsed());
                        return Ok(reply.clone());
                    }
                    self.tele.span(trace, "lookup", started.elapsed());
                    return Ok(decision.clone());
                }
                if cmd.target().is_some_and(|id| !self.owns(caller, id)) {
                    return Ok(missing());
                }
                self.commit(trace, cmd.input(now, caller), Some((caller, cmd)), now)?
                    .context("missing command decision")?
            }
            Request::Lookup(id) => {
                self.tele.span(trace, "lookup", started.elapsed());
                self.history
                    .get(&(caller, id))
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(missing)
            }
            Request::Booking(id) if self.owns(caller, id) => (
                200,
                view(id, &self.writer.bookings()[&id], now, self.revision),
            ),
            Request::Booking(_) => missing(),
            Request::Wake => (200, json!(null)),
            Request::Callback(action, result) => {
                self.sent.remove(&action);
                self.commit(trace, Input::Report(action, result), None, now)?;
                self.tele.span(trace, "reconciliation", started.elapsed());
                (200, json!(null))
            }
        })
    }
    fn dispatch(&mut self) {
        let mut count = 0;
        let mut exposure = 0;
        for action in self.writer.pending() {
            count += 1;
            exposure += self.writer.bookings()[&action.0].trip.cents;
            let trace = self.traces[&action.0];
            let t = Instant::now();
            if !self.sent.contains(&action) && self.effects.try_send((action, trace)).is_ok() {
                self.sent.insert(action);
                self.tele.span(trace, "outbox", t.elapsed());
            }
        }
        self.tele.gauge("pending_effects", count);
        self.tele.gauge("exposure_cents", exposure);
    }
}
pub fn start(args: Args, feed: Feed, tele: Telemetry) -> Result<mpsc::Sender<Message>> {
    let store = Store::open(&args.data)?;
    let (tx, mut rx) = mpsc::channel::<Message>(args.capacity);
    let (effects, jobs) = std::sync::mpsc::sync_channel::<(ActionId, u64)>(8);
    let mut owner = Owner {
        writer: catalogue(),
        revision: 0,
        store,
        feed,
        tele: tele.clone(),
        history: BTreeMap::new(),
        cache: BTreeMap::new(),
        traces: BTreeMap::new(),
        sent: BTreeSet::new(),
        effects,
        projected: BTreeMap::new(),
        args: args.clone(),
    };
    for entry in owner.store.load()? {
        owner.apply(entry)?;
    }
    owner.expire(owner.now(), 0)?;
    owner.project();
    owner.dispatch();
    let callbacks = tx.clone();
    std::thread::spawn(move || {
        for (id, trace) in jobs {
            let t = Instant::now();
            let result = match store::fake(&args.data, id) {
                Ok(n) => Outcome::Success(n),
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(500));
                    Outcome::Unknown
                }
            };
            tele.span(trace, "provider", t.elapsed());
            if args.crash_after.as_deref() == Some("provider") {
                std::process::exit(87)
            }
            for _ in 0..=usize::from(args.duplicate_callbacks) {
                if callbacks
                    .blocking_send(Message::internal(trace, Request::Callback(id, result)))
                    .is_err()
                {
                    return;
                }
            }
        }
    });
    std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            owner.tele.gauge("queue_depth", rx.len() as u64);
            if msg.reply.is_some() {
                owner.tele.span(msg.trace, "queue", msg.queued.elapsed());
                std::thread::sleep(Duration::from_millis(owner.args.test_delay_ms));
            }
            let Ok(reply) = owner.handle(msg.caller, msg.trace, msg.request) else {
                eprintln!("authority stopped on journal error");
                std::process::exit(74)
            };
            if let Some(sender) = msg.reply {
                if reply.0 == 422 {
                    owner
                        .tele
                        .span(msg.trace, "rejection", msg.queued.elapsed());
                }
                if sender.send(reply).is_err() {
                    owner.tele.span(msg.trace, "unknown", msg.queued.elapsed());
                }
            }
            owner.dispatch();
        }
    });
    Ok(tx)
}
