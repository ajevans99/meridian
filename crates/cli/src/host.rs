//! Crashable local simulation. Provider calls and airline commands are separate
//! commits. Replaying a call rebuilds only the synthetic provider's ledger.
use anyhow::{Result, ensure};
use meridian_world::{connecting::*, digest};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

const VERSION: u32 = 1; // Pins the network, transitions and framing.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Record {
    Airline(Event),
    Bank(Call),
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    version: u32,
    sequence: u64,
    previous: String,
    record: Record,
    checksum: String,
}
struct Host {
    file: File,
    sequence: u64,
    previous: String,
    writer: Writer,
    bank: Provider,
    poisoned: bool,
}
impl Host {
    fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let mut file = File::options()
            .create(true)
            .read(true)
            .append(true)
            .open(dir.join("simulation.ndjson"))?;
        file.try_lock()?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        let mut bytes = vec![];
        file.read_to_end(&mut bytes)?;
        let mut h = Self {
            file,
            sequence: 0,
            previous: String::new(),
            writer: network(7, 2),
            bank: Provider::default(),
            poisoned: false,
        };
        let mut offset = 0;
        for line in bytes.split_inclusive(|&b| b == b'\n') {
            if !line.ends_with(b"\n") {
                h.file.set_len(offset)?;
                h.file.sync_all()?;
                break;
            }
            let e: Entry = serde_json::from_slice(line)?;
            ensure!(
                e.version == VERSION
                    && e.previous == h.previous
                    && e.sequence == h.sequence
                    && e.checksum == h.checksum(&e.record),
                "invalid simulation entry {}",
                h.sequence
            );
            h.install(e);
            offset += line.len() as u64;
        }
        Ok(h)
    }
    fn checksum(&self, r: &Record) -> String {
        digest(&(VERSION, self.sequence, &self.previous, r))
    }
    fn install(&mut self, e: Entry) -> Option<Decision> {
        self.sequence += 1;
        self.previous = e.checksum;
        match e.record {
            Record::Airline(event) => Some(self.writer.apply(event)),
            Record::Bank(call) => {
                self.bank.execute(call);
                None
            }
        }
    }
    fn commit(&mut self, record: Record) -> Result<Option<Decision>> {
        ensure!(!self.poisoned, "reopen after journal failure");
        let e = Entry {
            version: VERSION,
            sequence: self.sequence,
            previous: self.previous.clone(),
            checksum: self.checksum(&record),
            record,
        };
        let mut bytes = serde_json::to_vec(&e)?;
        bytes.push(b'\n');
        self.poisoned = true;
        self.file.write_all(&bytes)?;
        self.file.sync_all()?;
        #[cfg(test)]
        if std::env::var("MERIDIAN_TEST_CRASH").ok().as_deref() == Some(&self.sequence.to_string())
        {
            std::process::exit(73);
        }
        self.poisoned = false;
        Ok(self.install(e))
    }
    fn submit(&mut self, e: Event) -> Result<Decision> {
        Ok(self.commit(Record::Airline(e))?.unwrap())
    }
    fn dispatch(&mut self, call: Call) -> Result<Outcome> {
        if let Some(found) = self.bank.query(call.0) {
            return Ok(found);
        }
        ensure!(
            self.writer.pending().any(|id| id == call.0),
            "no pending action"
        );
        self.commit(Record::Bank(call))?;
        Ok(call.1)
    }
}
const AUTH: ActionId = ActionId(1, Effect::Authorize);
const CAPTURE: ActionId = ActionId(1, Effect::Capture);
#[cfg(test)]
fn trace() -> [Record; 8] {
    use Input::*;
    use Outcome::*;
    use Record::*;
    [
        Airline(event(1, 0, Reserve(example(), Tick(10)))),
        Airline(event(2, 1, Checkout(1))),
        Bank(Call(AUTH, Success(40))),
        Airline(event(3, 2, Report(AUTH, Success(40)))),
        Bank(Call(CAPTURE, Success(41))),
        Airline(event(4, 3, Report(CAPTURE, Unknown))),
        Airline(event(5, 10, Timer)),
        Airline(event(6, 11, Report(CAPTURE, Success(41)))),
    ]
}
// The scenario schedules user inputs and a lost capture reply. The writer
// determines which effects exist, including after an unacknowledged append.
fn drive(h: &mut Host, stop_at_deadline: bool) -> Result<()> {
    use Input::*;
    use Outcome::*;
    loop {
        let event = match h.writer.bookings().get(&1).map(|b| b.status) {
            None => event(1, 0, Reserve(example(), Tick(10))),
            Some(Status {
                hold: Some(Hold::Held),
                ..
            }) => event(2, 1, Checkout(1)),
            Some(Status {
                pending: Some(Effect::Authorize),
                ..
            }) => {
                let out = h.dispatch(Call(AUTH, Success(40)))?;
                event(3, 2, Report(AUTH, out))
            }
            Some(Status {
                order: Some(Order::PendingCapture),
                ..
            }) => {
                h.dispatch(Call(CAPTURE, Success(41)))?;
                event(4, 3, Report(CAPTURE, Unknown))
            }
            Some(Status {
                order: Some(Order::PaymentReview),
                ..
            }) => {
                if h.writer.now() < Tick(10) {
                    event(5, 10, Timer)
                } else if stop_at_deadline {
                    return Ok(());
                } else {
                    let found = h
                        .bank
                        .query(CAPTURE)
                        .ok_or_else(|| anyhow::anyhow!("capture still unresolved"))?;
                    event(6, 11, Report(CAPTURE, found))
                }
            }
            Some(Status {
                order: Some(Order::Confirmed),
                ..
            }) => return Ok(()),
            Some(other) => anyhow::bail!("unexpected scenario state {other:?}"),
        };
        ensure!(h.submit(event)?.is_ok(), "rejected scenario command");
    }
}
fn resume(h: &mut Host) -> Result<()> {
    drive(h, false)
}
pub fn demo(dir: &Path) -> Result<()> {
    let mut h = Host::open(dir)?;
    drive(&mut h, true)?;
    if h.writer.bookings()[&1].status.order == Some(Order::PaymentReview) {
        println!(
            "{}",
            json!({"after_expiry":project(&h.writer.bookings()[&1]),"used":h.writer.used(resource(2)),"alerts":h.writer.alerts(5,90000)})
        );
        drop(h);
        h = Host::open(dir)?;
    }
    resume(&mut h)?;
    let b = &h.writer.bookings()[&1];
    println!(
        "{}",
        json!({"events":h.sequence,"recovered":project(b),"reference":b.payment,"journal":h.previous})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Between fork and exec a child may briefly inherit another test's
    // journal descriptor, keeping its lock alive after the host drops it.
    static SPAWN: std::sync::RwLock<()> = std::sync::RwLock::new(());
    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("meridian-p2-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }
    #[test]
    fn every_prefix_reopens_and_retries_without_another_capture() -> Result<()> {
        let _guard = SPAWN.read().unwrap();
        let path = dir("baseline");
        let mut full = Host::open(&path)?;
        resume(&mut full)?;
        assert_eq!(full.writer.bookings()[&1].payment, Some(41));
        for n in 0..=trace().len() {
            let p = dir(&format!("prefix-{n}"));
            let mut before = Host::open(&p)?;
            for r in trace().into_iter().take(n) {
                before.commit(r)?;
            }
            let expected = before.writer.clone();
            drop(before);
            let mut h = Host::open(&p)?;
            assert_eq!(expected, h.writer);
            assert!(Host::open(&p).is_err());
            if n >= 5 {
                assert_eq!(
                    h.dispatch(Call(CAPTURE, Outcome::Success(999)))?,
                    Outcome::Success(41)
                );
            }
            resume(&mut h)?;
            assert_eq!(h.previous, full.previous);
            assert_eq!(h.bank, full.bank);
            assert_eq!(h.writer, full.writer);
            for r in trace() {
                if let Record::Airline(e) = r {
                    assert!(h.submit(e)?.is_ok());
                }
            }
            drop(h);
            assert_eq!(Host::open(&p)?.writer, full.writer);
            fs::remove_dir_all(p)?;
        }
        drop(full);
        fs::remove_dir_all(path)?;
        Ok(())
    }
    #[test]
    fn exit_after_sync_before_install() -> Result<()> {
        let _guard = SPAWN.write().unwrap();
        if let Some(path) = std::env::var_os("MERIDIAN_CRASH_DIR") {
            resume(&mut Host::open(Path::new(&path))?)?;
            panic!("crash point missed")
        }
        for n in 0..trace().len() {
            let p = dir(&format!("crash-{n}"));
            let status = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", "host::tests::exit_after_sync_before_install"])
                .env("MERIDIAN_TEST_CRASH", n.to_string())
                .env("MERIDIAN_CRASH_DIR", &p)
                .status()?;
            assert_eq!(status.code(), Some(73));
            let mut h = Host::open(&p)?;
            assert_eq!(h.sequence, n as u64 + 1);
            resume(&mut h)?;
            assert_eq!(h.sequence, 8);
            assert_eq!(h.writer.confirmations().collect::<Vec<_>>(), vec![(1, 41)]);
            drop(h);
            fs::remove_dir_all(p)?;
        }
        Ok(())
    }
    #[test]
    fn torn_tail_and_corruption() -> Result<()> {
        let _guard = SPAWN.read().unwrap();
        let p = dir("damage");
        let file = p.join("simulation.ndjson");
        let mut h = Host::open(&p)?;
        resume(&mut h)?;
        drop(h);
        let bytes = fs::read(&file)?;
        fs::write(&file, &bytes[..bytes.len() - 1])?;
        let mut h = Host::open(&p)?;
        assert_eq!(h.sequence, 7);
        resume(&mut h)?;
        drop(h);
        assert_eq!(fs::read(&file)?, bytes);
        for field in ["version", "sequence", "checksum"] {
            let mut entry: Entry =
                serde_json::from_slice(bytes.split(|&b| b == b'\n').next().unwrap())?;
            match field {
                "version" => entry.version += 1,
                "sequence" => entry.sequence += 1,
                _ => entry.checksum.clear(),
            }
            fs::write(&file, format!("{}\n", serde_json::to_string(&entry)?))?;
            assert!(Host::open(&p).is_err());
        }
        fs::remove_dir_all(p)?;
        Ok(())
    }
}
