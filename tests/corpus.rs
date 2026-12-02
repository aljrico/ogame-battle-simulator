//! Replays the local corpus of real battle reports (`fixtures/battles`, gitignored) and checks
//! that the simulation covers them. Skips silently when the corpus is absent, as in CI.
//! The full metrics come from `cargo run --release --bin validate -- fixtures/battles`.

#![cfg(feature = "json")]

use ogame_battle_simulator::json::BattleJson;
use ogame_battle_simulator::mc::{self, Summary};
use ogame_battle_simulator::{Prepared, Rules};

#[test]
fn corpus_winners_are_covered() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/battles");
    let Ok(entries) = std::fs::read_dir(dir) else {
        eprintln!("no corpus at {dir}; skipping");
        return;
    };
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    let (mut n, mut modal_ok, mut never) = (0, 0, 0);
    for p in &paths {
        let bj = BattleJson::parse(&std::fs::read_to_string(p).unwrap()).unwrap();
        let prep = Prepared::new(&bj.battle().unwrap(), &Rules::default()).unwrap();
        // Few runs keep this quick in debug builds; skip the very large fights there.
        let units = prep.groups().iter().map(|g| g.count).sum::<u64>();
        if prep.instant().is_none() && units > 50_000 && cfg!(debug_assertions) {
            continue;
        }
        let s = Summary::new(&prep, &mc::run(&prep, 40, 1));
        let real = bj.real_winner().unwrap();
        n += 1;
        modal_ok += (s.modal_winner() == real) as u32;
        never += (s.win_share(real) == 0.0) as u32;
    }
    assert!(n > 0);
    // Stage-1 baseline: the modal winner is right in 98 of 99 battles. The miss is a draw that
    // per-ship bonuses missing from the fixtures explain (docs/PERF.md).
    assert!(modal_ok as f64 >= 0.95 * n as f64, "{modal_ok}/{n}");
    assert!(never <= 1, "{never} battles whose real winner never occurs");
}
