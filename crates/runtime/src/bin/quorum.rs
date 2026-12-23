//! Local durability drill. The driver controls elections and the transport schedule.
//! Three independently restartable storage voters communicate over private pipes.
#[path = "quorum/admission.rs"]
mod admission;
#[path = "quorum/group.rs"]
mod group;
#[path = "quorum/load.rs"]
mod load;
#[path = "quorum/voter.rs"]
mod voter;
use anyhow::{Context, Result, ensure};
use meridian_airline::booking::*;
use meridian_runtime::store::fake;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};
use voter::{Reply, Rpc, Voter};

type Nodes = [Voter; 3];
const ALL: [usize; 3] = [0, 1, 2];
fn nodes(root: &Path) -> Result<Nodes> {
    fs::create_dir(root)?;
    Ok([
        Voter::new(root.join("a"))?,
        Voter::new(root.join("b"))?,
        Voter::new(root.join("c"))?,
    ])
}
fn catalogue() -> Writer {
    let legs = [("SEA", "DTW"), ("DTW", "JFK")].map(|(a, b)| {
        let r = resource(if a == "SEA" { 1 } else { 2 });
        (
            r,
            Leg {
                from: a.into(),
                to: b.into(),
                layout: Layout {
                    version: 1,
                    seats: ["12A".into(), "12B".into()].into(),
                    limit: 2,
                },
                stopped: false,
            },
        )
    });
    Writer::new(
        legs.into(),
        [(vec![resource(1), resource(2)], (1, 26100))].into(),
    )
}
fn resource(operation: u32) -> Resource {
    Resource {
        operation,
        day: 1,
        cabin: 1,
    }
}
fn hold(id: u32, seat: &str) -> Input {
    let p = Passenger(id);
    Input::Reserve(
        Trip {
            from: "SEA".into(),
            to: "JFK".into(),
            party: [p].into(),
            legs: (1..=2)
                .map(|n| Segment {
                    leg: resource(n),
                    layout: 1,
                    claims: vec![(p, seat.to_owned())],
                })
                .collect(),
            price_version: 1,
            cents: 26100,
        },
        Tick(1_000_000),
    )
}
fn replay(log: &[Event]) -> Writer {
    let mut writer = catalogue();
    for e in log {
        let _ = writer.apply(e.clone());
    }
    writer
}
fn votes(nodes: &mut Nodes, links: &[usize], rpc: Rpc) -> Result<usize> {
    let mut responded = [false; 3];
    for &i in links {
        if !responded[i] && matches!(nodes[i].rpc(&rpc)?, Reply::Ok) {
            responded[i] = true;
        }
    }
    Ok(responded.into_iter().filter(|v| *v).count())
}
struct Leader {
    term: u64,
    log: Vec<Event>,
    writer: Writer,
    active: bool,
}
impl Leader {
    // The driver assigns unique increasing ballots. Prepare replies expose the
    // highest accepted ballot and the longest prefix within that ballot.
    fn elect(nodes: &mut Nodes, links: &[usize], term: u64) -> Result<Self> {
        let mut images = Vec::new();
        for &i in links {
            if matches!(nodes[i].rpc(&Rpc::Prepare(term))?, Reply::Ok) {
                images.push(nodes[i].image()?);
            }
        }
        ensure!(images.len() >= 2, "no election quorum");
        let log = images
            .into_iter()
            .max_by_key(|v| (v.accepted, v.log.len()))
            .unwrap()
            .log;
        ensure!(
            votes(nodes, links, Rpc::Install(term, log.clone()))? >= 2,
            "no recovery quorum"
        );
        Ok(Self {
            term,
            writer: replay(&log),
            log,
            active: true,
        })
    }
    fn current(&self, nodes: &mut Nodes, links: &[usize]) -> Result<&Writer> {
        ensure!(
            self.active && votes(nodes, links, Rpc::Barrier(self.term, self.log.len()))? >= 2,
            "no current read quorum"
        );
        Ok(&self.writer)
    }
    fn append(
        &mut self,
        nodes: &mut Nodes,
        links: &[usize],
        inputs: Vec<Input>,
    ) -> Result<Vec<Decision>> {
        self.current(nodes, links)?;
        let mut next = self.log.clone();
        for input in inputs {
            let key = next.len() as u64 + 1;
            next.push(Event {
                key,
                at: Tick(key),
                input,
            });
        }
        // Any uncertain result disables this ballot, even if a reply was lost.
        self.active = false;
        ensure!(
            votes(nodes, links, Rpc::Install(self.term, next.clone()))? >= 2,
            "commit unresolved"
        );
        let decisions = next[self.log.len()..]
            .iter()
            .map(|e| self.writer.apply(e.clone()))
            .collect();
        self.log = next;
        self.active = true;
        Ok(decisions)
    }
    fn one(&mut self, nodes: &mut Nodes, input: Input) -> Result<Decision> {
        Ok(self.append(nodes, &ALL, vec![input])?.remove(0))
    }
    fn effect(&self, nodes: &mut Nodes, root: &Path) -> Result<Input> {
        let id = self
            .current(nodes, &ALL)?
            .pending()
            .next()
            .context("no pending effect")?;
        Ok(Input::Report(id, Outcome::Success(fake(root, id)?)))
    }
}
fn drill(root: &Path) -> Result<Value> {
    let mut voters = nodes(root)?;
    let mut a = Leader::elect(&mut voters, &ALL, 1)?;
    let mut timeline = vec![];
    let started = Instant::now();
    ensure!(a.one(&mut voters, hold(1, "12A"))?.is_ok());
    ensure!(a.one(&mut voters, Input::Checkout(1))?.is_ok());
    let auth = a.effect(&mut voters, root)?;
    ensure!(a.one(&mut voters, auth)?.is_ok());
    let acknowledged = a.log.clone();
    let lost = a.effect(&mut voters, root)?;
    ensure!(matches!(
        lost,
        Input::Report(ActionId(1, Effect::Capture), _)
    ));
    timeline.push(
        json!({"us":started.elapsed().as_micros(),"event":"capture persisted, callback lost"}),
    );
    let fault = Instant::now();
    voters[0].stop()?;
    let mut b = Leader::elect(&mut voters, &[1, 2], 2)?;
    ensure!(b.log.starts_with(&acknowledged));
    let fresh_id = b.log.len() as u64 + 1;
    ensure!(b.one(&mut voters, hold(7, "12B"))?.is_ok());
    let writable = fault.elapsed().as_micros();
    timeline
        .push(json!({"us":started.elapsed().as_micros(),"event":"B committed a new two-leg hold"}));
    let duplicate = b.one(&mut voters, hold(2, "12A"))?;
    ensure!(duplicate == Err(Reject::SeatTaken));
    ensure!(b.one(&mut voters, Input::Release(fresh_id))?.is_ok());
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"B quorum refused duplicate seat on both legs"}));
    let callback = b.effect(&mut voters, root)?;
    ensure!(callback == lost && b.one(&mut voters, callback)?.is_ok());
    let reconciled = fault.elapsed().as_micros();
    ensure!(b.one(&mut voters, lost)?.is_ok());
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"capture reconciled and duplicate callback replayed"}));
    voters[0].restart()?;
    ensure!(a.current(&mut voters, &ALL).is_err());
    ensure!(a.effect(&mut voters, root).is_err());
    ensure!(a.one(&mut voters, hold(3, "12B")).is_err());
    ensure!(votes(&mut voters, &ALL, Rpc::Install(1, a.log.clone()))? < 2);
    let durable = b.log.clone();
    let before = voters[1].image()?;
    ensure!(b.append(&mut voters, &[1], vec![hold(4, "12B")]).is_err());
    ensure!(b.current(&mut voters, &[1]).is_err() && voters[1].image()? == before);
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"old ballot fenced and minority read/write stopped"}));
    let old = voters[0].image()?;
    let proposed = voters[1].image()?;
    voters[0].interrupted_transfer(proposed)?;
    ensure!(voters[0].image()? == old);
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"A exited midway through staging, recovered prior image"}));
    let swap = Instant::now();
    ensure!(votes(&mut voters, &[0], Rpc::Install(2, b.log.clone()))? == 1);
    voters[0].restart()?;
    ensure!(voters[0].image()?.log == b.log);
    let snapshot_us = swap.elapsed().as_micros();
    let snapshot_bytes = fs::metadata(root.join("a/00000000000000000001.record"))?.len();
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"A restored from full prefix and restarted"}));
    // Disk full on two nodes after the read barrier. The sole accepted suffix
    // is deliberately excluded from the next election.
    ensure!(votes(&mut voters, &[0, 2], Rpc::DiskFull(true))? == 2);
    ensure!(b.one(&mut voters, hold(5, "12B")).is_err() && !b.active);
    ensure!(voters[1].image()?.log.len() == durable.len() + 1);
    ensure!(voters[2].image()?.log == durable);
    ensure!(Leader::elect(&mut voters, &ALL, 3).is_err());
    voters[1].stop()?;
    ensure!(votes(&mut voters, &[0, 2], Rpc::DiskFull(false))? == 2);
    let mut c = Leader::elect(&mut voters, &[0, 2], 4)?;
    ensure!(c.log == durable);
    voters[1].restart()?;
    ensure!(votes(&mut voters, &[1], Rpc::Install(4, c.log.clone()))? == 1);
    ensure!(matches!(
        voters[1].rpc(&Rpc::Install(2, durable.clone()))?,
        Reply::Fenced
    ));
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"ENOSPC and interrupted election recovered, minority suffix replaced"}));
    ensure!(c.one(&mut voters, hold(6, "12B"))?.is_ok());
    let final_log = c.log.clone();
    drop(c);
    for node in &mut voters {
        node.restart()?;
        ensure!(node.image()?.log == final_log);
    }
    let restored = Leader::elect(&mut voters, &ALL, 5)?;
    let writer = restored.current(&mut voters, &ALL)?;
    ensure!(restored.log == final_log && restored.log.starts_with(&durable));
    ensure!(
        writer.confirmations().collect::<Vec<_>>() == vec![(1, 1)]
            && writer.pending().next().is_none()
    );
    ensure!(
        writer.bookings().values().filter(|b| b.live()).count() == 2
            && writer.bookings()[&1].status.order == Some(Order::Confirmed)
    );
    for leg in [resource(1), resource(2)] {
        let seats: std::collections::BTreeSet<_> = writer
            .bookings()
            .values()
            .filter(|b| b.live())
            .flat_map(|b| {
                b.trip
                    .legs
                    .iter()
                    .filter(|s| s.leg == leg)
                    .map(|s| s.claims[0].1.clone())
            })
            .collect();
        ensure!(seats.len() == 2 && writer.used(leg) == 2);
    }
    ensure!(
        fs::read_dir(root)?
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with("-Capture.fake"))
            .count()
            == 1
    );
    timeline.push(json!({"us":started.elapsed().as_micros(),"event":"all three restarted, both itineraries and one confirmation recovered"}));
    Ok(
        json!({"timeline":timeline,"acknowledged":final_log.len(),"lost":0,"duplicate_captures":0,"double_claims":0,
        "new_write_us":writable,"reconciled_us":reconciled,"snapshot_restart_us":snapshot_us,"snapshot_bytes":snapshot_bytes}),
    )
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args
        .next()
        .context("pass drill, load, group, admission or voter and a fresh directory")?;
    let path = args.next().context("missing directory")?;
    let root = Path::new(&path);
    let mut number = |default: f64| -> Result<f64> {
        args.next().map_or(Ok(default), |v| {
            Ok(v.to_str().context("not a number")?.parse()?)
        })
    };
    let result = match mode.to_str() {
        Some("voter") => return voter::serve(root),
        Some("drill") => drill(root)?,
        Some("load") => load::bench(root)?,
        // Optional seconds of arrivals per trial and rounds of every pairing.
        Some("group") => group::bench(root, number(5.0)?, number(3.0)? as usize)?,
        Some("admission") => admission::bench(root, number(5.0)?, number(3.0)? as usize)?,
        _ => anyhow::bail!("unknown mode {mode:?}"),
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_preserves_atomic_claims() {
        let mut w = catalogue();
        let event = Event {
            key: 1,
            at: Tick(1),
            input: hold(1, "12A"),
        };
        assert!(w.apply(event.clone()).is_ok());
        assert!(w.apply(event).is_ok());
        assert_eq!(
            w.apply(Event {
                key: 2,
                at: Tick(2),
                input: hold(2, "12A")
            }),
            Err(Reject::SeatTaken)
        );
        assert_eq!((w.used(resource(1)), w.used(resource(2))), (1, 1));
    }
}
