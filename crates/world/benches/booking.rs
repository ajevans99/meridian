use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use meridian_world::{
    Fixture, World,
    connecting::{Tick, contenders},
};
use std::time::Duration;
fn bench(c: &mut Criterion) {
    let f: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/seat-12a/scenario.json")).unwrap();
    let run = || {
        World::new(f.inputs.clone(), f.cases[0].clone())
            .unwrap()
            .run_until(Tick(u64::MAX))
    };
    let mut g = c.benchmark_group("world");
    g.throughput(Throughput::Elements(run().len() as u64));
    g.bench_function("seat-12a", |b| b.iter(run));
    g.finish();
    let mut g = c.benchmark_group("writer");
    g.throughput(Throughput::Elements(10000));
    g.bench_function("two-legs", |b| b.iter(contenders));
    g.finish();
}
criterion_group! {name=benches;config=Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(500)).measurement_time(Duration::from_secs(2));targets=bench}
criterion_main!(benches);
