//! Property tests: every bug fixed in stages 2–5 (docs/PERF.md) as a property over random
//! inputs, plus the engine's invariants (docs/PERF.md, stage 5b, "Invariants"). Each property
//! names the bug it guards. Seeds are fixed, so runs are reproducible.

mod common;

use common::reference;
use ogame_battle_simulator::engine::Error;
#[cfg(feature = "json")]
use ogame_battle_simulator::json::BattleJson;
use ogame_battle_simulator::{
    data, Battle, BounceRule, ExplosionCheck, Fleet, Outcome, Prepared, Rng, Rules, Side,
    Simulator, Tech, Winner,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, RngSeed};

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(0x5eed),
        failure_persistence: None,
        ..Config::default()
    }
}

const SHIPS: [u16; 17] = [
    202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 215, 217, 218, 219,
];
const DEFENSES: [u16; 8] = [401, 402, 403, 404, 405, 406, 407, 408];

fn any_unit() -> impl Strategy<Value = u16> {
    prop::sample::select([&SHIPS[..], &DEFENSES[..]].concat())
}

/// A fleet of 1–4 unit types, up to `max` units each, tech 0–300% per field.
fn fleet(ids: impl Strategy<Value = u16>, max: u64) -> impl Strategy<Value = Fleet> {
    (
        prop::collection::vec((ids, 1..=max), 1..=4),
        (0u32..=300, 0u32..=300, 0u32..=300),
    )
        .prop_map(|(units, (w, s, a))| Fleet::new(Tech::new(w as f64, s as f64, a as f64), &units))
}

/// A small battle: one or two attacking fleets of ships, one defending fleet.
fn small_battle(max: u64) -> impl Strategy<Value = Battle> {
    (
        prop::collection::vec(fleet(prop::sample::select(&SHIPS[..]), max), 1..=2),
        fleet(any_unit(), max),
    )
        .prop_map(|(attackers, def)| Battle {
            attackers,
            defenders: vec![def],
        })
}

/// Any combination of the open rules (docs/RULES.md), instant calculation off.
fn rules() -> impl Strategy<Value = Rules> {
    (
        any::<[bool; 5]>(),
        prop::sample::select(vec![0.0, 0.5, 0.7, 1.0]),
    )
        .prop_map(|(b, explode_below)| Rules {
            bounce: if b[0] {
                BounceRule::MaxShield
            } else {
                BounceRule::CurrentShield
            },
            explosion: if b[1] {
                ExplosionCheck::EveryHit
            } else {
                ExplosionCheck::HullDamageOnly
            },
            shield_step: b[2],
            rapidfire_needs_living_target: b[3],
            integer_stats: b[4],
            explode_below,
            instant_ratio: None,
            ..Rules::default()
        })
}

/// The invariants every outcome satisfies (docs/PERF.md, stage 5b, I1–I12).
fn check_invariants(p: &Prepared, o: &Outcome) -> Result<(), TestCaseError> {
    let groups = p.groups();
    let rules = p.rules();
    prop_assert_eq!(o.killed.len(), groups.len());
    prop_assert_eq!(o.repaired.len(), groups.len());
    let mut alive = [0u64; 2];
    for ((g, &k), &r) in groups.iter().zip(&o.killed).zip(&o.repaired) {
        // I1: kills never exceed the group; I2: only destroyed defenses are rebuilt.
        prop_assert!(k <= g.count);
        prop_assert!(r <= k);
        prop_assert!(r == 0 || (g.side == Side::Defender && g.is_defense));
        alive[g.side as usize] += g.count - k;
    }
    // I3: the winner is the side with survivors.
    let expect = match (alive[0] > 0, alive[1] > 0) {
        (true, false) => Winner::Attacker,
        (false, true) => Winner::Defender,
        _ => Winner::Draw,
    };
    prop_assert_eq!(o.winner, expect);
    if o.instant {
        return Ok(());
    }
    // I4: at most `max_rounds` rounds, one stats entry each; a round short of the maximum
    // ends with a side wiped out.
    prop_assert!(o.rounds <= rules.max_rounds);
    prop_assert_eq!(o.round_stats.len(), o.rounds as usize);
    if o.rounds > 0 && o.rounds < rules.max_rounds {
        prop_assert!(alive[0] == 0 || alive[1] == 0);
    }
    // I5: the per-round kills add up to the kills (traced runs only).
    if !o.round_killed.is_empty() {
        prop_assert_eq!(o.round_killed.len(), o.rounds as usize * groups.len());
        for (i, &k) in o.killed.iter().enumerate() {
            let sum: u64 = (0..o.rounds as usize)
                .map(|r| o.round_killed[r * groups.len() + i])
                .sum();
            prop_assert_eq!(sum, k);
        }
    }
    // Units alive at the start of each round, per side, from the per-round kills (known
    // only in traced runs, and in round 1).
    let traced = !o.round_killed.is_empty();
    let mut start = [0u64; 2];
    for g in groups {
        start[g.side as usize] += g.count;
    }
    for (r, s) in o.round_stats.iter().enumerate() {
        for (side, own, other) in [
            (Side::Attacker, s.attacker, s.defender),
            (Side::Defender, s.defender, s.attacker),
        ] {
            let i = side as usize;
            // I6: every living unit fires at least once; without rapid fire, exactly once.
            if traced || r == 0 {
                prop_assert!(own.hits >= start[i]);
                if !p.can_chain(side) {
                    prop_assert_eq!(own.hits, start[i]);
                }
            }
            // I7: strength is whole damage per shot, between the weakest and strongest shot.
            let dmg = groups.iter().filter(|g| g.side == side).map(|g| g.damage);
            let (lo, hi) = dmg.fold((f64::INFINITY, 0.0f64), |(l, h), d| (l.min(d), h.max(d)));
            prop_assert!(own.strength >= lo * own.hits as f64 - 1e-6);
            prop_assert!(own.strength <= hi * own.hits as f64 + 1e-6);
            // I8: a shield absorbs at most the shot that hits it. Exact, not up to rounding:
            // strength is a sum of whole numbers and rounding is monotone.
            prop_assert!(other.absorbed <= own.strength);
            prop_assert!(other.absorbed >= 0.0);
        }
        if traced {
            for (i, g) in groups.iter().enumerate() {
                start[g.side as usize] -= o.round_killed[r * groups.len() + i];
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(128))]

    /// Invariants I1–I8 on random small battles under random rules, for the production
    /// engine and the per-unit reference engine.
    #[test]
    fn outcomes_satisfy_the_invariants(b in small_battle(40), r in rules(), seed in any::<u64>()) {
        let p = Prepared::new(&b, &r).unwrap();
        let mut sim = Simulator::traced();
        for i in 0..4 {
            check_invariants(&p, &sim.run(&p, &mut Rng::for_run(seed, i)))?;
            check_invariants(&p, &reference::run(&p, &mut Rng::for_run(seed, i), true))?;
        }
    }

    /// Stage 2 #9 and #11: tracing changes nothing but the trace, and a simulator reused
    /// across battles (compaction skipped after the last round) matches a fresh one.
    #[test]
    fn reused_and_traced_simulators_match_fresh_ones(
        a in small_battle(30),
        b in small_battle(30),
        r in rules(),
        seed in any::<u64>(),
    ) {
        let (pa, pb) = (Prepared::new(&a, &r).unwrap(), Prepared::new(&b, &r).unwrap());
        let mut reused = Simulator::new();
        let mut traced = Simulator::traced();
        for (i, p) in [&pa, &pb, &pa, &pb].into_iter().enumerate() {
            let fresh = Simulator::new().run(p, &mut Rng::for_run(seed, i as u64));
            let again = reused.run(p, &mut Rng::for_run(seed, i as u64));
            let mut t = traced.run(p, &mut Rng::for_run(seed, i as u64));
            prop_assert_eq!(&fresh, &again);
            t.round_killed.clear();
            prop_assert_eq!(&fresh, &t);
        }
    }

    /// Determinism (AGENTS.md): a seed gives one outcome, bit for bit.
    #[test]
    fn a_seed_gives_one_outcome(b in small_battle(40), r in rules(), seed in any::<u64>()) {
        let p = Prepared::new(&b, &r).unwrap();
        let x = Simulator::new().run(&p, &mut Rng::new(seed));
        let y = Simulator::new().run(&p, &mut Rng::new(seed));
        prop_assert_eq!(x, y);
    }

    /// Stage 2 #2: tech scales a stat as stat × (100 + pct) / 100, exactly. In floating point
    /// 50 × (1 + 130/100) is 114.99999999999999, which floored to 114. Checked against
    /// integer arithmetic for every unit and whole percentages from −100 to 1000.
    #[test]
    fn tech_scaling_is_exact(
        unit in any_unit(),
        w in -100i64..=1000,
        s in -100i64..=1000,
        a in -100i64..=1000,
    ) {
        let b = Battle {
            attackers: vec![Fleet::new(Tech::new(w as f64, s as f64, a as f64), &[(unit, 1)])],
            defenders: vec![Fleet::new(Tech::default(), &[(202, 1)])],
        };
        let p = Prepared::new(&b, &Rules::default()).unwrap();
        let g = &p.groups()[0];
        let base = data::unit(unit).unwrap();
        let int = |x: f64| x as i64;
        prop_assert_eq!(g.damage, (int(base.weapon) * (100 + w)).div_euclid(100) as f64);
        prop_assert_eq!(g.shield, (int(base.shield) * (100 + s)).div_euclid(100) as f64);
        let hull = (int(base.structural_integrity) * (100 + a)).div_euclid(1000).max(1);
        prop_assert_eq!(g.hull, hull as f64);
    }

    /// Stage 3 #2: debris and moon chance are exact. Summing per-unit shares lost a point
    /// (235 light fighters and a battleship: 700,000 at 70% summed to 699,999.99…, so 6%
    /// instead of 7%). Checked against integer arithmetic for random losses and every whole
    /// debris percentage.
    #[test]
    fn debris_and_moon_chance_are_exact(
        units in prop::collection::vec((any_unit(), 0u64..=5_000), 1..=6),
        ships_pct in 0u32..=100,
        defense_pct in 0u32..=100,
        deuterium in any::<bool>(),
    ) {
        let mut rules = Rules::default();
        rules.universe.debris_ships = ships_pct as f64 / 100.0;
        rules.universe.debris_defense = defense_pct as f64 / 100.0;
        rules.universe.debris_deuterium = deuterium;
        let b = Battle {
            attackers: vec![Fleet::new(Tech::default(), &[(202, 1)])],
            defenders: vec![Fleet::new(Tech::default(), &units)],
        };
        let p = Prepared::new(&b, &rules).unwrap();
        let killed: Vec<u64> = p.groups().iter().map(|g| g.count).collect();
        let o = Outcome {
            winner: Winner::Attacker,
            rounds: 1,
            instant: false,
            repaired: vec![0; killed.len()],
            killed,
            round_stats: Vec::new(),
            round_killed: Vec::new(),
        };
        // Exact: per resource, Σ killed × cost × pct, in hundredths.
        let mut hundredths = [0u128; 3];
        for (g, &k) in p.groups().iter().zip(&o.killed) {
            let pct = if g.is_defense { defense_pct } else { ships_pct } as u128;
            for (h, c) in hundredths.iter_mut().zip(g.cost) {
                *h += k as u128 * c as u128 * pct;
            }
        }
        if !deuterium {
            hundredths[2] = 0;
        }
        let d = o.debris(&p);
        for (x, h) in d.iter().zip(hundredths) {
            prop_assert_eq!(*x, h as f64 / 100.0);
        }
        let per_pct = rules.universe.moon_debris_per_pct as u128;
        let total: u128 = hundredths.iter().sum();
        let moon = (total / (100 * per_pct)).min(rules.universe.moon_cap_pct as u128);
        prop_assert_eq!(o.moon_chance(&p) as u128, moon);
    }

    /// Stage 3 #3: invalid inputs are errors, never panics or inverted rules (armour −100%
    /// with float stats started units at hull 0; repair 120% overflowed). Valid inputs
    /// simulate.
    #[test]
    fn invalid_inputs_are_errors(
        tech in prop::sample::select(vec![-150.0, -100.0, -99.5, 0.0, 250.0, f64::NAN, f64::INFINITY]),
        integer_stats in any::<bool>(),
        explode_below in prop::sample::select(vec![-0.1, 0.0, 0.7, 1.0, 1.5, f64::NAN]),
        ratio in prop::sample::select(vec![None, Some(0.0), Some(0.5), Some(1.0), Some(1e4), Some(f64::NAN), Some(f64::INFINITY)]),
        repair in 0u32..=150,
        spread in 0u32..=150,
    ) {
        let mut r = Rules { integer_stats, explode_below, instant_ratio: ratio, ..Rules::default() };
        r.universe.repair_pct = repair;
        r.universe.repair_spread_pct = spread;
        let b = Battle {
            attackers: vec![Fleet::new(Tech::new(tech, tech, tech), &[(204, 20)])],
            defenders: vec![Fleet::new(Tech::default(), &[(401, 20), (402, 5)])],
        };
        let valid_tech = tech.is_finite() && tech >= -100.0;
        // With float stats armour −100% leaves no hull; integer stats floor the hull at 1.
        let hull_ok = integer_stats || tech > -100.0;
        let valid = valid_tech
            && hull_ok
            && (0.0..=1.0).contains(&explode_below)
            && ratio.is_none_or(|x| x.is_finite() && x >= 1.0)
            && repair <= 100
            && spread <= 100;
        match Prepared::new(&b, &r) {
            Ok(p) => {
                prop_assert!(valid, "accepted invalid input");
                let o = Simulator::traced().run(&p, &mut Rng::new(1));
                check_invariants(&p, &o)?;
            }
            Err(e) => {
                prop_assert!(!valid, "rejected valid input: {e:?}");
                prop_assert!(matches!(e, Error::InvalidInput(_)));
            }
        }
    }

    /// Stage 2 #5: unit counts never wrap: duplicates of `u64::MAX` used to overflow. A side
    /// whose total doesn't fit is `TooManyUnits`; anything else is counted exactly.
    #[test]
    fn counts_never_wrap(
        counts in prop::collection::vec(
            prop_oneof![0u64..=1_000, (u64::MAX - 1_000)..=u64::MAX, Just(u64::MAX / 2 + 1)],
            1..=4,
        ),
        same_type in any::<bool>(),
    ) {
        let units: Vec<(u16, u64)> = counts
            .iter()
            .enumerate()
            .map(|(i, &n)| (if same_type { 204 } else { SHIPS[i] }, n))
            .collect();
        let b = Battle {
            attackers: vec![Fleet::new(Tech::default(), &units)],
            defenders: vec![Fleet::new(Tech::default(), &[(401, 1)])],
        };
        let total = counts.iter().try_fold(0u64, |a, &n| a.checked_add(n));
        let fits = total.is_some_and(|t| usize::try_from(t).is_ok());
        match Prepared::new(&b, &Rules::default()) {
            Ok(p) => {
                prop_assert!(fits);
                prop_assert_eq!(p.total_units(Side::Attacker), total.unwrap());
            }
            Err(e) => {
                prop_assert!(!fits);
                prop_assert!(matches!(e, Error::TooManyUnits));
            }
        }
    }

    /// Stage 2 #6: missiles (502, 503) are skipped; every other id outside the unit table is
    /// an error. A missile used to fail as an unknown unit. Ids 0–999, missiles half the time.
    #[test]
    fn missiles_are_skipped_and_unknown_ids_fail(
        id in prop_oneof![0u16..1_000, prop::sample::select(vec![502u16, 503])],
    ) {
        let b = Battle {
            attackers: vec![Fleet::new(Tech::default(), &[(204, 3), (id, 2)])],
            defenders: vec![Fleet::new(Tech::default(), &[(401, 1)])],
        };
        let known = data::unit(id).is_some();
        match Prepared::new(&b, &Rules::default()) {
            Ok(p) => {
                prop_assert!(known || data::is_missile(id));
                prop_assert_eq!(p.groups().iter().any(|g| g.unit == id), known);
            }
            Err(e) => {
                prop_assert!(!known && !data::is_missile(id));
                prop_assert_eq!(e, Error::UnknownUnit(id));
            }
        }
    }

    /// Stage 4 #2: typos are errors, not confident wrong answers ("unit" for "units" gave an
    /// empty fleet, an unknown tech key gave 0%). Any one-character change to a key of a
    /// valid battle is rejected.
    #[cfg(feature = "json")]
    #[test]
    fn misspelled_keys_are_rejected(key in 0usize..6, pos in 0usize..8, ch in prop::char::range('a', 'z')) {
        let keys = ["attackers", "defenders", "techPct", "units", "109", "111"];
        let key = keys[key];
        let mut bad = key.to_string();
        let at = pos.min(bad.len());
        bad.insert(at, ch);
        let json = r#"{"attackers": [{"techPct": {"109": 10, "110": 20, "111": 30}, "units": {"206": 5}}],
                       "defenders": [{"units": {"401": 3}}]}"#;
        prop_assert!(BattleJson::parse(json).and_then(|b| b.battle()).is_ok());
        let typo = json.replacen(&format!("\"{key}\""), &format!("\"{bad}\""), 1);
        prop_assert!(BattleJson::parse(&typo).and_then(|b| b.battle()).is_err(), "{}", typo);
    }
}

/// The instant-calculation property: if instant calculation names a winner, every one of 8
/// simulated runs (instant calculation off) gives that winner.
fn instant_winner_wins(b: &Battle, seed: u64) -> Result<(), TestCaseError> {
    let rules = Rules::default();
    let p = Prepared::new(b, &rules).unwrap();
    if let Some(w) = p.instant() {
        let full = Prepared::new(
            b,
            &Rules {
                instant_ratio: None,
                ..rules
            },
        )
        .unwrap();
        let mut sim = Simulator::new();
        for i in 0..8 {
            let o = sim.run(&full, &mut Rng::for_run(seed, i));
            prop_assert_eq!(
                o.winner,
                w,
                "instant {:?} but run {} gave {:?}",
                w,
                i,
                o.winner
            );
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(256))]

    /// Stage 2 #3, stage 3 #1 and stage 4 #1: instant calculation awarded impossible wins
    /// (10 battleships against a large shield dome, which they can never hurt; battleships
    /// and a heavy fighter that never bring it into explosion range; 600 probes against 100
    /// plasma turrets, which end in a draw). Property: whenever instant calculation names a
    /// winner, the full simulation gives that winner every run. The weak side is a few tough
    /// units or many harmless ones, so the strength ratio is often met at the guard's edges.
    #[test]
    fn instant_winners_win_when_simulated(
        weak in prop::collection::vec(
            (
                prop::sample::select(vec![202u16, 203, 208, 209, 210, 212, 401, 406, 407, 408, 214, 207]),
                prop_oneof![1u64..=4, 1u64..=1_000],
            ),
            1..=2,
        ),
        strong in prop::collection::vec((any_unit(), prop_oneof![1u64..=300, 1u64..=3_000]), 1..=3),
        (weak_tech, strong_tech) in (0u32..=200, 0u32..=200),
        attacker_strong in any::<bool>(),
        seed in any::<u64>(),
    ) {
        let fleet = |units: &[(u16, u64)], pct: u32| {
            let pct = pct as f64;
            Fleet::new(Tech::new(pct, pct, pct), units)
        };
        let (s, w) = (fleet(&strong, strong_tech), fleet(&weak, weak_tech));
        // Defenses and satellites only defend.
        let attacking_ok = |f: &Fleet| f.units.iter().all(|&(u, _)| u < 400 && u != 212 && u != 217);
        let b = if attacker_strong {
            prop_assume!(attacking_ok(&s));
            Battle { attackers: vec![s], defenders: vec![w] }
        } else {
            prop_assume!(attacking_ok(&w));
            Battle { attackers: vec![w], defenders: vec![s] }
        };
        instant_winner_wins(&b, seed)?;
    }
}

/// A battle report as `validate` reads it: one round, the given round-1 strengths and kills.
#[cfg(feature = "json")]
fn report(att: u64, def: u64, a_strength: f64, killed_a: u64, killed_d: u64) -> String {
    let winner = match (killed_a == att, killed_d == def) {
        (false, true) => "attacker",
        (true, false) => "defender",
        _ => "draw",
    };
    format!(
        r#"{{"attackers": [{{"units": {{"206": {att}}}}}], "defenders": [{{"units": {{"401": {def}}}}}],
            "winner": "{winner}", "rounds": 1,
            "roundLog": [{{"a": [{a_strength}, {att}, 0], "d": [{d}, {def}, 0],
                           "killedA": {{"206": {killed_a}}}, "killedD": {{"401": {killed_d}}}}}]}}"#,
        d = def * 80,
    )
}

#[cfg(feature = "json")]
proptest! {
    #![proptest_config(config(8))]

    /// Stage 2 #4: whether a report's round log is an instant-calculation placeholder used to
    /// follow the simulator's `--instant` setting, so real rounds were dropped or synthetic
    /// ones scored. Property: `validate` recognises exactly the placeholders (one round,
    /// all-or-nothing losses, the survivor's strength a multiple of 10^4) from the report
    /// alone, whatever `--instant` says.
    #[test]
    fn synthetic_round_logs_are_recognised_from_the_report(
        kinds in prop::collection::vec((0u8..4, 1u64..=50, 1u64..=20, 1u64..=9), 1..=6),
    ) {
        let dir = std::env::temp_dir().join(format!(
            "validate-synthetic-{}-{}",
            std::process::id(),
            kinds.iter().map(|k| k.1).sum::<u64>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut synthetic = 0;
        for (i, &(kind, att, def, k)) in kinds.iter().enumerate() {
            let text = match kind {
                // A placeholder: the defender is wiped out, the attacker's strength k × 10^4.
                0 => {
                    synthetic += 1;
                    report(att, def, k as f64 * 1e4, 0, def)
                }
                // All-or-nothing, but a strength no placeholder has.
                1 => report(att, def, k as f64 * 1e4 + 400.0, 0, def),
                // Partial losses.
                2 => report(att, def + 1, k as f64 * 1e4, 0, def),
                // Both sides lose units.
                _ => report(att + 1, def, k as f64 * 1e4, 1, def),
            };
            std::fs::write(dir.join(format!("b{i}.json")), text).unwrap();
        }
        for instant in [None, Some("off"), Some("1")] {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_validate"));
            cmd.arg(&dir).args(["--runs", "5"]);
            if let Some(v) = instant {
                cmd.args(["--instant", v]);
            }
            let out = String::from_utf8(cmd.output().unwrap().stdout).unwrap();
            let line = out.lines().find(|l| l.contains("not compared:")).unwrap_or_default();
            let n: usize = line.rsplit(' ').next().unwrap_or_default().parse().unwrap_or(usize::MAX);
            prop_assert_eq!(n, synthetic, "--instant {:?}: {}", instant, line);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The premise of I14 (debris is a whole number, so moon chance is exact): every unit cost is
/// a multiple of 100, so killed × cost × whole percent / 100 is whole.
#[test]
fn every_cost_is_a_multiple_of_100() {
    for u in data::UNITS.iter() {
        for c in [u.metal, u.crystal, u.deuterium] {
            assert_eq!(c % 100.0, 0.0, "{} costs {c}", u.id);
        }
    }
}

/// Stage 2 #7: `validate` succeeds on zero battles. It exits 1 when nothing is selected.
#[cfg(feature = "json")]
#[test]
fn validate_fails_when_no_battle_is_selected() {
    let dir = std::env::temp_dir().join(format!("validate-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = |extra: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_validate"))
            .arg(&dir)
            .args(["--runs", "10"])
            .args(extra)
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(run(&[]), Some(1));
    std::fs::write(
        dir.join("x.json"),
        r#"{"attackers": [{"units": {"206": 5}}], "defenders": [{"units": {"401": 3}}]}"#,
    )
    .unwrap();
    for prefix in ["0", "zz", "nothing-matches"] {
        assert_eq!(run(&["--only", prefix]), Some(1), "--only {prefix}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(feature = "json")]
proptest! {
    #![proptest_config(config(12))]

    /// Commit 53c99c8: `obs` panicked when its reader closed the pipe (`obs ... | head`).
    /// Whatever the battle and run count, a reader that is gone before the output comes
    /// gets a quiet exit.
    #[test]
    fn obs_ends_quietly_on_a_closed_pipe(
        scenario in prop::sample::select(vec!["small", "mid"]),
        runs in 1u64..=300,
        seed in any::<u64>(),
    ) {
        use std::process::{Command, Stdio};
        let mut child = Command::new(env!("CARGO_BIN_EXE_obs"))
            .args(["--scenario", scenario, "--runs", &runs.to_string(), "--seed", &seed.to_string()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let o = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        prop_assert!(!err.contains("panicked"), "{}", err);
    }

    /// Stage 4 #2: `--seed banana` ran seed 1. Any seed that isn't an unsigned integer is an
    /// error (exit 2).
    #[test]
    fn obs_rejects_seeds_that_are_not_numbers(seed in "[a-z-][a-z0-9.-]{0,8}|-[0-9]{1,5}|[0-9]{21}") {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_obs"))
            .args(["--scenario", "small", "--runs", "5", "--seed", &seed])
            .output()
            .unwrap();
        prop_assert_eq!(o.status.code(), Some(2), "--seed {}", seed);
    }
}

/// The instant property on the counterexamples behind stage 2 #3, stage 3 #1 and stage 4
/// #1, which random battles rarely hit: each was an instant win and is not one now.
#[test]
fn the_instant_property_holds_on_the_old_counterexamples() {
    let b = |att: &[(u16, u64)], att_pct: f64, def: &[(u16, u64)], def_pct: f64| Battle {
        attackers: vec![Fleet::new(Tech::new(att_pct, att_pct, att_pct), att)],
        defenders: vec![Fleet::new(Tech::new(def_pct, def_pct, def_pct), def)],
    };
    for battle in [
        // 10 × 1000 never exceeds the dome's 10,000 shield: a 6-round draw.
        b(&[(207, 10)], 0.0, &[(408, 1)], 0.0),
        // 150 a round reaches the hull, 900 in 6 rounds: never below 70%.
        b(&[(207, 10), (205, 1)], 0.0, &[(408, 1)], 0.0),
        // Colony ships bounce; 60 deathstar shots for 100 domes.
        b(&[(214, 10), (208, 1000)], 0.0, &[(407, 100)], 0.0),
        // 100 plasma turrets fire 600 shots at 600 probes: about 14% of them survive.
        b(&[(210, 600)], 0.0, &[(406, 100)], 100.0),
        b(&[(210, 60)], 0.0, &[(404, 10)], 100.0),
    ] {
        instant_winner_wins(&battle, 1).unwrap();
    }
}
