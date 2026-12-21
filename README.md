# Meridian Air

A fictional airline built in Rust. Meridian World runs a shared booking reducer and a single seat authority under virtual time. Reproduce a sale, restore an interrupted checkout, or branch the hold policy and see who gets seat 12A.

## Run locally

Install rustup and Python 3. The workspace pins Rust 1.90.0. Run from the repository root with fresh output paths.

```sh
sh scripts/check.sh
M=./target/debug/meridian
"$M" run --scenario fixtures/seat-12a/scenario.json --case h300-r330 --out runs/base
"$M" explain --run runs/base
"$M" replay --run runs/base --verify
"$M" resume --run runs/base --after-frame 2 --out runs/resumed
"$M" fork --run runs/base --before-frame 1 --hold-s 420 --out runs/long
"$M" compare runs/base runs/long
```

The five-minute policy gives Leo the seat. A seven-minute hold lets Maya complete payment. All payments are simulated.

## Documentation

[Architecture](ARCHITECTURE.md) · [Implementation plan](IMPLEMENTATION_PLAN.md) · [Progress and limits](docs/progress.md) · [Blueprint PDF](docs/Meridian-Blueprint.pdf)

[First assignment](prompts/01-first-run.md) · [Test oracle](fixtures/seat-12a/README.md) · [Workspace decision](docs/decisions/0001-world-and-core.md) · [API draft](references/meridian-api.v0.1.yaml)

The [initial proposal](docs/archive/meridian-architecture.pdf) is historical. The Rust architecture supersedes its Java stack.
