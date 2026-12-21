//! Immutable local run directories and replay verification.
mod history;
mod host;
mod week_host;

mod experiment_host;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use meridian_world::*;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    op: Op,
}
#[derive(Subcommand)]
enum Op {
    /// Build an exploratory DTW history or regenerate a checkpoint segment.
    #[command(subcommand)]
    History(history::Command),
    /// Run, resume or inspect a synthetic week.
    #[command(subcommand)]
    Week(week_host::Command),
    /// Compare synthetic policies over paired world seeds.
    Experiment(experiment_host::Command),
    Recovery {
        #[arg(long)]
        dir: PathBuf,
    },
    Contention,
    Run {
        #[arg(long)]
        scenario: PathBuf,
        #[arg(long)]
        case: String,
        #[arg(long)]
        out: PathBuf,
    },
    Explain {
        #[arg(long)]
        run: PathBuf,
    },
    Replay {
        #[arg(long)]
        run: PathBuf,
        #[arg(long, required = true)]
        verify: bool,
    },
    Resume {
        #[arg(long)]
        run: PathBuf,
        #[arg(long)]
        after_frame: usize,
        #[arg(long)]
        out: PathBuf,
    },
    Fork {
        #[arg(long)]
        run: PathBuf,
        #[arg(long)]
        before_frame: usize,
        #[arg(long)]
        hold_s: u64,
        #[arg(long)]
        out: PathBuf,
    },
    Compare {
        left: PathBuf,
        right: PathBuf,
    },
}
fn read(p: impl AsRef<Path>) -> Result<Value> {
    Ok(serde_json::from_slice(
        &fs::read(p.as_ref()).with_context(|| p.as_ref().display().to_string())?,
    )?)
}
fn write(p: PathBuf, obj: &impl serde::Serialize) -> Result<usize> {
    let bytes = serde_json::to_vec_pretty(obj)?;
    fs::write(p, &bytes)?;
    Ok(bytes.len())
}
struct Run {
    states: Vec<World>,
    events: Vec<Value>,
}
impl Run {
    fn frames(&self) -> Vec<Value> {
        self.events.iter().map(|v| v["frame"].clone()).collect()
    }
    fn last(&self) -> &World {
        self.states.last().unwrap()
    }
    fn id(&self) -> String {
        digest(&(&self.states[0], &self.events))
    }
    fn new(w: World) -> Self {
        Self {
            states: vec![w],
            events: vec![],
        }
    }
    fn finish(mut self, out: PathBuf, parent: Value) -> Result<()> {
        let start = Instant::now();
        let mut world = self.last().clone();
        while let Some(event) = world.advance() {
            self.events.push(event);
            self.states.push(world.clone())
        }
        let elapsed = start.elapsed().as_nanos() as u64;
        if let Some(base) = out.parent() {
            fs::create_dir_all(base)?
        }
        fs::create_dir(&out).context("choose a fresh run directory")?;
        fs::create_dir(out.join("checkpoints"))?;
        let mut size = 0;
        for (n, s) in self.states.iter().enumerate() {
            size += write(out.join(format!("checkpoints/{n}.json")), s)?;
        }
        let mut journal = String::new();
        for v in &self.events {
            journal += &serde_json::to_string(v)?;
            journal.push('\n')
        }
        fs::write(out.join("journal.ndjson"), journal)?;
        write(out.join("frames.json"), &self.frames())?;
        write(out.join("summary.json"), &world.summary())?;
        write(
            out.join("manifest.json"),
            &json!({"schema_version":1,"engine":env!("CARGO_PKG_VERSION"),"digest":self.id(),"parent":parent,"events":self.events.len(),"snapshot_bytes":size,"compute_ns":elapsed,"case":world.case,"inputs":world.inputs}),
        )?;
        println!(
            "{} · {} events · {} bytes of checkpoints · {elapsed} ns",
            self.id(),
            self.events.len(),
            size
        );
        Ok(())
    }
    fn load(dir: &Path) -> Result<Self> {
        let m = read(dir.join("manifest.json"))?;
        ensure!(
            m["schema_version"] == 1 && m["engine"] == env!("CARGO_PKG_VERSION"),
            "unsupported run version"
        );
        let mut w = World::new(
            serde_json::from_value(m["inputs"].clone())?,
            serde_json::from_value(m["case"].clone())?,
        )?;
        let mut result = Self::new(w.clone());
        let journal = fs::read_to_string(dir.join("journal.ndjson"))?;
        let mut lines = journal.lines();
        // Replay the isolated state machine with the persisted root schedule.
        // Validate each checkpoint before accepting it for resume.
        loop {
            let i = w.step;
            let state = read(dir.join(format!("checkpoints/{i}.json")))?;
            ensure!(
                serde_json::to_value(&w)? == state,
                "checkpoint mismatch at {i}"
            );
            result.states[i] = serde_json::from_value(state)?;
            let Some(expected) = w.advance() else { break };
            let event: Value = serde_json::from_str(lines.next().context("journal truncated")?)?;
            ensure!(event == expected, "journal divergence at step {}", w.step);
            result.events.push(event);
            result.states.push(w.clone());
        }
        ensure!(
            lines.next().is_none() && m["events"] == w.step && m["digest"] == result.id(),
            "invalid journal or manifest"
        );
        ensure!(
            read(dir.join("frames.json"))? == json!(result.frames())
                && read(dir.join("summary.json"))? == w.summary(),
            "invalid projection"
        );
        Ok(result)
    }
}
fn main() -> Result<()> {
    match Args::parse().op {
        Op::History(cmd) => cmd.run()?,
        Op::Week(cmd) => cmd.run()?,
        Op::Experiment(cmd) => cmd.run()?,
        Op::Recovery { dir } => host::demo(&dir)?,
        Op::Contention => println!("{}", serde_json::to_string(&connecting::contenders())?),
        Op::Run {
            scenario,
            case,
            out,
        } => {
            let f: Fixture = serde_json::from_slice(&fs::read(scenario)?)?;
            ensure!(
                f.schema_version == 1 && f.scenario_id == "seat-12a",
                "unsupported scenario"
            );
            let c = f
                .cases
                .into_iter()
                .find(|c| c.id == case)
                .context("unknown case")?;
            Run::new(World::new(f.inputs, c)?).finish(out, Value::Null)?
        }
        Op::Replay { run, .. } => println!("verified {}", Run::load(&run)?.id()),
        Op::Explain { run } => {
            let r = Run::load(&run)?;
            println!(
                "{} seat {}",
                r.last().inputs.flight.number,
                r.last().inputs.flight.seat
            );
            for v in r.events {
                println!(
                    "{}s  {}",
                    v["frame"]["elapsed_s"],
                    v["why"].as_str().unwrap()
                )
            }
        }
        Op::Resume {
            run,
            after_frame: n,
            out,
        } => {
            let mut r = Run::load(&run)?;
            ensure!(n <= r.events.len(), "invalid frame");
            let parent = json!({"digest":r.id(),"after_frame":n});
            r.events.truncate(n);
            r.states.truncate(n + 1);
            r.finish(out, parent)?
        }
        Op::Fork {
            run,
            before_frame,
            hold_s,
            out,
        } => {
            ensure!(before_frame == 1, "change hold policy before selection");
            let r = Run::load(&run)?;
            let s = &r.states[0];
            let mut case = s.case.clone();
            case.hold_s = hold_s;
            case.id = format!("h{hold_s}-r{}", case.reply_s);
            Run::new(World::new(s.inputs.clone(), case)?).finish(
                out,
                json!({"digest":r.id(),"before_frame":1,"hold_s":hold_s}),
            )?
        }
        Op::Compare { left, right } => {
            for path in [left, right] {
                let r = Run::load(&path)?;
                println!(
                    "{} · {}s hold · {}",
                    path.display(),
                    r.last().case.hold_s,
                    r.last().summary()
                )
            }
        }
    }
    Ok(())
}
