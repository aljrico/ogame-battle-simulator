//! `cargo bench`: time per simulation for the scenarios in `src/scenarios.rs`.
//!
//! - `single/<name>`: one battle on one thread, scratch buffers reused (the Monte Carlo inner
//!   loop). Criterion's time is the time per simulation.
//! - `parallel/<name>`: a batch of runs through `mc::run` (Rayon on every core). Criterion
//!   reports throughput in elements/s, which is simulations per second. `parallel/huge/100`
//!   is a short batch of 100 runs, where per-task setup shows. `parallel/fodder` is the one
//!   whose unit arrays outgrow the caches when every core runs at once: compare its time per
//!   simulation with `single/fodder` to see parallel efficiency.
//! - `prepare/huge`: building the per-battle tables, paid once per battle.

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use ogame_battle_simulator::{mc, scenarios, Prepared, Rng, Rules, Simulator};
use std::time::Duration;

fn single(c: &mut Criterion) {
    let mut g = c.benchmark_group("single");
    g.warm_up_time(Duration::from_secs(1));
    for name in scenarios::NAMES {
        let prep = Prepared::new(&scenarios::by_name(name).unwrap(), &Rules::default()).unwrap();
        if name == "huge" || name == "fodder" {
            g.sample_size(20);
            g.measurement_time(Duration::from_secs(8));
        } else {
            g.sample_size(50);
            g.measurement_time(Duration::from_secs(4));
        }
        g.throughput(Throughput::Elements(1));
        let mut sim = Simulator::new();
        let mut seed = 0u64;
        g.bench_function(BenchmarkId::from_parameter(name), |b| {
            b.iter(|| {
                seed += 1;
                black_box(sim.run(&prep, &mut Rng::new(seed)))
            })
        });
    }
    g.finish();
}

fn parallel(c: &mut Criterion) {
    let mut g = c.benchmark_group("parallel");
    g.warm_up_time(Duration::from_secs(1));
    g.sample_size(10);
    // `huge/100` is a short batch: too few runs per thread to hide per-task setup.
    for (name, label, runs) in [
        ("small", "small", 20_000u64),
        ("mid", "mid", 2_000),
        ("huge", "huge", 1_000),
        ("huge", "huge/100", 100),
        ("fodder", "fodder", 240),
    ] {
        let prep = Prepared::new(&scenarios::by_name(name).unwrap(), &Rules::default()).unwrap();
        g.measurement_time(Duration::from_secs(match name {
            "huge" | "fodder" => 12,
            _ => 5,
        }));
        g.throughput(Throughput::Elements(runs));
        g.bench_function(BenchmarkId::from_parameter(label), |b| {
            b.iter(|| black_box(mc::run(&prep, runs, 7)))
        });
    }
    g.finish();
}

fn prepare(c: &mut Criterion) {
    let battle = scenarios::huge();
    c.bench_function("prepare/huge", |b| {
        b.iter(|| black_box(Prepared::new(black_box(&battle), &Rules::default()).unwrap()))
    });
}

criterion_group!(benches, single, parallel, prepare);
criterion_main!(benches);
