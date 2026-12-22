//! Three local child processes. A voter never acknowledges before stable storage.
//! Each accepted value is a complete prefix. No conflicting extensions in a ballot.
use anyhow::{Result, ensure};
use meridian_airline::booking::Event;
use meridian_runtime::store::Store;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Image {
    pub promise: u64,
    pub accepted: u64,
    pub log: Vec<Event>,
}
#[derive(Serialize, Deserialize)]
pub enum Rpc {
    Inspect,
    Prepare(u64),
    Install(u64, Vec<Event>),
    Barrier(u64, usize),
    DiskFull(bool),
    InterruptSnapshot(Image),
}
#[derive(Serialize, Deserialize)]
pub enum Reply {
    Ok,
    Fenced,
    Full,
    Image(Image),
}
impl Image {
    fn step(&self, rpc: Rpc) -> Option<Self> {
        match rpc {
            Rpc::Prepare(ballot) if ballot > self.promise => Some(Self {
                promise: ballot,
                ..self.clone()
            }),
            Rpc::Install(ballot, log)
                if ballot > 0
                    && ballot >= self.promise
                    && (ballot != self.accepted || log.starts_with(&self.log))
                    && log.iter().enumerate().all(|(i, e)| e.key == i as u64 + 1) =>
            {
                Some(Self {
                    promise: ballot,
                    accepted: ballot,
                    log,
                })
            }
            _ => None,
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Checkpoint {
    version: u8,
    image: Image,
}

pub fn serve(path: &Path) -> Result<()> {
    let disk = Store::open(path)?;
    let mut images = disk.load::<Checkpoint>()?;
    ensure!(images.len() <= 1, "not a voter checkpoint");
    let mut image = match images.pop() {
        Some(c) => {
            ensure!(c.version == 1, "unsupported checkpoint");
            c.image
        }
        None => Image::default(),
    };
    let mut full = false;
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let rpc = serde_json::from_str(&line?)?;
        let reply = match rpc {
            Rpc::DiskFull(value) => {
                full = value;
                Reply::Ok
            }
            Rpc::Inspect => Reply::Image(image.clone()),
            Rpc::InterruptSnapshot(new_image) => {
                let bytes = serde_json::to_vec(&Checkpoint {
                    version: 1,
                    image: new_image,
                })?;
                let mut staged = std::fs::File::create(path.join("00000000000000000001.pending"))?;
                staged.write_all(&bytes[..bytes.len() / 2])?;
                staged.sync_all()?;
                std::process::exit(78);
            }
            Rpc::Barrier(term, length)
                if image.promise == term && image.accepted == term && image.log.len() == length =>
            {
                Reply::Ok
            }
            rpc => match image.step(rpc) {
                None => Reply::Fenced,
                Some(next) => {
                    let checkpoint = Checkpoint {
                        version: 1,
                        image: next,
                    };
                    let result = if full {
                        Err(io::Error::from(io::ErrorKind::StorageFull).into())
                    } else {
                        disk.commit(1, &checkpoint)
                    };
                    match result {
                        Ok(()) => {
                            image = checkpoint.image;
                            Reply::Ok
                        }
                        Err(err)
                            if err
                                .downcast_ref::<io::Error>()
                                .is_some_and(|e| e.kind() == io::ErrorKind::StorageFull) =>
                        {
                            // A real I/O error can follow rename. Stop rather than voting
                            // again from stale RAM. The injected fault precedes the write.
                            if !full {
                                return Err(err);
                            }
                            Reply::Full
                        }
                        Err(err) => return Err(err),
                    }
                }
            },
        };
        serde_json::to_writer(&mut output, &reply)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

pub struct Voter {
    path: PathBuf,
    process: Option<(Child, BufReader<ChildStdout>)>,
}
impl Voter {
    pub fn new(path: PathBuf) -> Result<Self> {
        let mut node = Self {
            path,
            process: None,
        };
        node.restart()?;
        Ok(node)
    }
    pub fn interrupted_transfer(&mut self, image: Image) -> Result<()> {
        ensure!(self.rpc(&Rpc::InterruptSnapshot(image)).is_err());
        let (mut p, _) = self.process.take().unwrap();
        ensure!(p.wait()?.code() == Some(78));
        self.restart()
    }
    pub fn restart(&mut self) -> Result<()> {
        self.stop()?;
        let mut p = Command::new(std::env::current_exe()?)
            .arg("voter")
            .arg(&self.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let rx = BufReader::new(p.stdout.take().unwrap());
        self.process = Some((p, rx));
        self.image()?;
        Ok(())
    }
    pub fn stop(&mut self) -> Result<()> {
        if let Some((mut p, _)) = self.process.take() {
            p.kill()?;
            p.wait()?;
        }
        Ok(())
    }
    pub fn rpc(&mut self, rpc: &Rpc) -> Result<Reply> {
        let Some((p, rx)) = &mut self.process else {
            return Ok(Reply::Fenced);
        };
        let tx = p.stdin.as_mut().unwrap();
        serde_json::to_writer(&mut *tx, rpc)?;
        tx.write_all(b"\n")?;
        tx.flush()?;
        let mut line = String::new();
        ensure!(rx.read_line(&mut line)? > 0, "voter exited");
        Ok(serde_json::from_str(&line)?)
    }
    pub fn image(&mut self) -> Result<Image> {
        let Reply::Image(image) = self.rpc(&Rpc::Inspect)? else {
            anyhow::bail!("offline voter")
        };
        Ok(image)
    }
}
impl Drop for Voter {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meridian_airline::booking::{Input, Tick};
    #[test]
    fn promise_survives_failed_install_and_prefix_cannot_fork() {
        let first = Event {
            key: 1,
            at: Tick(0),
            input: Input::Timer,
        };
        let image = Image::default()
            .step(Rpc::Install(1, vec![first.clone()]))
            .unwrap();
        assert!(image.step(Rpc::Install(1, vec![])).is_none());
        let promised = image.step(Rpc::Prepare(2)).unwrap();
        assert!(promised.step(Rpc::Prepare(2)).is_none());
        assert!(promised.step(Rpc::Install(1, vec![first])).is_none());
        assert!(
            promised
                .step(Rpc::Install(
                    2,
                    vec![Event {
                        key: 2,
                        at: Tick(1),
                        input: Input::Timer
                    }]
                ))
                .is_none()
        );
    }
}
