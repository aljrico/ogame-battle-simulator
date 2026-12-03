//! The production engine against the per-unit reference engine (`tests/common/reference.rs`,
//! pinned bit for bit to the stage 4 engine): same outcome distribution, battle by battle.
//!
//! The engines draw random numbers differently, so single runs differ; what must agree is the
//! law of every outcome field. Each battle runs under both engines with independent seeds, and
//! every field (winner, rounds, kills and rebuilds per type, per-round kills per type, and each
//! side's hits, strength and absorbed in the first rounds) gets a two-sample chi-square test.
//! Seeds are fixed, so the test is deterministic. A field fails below p = 1e-6: over the ~1,500
//! fields tested, a correct engine fails with probability about 1e-3, while a 0.25 sd shift in
//! a field with 3,000 runs a side fails (`two_sample_test_sees_a_small_shift`).
//!
//! `cargo test --release --test distribution -- --ignored` runs the same checks with 25 times
//! more runs (docs/PERF.md, stage 5b).

mod common;

use common::{reference, stats};
use ogame_battle_simulator::{
    Battle, BounceRule, ExplosionCheck, Fleet, Outcome, Prepared, Rng, Rules, Simulator, Tech,
    Winner,
};

/// A field is flagged below this p-value.
const P_MIN: f64 = 1e-6;
/// Rounds whose per-round numbers are compared.
const ROUNDS: usize = 3;

fn fleet(pct: f64, units: &[(u16, u64)]) -> Fleet {
    Fleet::new(Tech::new(pct, pct, pct), units)
}

fn battle(att: &[(u16, u64)], def: &[(u16, u64)], pct: f64) -> Battle {
    Battle {
        attackers: vec![fleet(pct, att)],
        defenders: vec![fleet(pct, def)],
    }
}

/// Every outcome field as a number; rounds not reached are -1.
fn fields(o: &Outcome, groups: usize) -> Vec<f64> {
    let mut f = vec![
        match o.winner {
            Winner::Attacker => 0.0,
            Winner::Defender => 1.0,
            Winner::Draw => 2.0,
        },
        o.rounds as f64,
    ];
    f.extend(o.killed.iter().map(|&k| k as f64));
    f.extend(o.repaired.iter().map(|&k| k as f64));
    for r in 0..ROUNDS {
        match o.round_stats.get(r) {
            Some(s) => {
                // Float sums depend on the order of the shots, so the engines' totals differ in
                // the last bits; compare them to 1e-6.
                let round = |x: f64| (x * 1e6).round() / 1e6;
                for side in [s.attacker, s.defender] {
                    f.extend([side.hits as f64, round(side.strength), round(side.absorbed)]);
                }
                f.extend(
                    o.round_killed[r * groups..(r + 1) * groups]
                        .iter()
                        .map(|&k| k as f64),
                );
            }
            None => f.extend(std::iter::repeat_n(-1.0, 6 + groups)),
        }
    }
    f
}

fn field_name(i: usize, groups: usize) -> String {
    let per_round = 6 + groups;
    match i {
        0 => "winner".into(),
        1 => "rounds".into(),
        i if i < 2 + groups => format!("killed[{}]", i - 2),
        i if i < 2 + 2 * groups => format!("repaired[{}]", i - 2 - groups),
        i => {
            let j = i - 2 - 2 * groups;
            let (r, k) = (j / per_round + 1, j % per_round);
            const STAT: [&str; 6] = [
                "att hits",
                "att strength",
                "att absorbed",
                "def hits",
                "def strength",
                "def absorbed",
            ];
            if k < 6 {
                format!("round {r} {}", STAT[k])
            } else {
                format!("round {r} killed[{}]", k - 6)
            }
        }
    }
}

/// Compares the engines on one battle; returns the failures and the smallest p-value.
fn compare(
    name: &str,
    b: &Battle,
    rules: &Rules,
    runs: u64,
    seed: u64,
) -> (Vec<String>, f64, usize) {
    let prep = Prepared::new(b, rules).unwrap();
    let groups = prep.groups().len();
    let mut sim = Simulator::traced();
    let mut prod: Vec<Vec<f64>> = Vec::new();
    let mut refr: Vec<Vec<f64>> = Vec::new();
    for i in 0..runs {
        prod.push(fields(&sim.run(&prep, &mut Rng::for_run(seed, i)), groups));
        let o = reference::run(&prep, &mut Rng::for_run(seed ^ 0x5eed_0f7e_57ab, i), true);
        refr.push(fields(&o, groups));
    }
    let mut failures = Vec::new();
    let mut p_min: f64 = 1.0;
    for f in 0..prod[0].len() {
        let a: Vec<f64> = prod.iter().map(|v| v[f]).collect();
        let r: Vec<f64> = refr.iter().map(|v| v[f]).collect();
        let (p, bins) = stats::two_sample(&a, &r);
        p_min = p_min.min(p);
        if p < P_MIN {
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            failures.push(format!(
                "{name}: {} p {p:.2e} ({bins} bins), mean {:.4} vs reference {:.4}",
                field_name(f, groups),
                mean(&a),
                mean(&r)
            ));
        }
    }
    (failures, p_min, prod[0].len())
}

fn rules_variant(k: u32) -> Rules {
    let mut r = Rules::default();
    match k {
        1 => r.bounce = BounceRule::CurrentShield,
        2 => r.explosion = ExplosionCheck::HullDamageOnly,
        3 => r.shield_step = false,
        4 => r.rapidfire_needs_living_target = false,
        5 => r.integer_stats = false,
        // The ends of the valid range: no explosions at all, and a roll after any hull damage.
        6 => r.explode_below = 0.0,
        7 => r.explode_below = 1.0,
        _ => {}
    }
    r
}

/// Battles aimed at each part of the volley sampler: fodder that dies to one hit, shots that
/// always bounce, zero-damage shooters, rapid-fire chains that wipe out the enemy side
/// mid-volley, explosion rolls, multi-round fights and draws.
fn targeted() -> Vec<(&'static str, Battle, Rules)> {
    let d = Rules::default;
    vec![
        (
            "bombers and cargos vs defenses",
            battle(
                &[(203, 40), (211, 6)],
                &[(401, 10), (402, 10), (403, 2)],
                200.0,
            ),
            d(),
        ),
        (
            "fodder with chains",
            battle(
                &[(206, 8), (207, 6), (215, 6), (214, 1)],
                &[(212, 150), (217, 90), (401, 60), (402, 20)],
                100.0,
            ),
            d(),
        ),
        (
            "fodder, chains run on dead targets",
            battle(
                &[(206, 8), (207, 6), (215, 6)],
                &[(212, 150), (217, 90), (401, 60)],
                100.0,
            ),
            rules_variant(4),
        ),
        (
            "cruisers wipe light fighters mid-chain",
            battle(&[(206, 30)], &[(204, 25), (401, 8)], 0.0),
            d(),
        ),
        (
            // The volley that wipes them out mostly does it near its end.
            "cruisers barely wipe light fighters",
            battle(&[(206, 40)], &[(204, 60), (401, 10)], 0.0),
            d(),
        ),
        (
            // One hit destroys a light fighter here, so round 1's hit count barely varies:
            // it is exactly the cruisers plus the chained shots before the wiping one.
            "five cruisers wipe four light fighters",
            Battle {
                attackers: vec![fleet(100.0, &[(206, 5)])],
                defenders: vec![fleet(0.0, &[(204, 4)])],
            },
            d(),
        ),
        (
            "probes and sats bounce",
            battle(
                &[(210, 60), (207, 3)],
                &[(212, 80), (401, 5), (407, 1)],
                50.0,
            ),
            d(),
        ),
        (
            "current-shield bounce",
            battle(
                &[(210, 40), (204, 30), (207, 2)],
                &[(402, 20), (407, 1)],
                0.0,
            ),
            rules_variant(1),
        ),
        (
            "explosions on hull hits only",
            battle(
                &[(205, 40), (206, 10)],
                &[(401, 30), (402, 20), (403, 6)],
                30.0,
            ),
            rules_variant(2),
        ),
        (
            "no shield steps",
            battle(
                &[(204, 50), (206, 10)],
                &[(401, 30), (402, 15), (204, 10)],
                70.0,
            ),
            rules_variant(3),
        ),
        (
            "float stats",
            battle(&[(204, 50), (206, 10)], &[(401, 30), (402, 15)], 37.0),
            rules_variant(5),
        ),
        (
            "even fleets, six rounds",
            battle(
                &[(207, 12), (215, 6)],
                &[(207, 12), (215, 6), (406, 2)],
                100.0,
            ),
            d(),
        ),
        (
            "large shield dome holds",
            battle(&[(204, 30), (205, 20)], &[(408, 1), (401, 20)], 0.0),
            d(),
        ),
    ]
}

/// Battles big enough for the paths small ones never take: large rapid-fire volleys,
/// binomials large enough for BTPE, thousands of fodder slots, and dozens of hits
/// on each unit. They run fewer times, since the reference engine walks every shot.
fn large() -> Vec<(&'static str, Battle, Rules)> {
    let d = Rules::default;
    vec![
        (
            "600 cruisers wipe fighters mid-volley",
            battle(&[(206, 600)], &[(204, 500), (401, 100)], 0.0),
            d(),
        ),
        (
            "fodder by the thousand",
            battle(
                &[(207, 300), (206, 50), (214, 1)],
                &[(212, 4000), (401, 3000), (402, 500)],
                100.0,
            ),
            d(),
        ),
        (
            "dozens of hits on each ship",
            Battle {
                attackers: vec![fleet(137.0, &[(204, 3000), (205, 200)])],
                defenders: vec![fleet(90.0, &[(213, 60), (215, 20), (408, 2)])],
            },
            d(),
        ),
        (
            "no explosions, hulls landing exactly on zero",
            // Light fighters do 50 a shot, probes have 100 hull and no shield, and each probe
            // takes about 6 hits a round: two hits leave a hull of exactly 0, which must count
            // as destroyed. The gemini-xhigh engine kept such units alive (stage 5c).
            battle(&[(204, 1300)], &[(210, 30), (408, 170)], 0.0),
            rules_variant(6),
        ),
        (
            "bucketed probes need exactly two hits",
            battle(&[(204, 5_000)], &[(210, 2_500), (408, 170)], 0.0),
            Rules {
                max_rounds: 1,
                ..rules_variant(6)
            },
        ),
    ]
}

/// Random small battles: 1–3 attacking ship types, 1–4 defending types (ships, defenses and
/// satellites), 1–60 units each, random tech and rules.
fn random_battles(n: usize, seed: u64) -> Vec<(String, Battle, Rules)> {
    const SHIPS: [u16; 15] = [
        202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 213, 214, 215, 218, 219,
    ];
    const DEF: [u16; 10] = [204, 206, 207, 212, 217, 401, 402, 403, 404, 406];
    let mut rng = Rng::new(seed);
    let pick = |set: &[u16], k: u64, rng: &mut Rng| -> Vec<(u16, u64)> {
        let mut v: Vec<(u16, u64)> = Vec::new();
        for _ in 0..1 + rng.below(k) {
            let id = set[rng.below(set.len() as u64) as usize];
            // Deathstars are rare and few: they wipe out small fleets in one round.
            let max = if id == 214 { 2 } else { 60 };
            if !v.iter().any(|&(u, _)| u == id) {
                v.push((id, 1 + rng.below(max)));
            }
        }
        v
    };
    (0..n)
        .map(|i| {
            let att = pick(&SHIPS, 3, &mut rng);
            let def = pick(&DEF, 4, &mut rng);
            let pct = [0.0, 30.0, 100.0, 200.0, 70.0][rng.below(5) as usize];
            let rules = rules_variant(rng.below(8) as u32);
            (format!("random #{i}"), battle(&att, &def, pct), rules)
        })
        .collect()
}

fn check_all(scale: u64) {
    let mut failures = Vec::new();
    let mut tested = 0;
    let mut fields = 0;
    let mut p_min: f64 = 1.0;
    for (i, (name, b, rules)) in targeted().into_iter().enumerate() {
        let (f, p, n) = compare(name, &b, &rules, 3_000 * scale, 100 + i as u64);
        failures.extend(f);
        fields += n;
        p_min = p_min.min(p);
        tested += 1;
    }
    for (i, (name, b, rules)) in large().into_iter().enumerate() {
        let (f, p, n) = compare(name, &b, &rules, 300 * scale, 300 + i as u64);
        failures.extend(f);
        fields += n;
        p_min = p_min.min(p);
        tested += 1;
    }
    for (i, (name, b, rules)) in random_battles(24, 7).into_iter().enumerate() {
        if Prepared::new(&b, &rules).unwrap().instant().is_some() {
            continue;
        }
        let (f, p, n) = compare(&name, &b, &rules, 1_000 * scale, 200 + i as u64);
        failures.extend(f);
        fields += n;
        p_min = p_min.min(p);
        tested += 1;
    }
    assert!(tested >= 30, "only {tested} battles tested");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("{tested} battles, {fields} fields, smallest p-value {p_min:.2e}");
}

#[test]
fn production_engine_has_the_reference_distribution() {
    check_all(1);
}

#[test]
#[ignore = "slow: 25x the runs; run with --release"]
fn production_engine_has_the_reference_distribution_at_25x() {
    check_all(25);
}

/// Stage 6 review: battles whose target groups hold 2,048 units or more, so they start as
/// buckets of identical states (`BUCKET_MIN`). Each aims at one part of the bucket path:
/// several hits per unit with explosion rolls between them, shield steps, current-shield
/// bounces, a rapid-fire volley that wipes a bucketed side (the batches must leave the last
/// kill to the shot-by-shot walk), and states carried over rounds and merged back.
fn bucketed() -> Vec<(&'static str, Battle, Rules)> {
    let d = Rules::default;
    let rl = || battle(&[(204, 16_000)], &[(401, 2_500)], 0.0);
    let multi_round = || battle(&[(205, 2_200)], &[(401, 2_500), (402, 300)], 50.0);
    vec![
        ("bucketed launchers take ~6 hits", rl(), d()),
        (
            "bucketed launchers, current-shield bounce",
            rl(),
            rules_variant(1),
        ),
        (
            "bucketed launchers, hull-only explosions",
            rl(),
            rules_variant(2),
        ),
        ("bucketed launchers, no steps", rl(), rules_variant(3)),
        ("bucketed launchers, float stats", rl(), rules_variant(5)),
        ("bucketed launchers, no explosions", rl(), rules_variant(6)),
        (
            "bucketed launchers, explode below 1",
            rl(),
            rules_variant(7),
        ),
        (
            "bucketed fighters lose shield steps to cargos",
            battle(&[(202, 3_000), (204, 3_000)], &[(205, 2_100)], 0.0),
            d(),
        ),
        (
            "cruisers wipe 2,100 light fighters",
            battle(&[(206, 1_500)], &[(204, 2_100)], 0.0),
            d(),
        ),
        (
            "cruisers vs 2,100 light fighters, chains on dead targets",
            battle(&[(206, 1_500)], &[(204, 2_100)], 0.0),
            rules_variant(4),
        ),
        (
            "deathstars near a wipe of bucketed probes and satellites",
            battle(&[(214, 40)], &[(210, 3_000), (212, 2_500)], 0.0),
            d(),
        ),
        (
            "cargos' shots stop bouncing off stripped battleships",
            battle(&[(207, 2_100)], &[(204, 2_500), (212, 2_500)], 0.0),
            rules_variant(1),
        ),
        (
            "ACS: two fleets each side, bucketed on both",
            Battle {
                attackers: vec![
                    fleet(0.0, &[(204, 6_000), (206, 300)]),
                    fleet(100.0, &[(204, 5_000)]),
                ],
                defenders: vec![
                    fleet(0.0, &[(401, 2_500)]),
                    fleet(50.0, &[(401, 2_100), (402, 400)]),
                ],
            },
            d(),
        ),
        ("bucketed states across six rounds", multi_round(), d()),
        (
            "bucketed states across six rounds, float stats",
            multi_round(),
            rules_variant(5),
        ),
    ]
}

#[test]
#[ignore = "slow: run with --release"]
fn bucketed_groups_have_the_reference_distribution() {
    let mut failures = Vec::new();
    let (mut fields, mut p_min) = (0, 1.0f64);
    for (i, (name, b, rules)) in bucketed().into_iter().enumerate() {
        let (f, p, n) = compare(name, &b, &rules, 10_000, 500 + i as u64);
        eprintln!("{name}: smallest p {p:.2e}");
        failures.extend(f);
        fields += n;
        p_min = p_min.min(p);
    }
    eprintln!("{fields} fields, smallest p-value {p_min:.2e}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Stage 6 round 2 review: battles that drive the paths round 2 added for groups held unit by
/// unit, under the rule variants that change what a hit does. Hits counted per unit and then
/// applied (several shots per living unit, several chunks, after thinning when an earlier
/// shooter group killed a quarter of the slots, current-shield bounces that stop once another
/// group stripped the shield), the branch-free loop with fewer shots than units, and
/// one-hit-kill marks timing a rapid-fire wipe over several target groups.
fn round_two() -> Vec<(&'static str, Battle, Rules)> {
    let d = Rules::default;
    let grind = || battle(&[(204, 1_800)], &[(207, 40)], 0.0);
    vec![
        ("fighters grind battleships", grind(), d()),
        (
            "fighters grind battleships, current shield",
            grind(),
            rules_variant(1),
        ),
        (
            "fighters grind battleships, hull-only explosions",
            grind(),
            rules_variant(2),
        ),
        (
            "fighters grind battleships, no steps",
            grind(),
            rules_variant(3),
        ),
        (
            "fighters grind battleships, float stats",
            grind(),
            rules_variant(5),
        ),
        (
            "fighters grind battleships, no explosions",
            grind(),
            rules_variant(6),
        ),
        (
            "fighters grind battleships, explode below 1",
            grind(),
            rules_variant(7),
        ),
        (
            // Cruisers kill most of the fighters first; the pathfinders' volley is thinned to
            // the survivors and counted, several hits each.
            "pathfinders finish what cruisers started",
            battle(&[(206, 60), (219, 2_000)], &[(204, 200)], 0.0),
            d(),
        ),
        (
            "pathfinders finish what cruisers started, float stats",
            battle(&[(206, 60), (219, 2_000)], &[(204, 200)], 0.0),
            rules_variant(5),
        ),
        (
            // Colony ships (50) bounce off a large dome's current shield until cruisers (400 a
            // hit, 4 steps) have taken it under 5,000.
            "colony ships stop bouncing off stripped domes",
            battle(&[(206, 100), (208, 600)], &[(408, 3), (401, 40)], 0.0),
            rules_variant(1),
        ),
        (
            "colony ships on stripped domes, no steps",
            battle(&[(206, 100), (208, 600)], &[(408, 3), (401, 40)], 0.0),
            Rules {
                bounce: BounceRule::CurrentShield,
                shield_step: false,
                ..Rules::default()
            },
        ),
        (
            // 30 heavy fighters on 500 light fighters: every hit rolls, few shots per unit.
            "a few heavy fighters on many light fighters",
            battle(&[(205, 30)], &[(204, 500)], 0.0),
            rules_variant(7),
        ),
        (
            "deathstars wipe three fodder groups",
            battle(&[(214, 2)], &[(204, 60), (210, 40), (212, 30)], 0.0),
            d(),
        ),
        (
            "deathstars on three fodder groups, chains on dead targets",
            battle(&[(214, 2)], &[(204, 60), (210, 40), (212, 30)], 0.0),
            rules_variant(4),
        ),
        (
            "ACS, counted on both sides",
            Battle {
                attackers: vec![
                    fleet(0.0, &[(204, 900), (206, 40)]),
                    fleet(100.0, &[(205, 300)]),
                ],
                defenders: vec![
                    fleet(0.0, &[(207, 20), (401, 150)]),
                    fleet(50.0, &[(215, 10), (402, 80)]),
                ],
            },
            d(),
        ),
    ]
}

#[test]
#[ignore = "slow: run with --release"]
fn round_two_paths_have_the_reference_distribution() {
    let mut failures = Vec::new();
    let (mut fields, mut p_min) = (0, 1.0f64);
    for (i, (name, b, rules)) in round_two().into_iter().enumerate() {
        let (f, p, n) = compare(name, &b, &rules, 10_000, 700 + i as u64);
        eprintln!("{name}: smallest p {p:.2e}");
        failures.extend(f);
        fields += n;
        p_min = p_min.min(p);
    }
    eprintln!("{fields} fields, smallest p-value {p_min:.2e}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn chi2_p_matches_known_values() {
    // Upper-tail quantiles of the chi-square distribution.
    for (stat, df, want) in [
        (3.841_458_820_694_124, 1, 0.05),
        (18.307_038_053_275_146, 10, 0.05),
        (124.342_113_404_637_7, 100, 0.05),
        (0.454_936_423_119_572_8, 1, 0.5),
        (29.587_830_209_973_67, 10, 0.001),
    ] {
        let p = stats::chi2_p(stat, df);
        assert!((p - want).abs() < 1e-6, "chi2 {stat} df {df}: {p}");
    }
}

#[test]
fn two_sample_test_sees_a_small_shift() {
    // The test's power: a 0.25 sd shift in 3,000 runs a side is flagged, the same law isn't.
    let mut rng = Rng::new(1);
    let mut normal = |shift: f64| -> Vec<f64> {
        (0..3_000)
            .map(|_| {
                let s: f64 = (0..12).map(|_| rng.next_f64()).sum::<f64>() - 6.0;
                ((s + shift) * 10.0).round()
            })
            .collect()
    };
    let (a, b, c) = (normal(0.0), normal(0.0), normal(0.25));
    assert!(stats::two_sample(&a, &b).0 > 1e-3);
    assert!(stats::two_sample(&a, &c).0 < P_MIN);
    // Half of one value's mass moved to its neighbour.
    let d: Vec<f64> = (0..3_000).map(|i| (i % 10) as f64).collect();
    let e: Vec<f64> = (0..3_000)
        .map(|i| if i % 20 == 9 { 8.0 } else { (i % 10) as f64 })
        .collect();
    assert!(stats::two_sample(&d, &e).0 < P_MIN);
}
