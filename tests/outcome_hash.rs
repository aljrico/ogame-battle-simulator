//! Pins every simulated outcome of the built-in scenarios, bit for bit, under the default
//! rules and the open-rule variants. A refactor of the hot loop that claims "outcomes
//! identical" is proven by this test, without the private corpus.
//!
//! If a rule change alters outcomes on purpose, the test prints the new table: paste it
//! over `EXPECTED` in the same commit, and say why in the commit message.

mod common;

use common::{reference, Fnv};
use ogame_battle_simulator::{
    scenarios, Battle, BounceRule, ExplosionCheck, Fleet, Outcome, Prepared, Rng, Rules, Simulator,
    Tech,
};

/// Probes with fractional shields against plasma turrets at +100%: under float stats the
/// probe shields are 0.02, the smallest shields any unit has.
fn probes() -> Battle {
    let t = Tech::new(100.0, 100.0, 100.0);
    Battle {
        attackers: vec![Fleet::new(t, &[(210, 600), (204, 40)])],
        defenders: vec![Fleet::new(t, &[(406, 100), (401, 50)])],
    }
}

/// Uneven tech on two attacking fleets (ACS) and the defender, so shield steps rarely equal
/// the damage, and shield-step leftovers are fractional.
fn mixed() -> Battle {
    Battle {
        attackers: vec![
            Fleet::new(
                Tech::new(210.0, 190.0, 230.0),
                &[(204, 3000), (205, 800), (206, 400), (207, 150), (202, 200)],
            ),
            Fleet::new(Tech::new(130.0, 170.0, 120.0), &[(204, 1500), (211, 60)]),
        ],
        defenders: vec![Fleet::new(
            Tech::new(170.0, 240.0, 150.0),
            &[
                (401, 2500),
                (402, 1500),
                (403, 300),
                (404, 40),
                (405, 120),
                (407, 1),
                (212, 400),
            ],
        )],
    }
}

/// Decided by instant calculation under the default rules.
fn instant() -> Battle {
    Battle {
        attackers: vec![Fleet::new(Tech::default(), &[(207, 2000)])],
        defenders: vec![Fleet::new(Tech::default(), &[(210, 1)])],
    }
}

fn variants() -> Vec<(&'static str, Rules)> {
    let d = Rules::default();
    vec![
        ("default", d.clone()),
        (
            "no-steps",
            Rules {
                shield_step: false,
                ..d.clone()
            },
        ),
        (
            "float-steps",
            Rules {
                integer_stats: false,
                ..d.clone()
            },
        ),
        (
            "float-classic",
            Rules {
                integer_stats: false,
                shield_step: false,
                bounce: BounceRule::CurrentShield,
                explosion: ExplosionCheck::HullDamageOnly,
                rapidfire_needs_living_target: false,
                instant_ratio: None,
                ..d
            },
        ),
    ]
}

/// (Scenario, rules variant, hash of every outcome). Stage 6 draws rapid-fire totals
/// and target occupancies in a new order; its round 2 also draws an explosion roll for every
/// shot of the branch-free loop, counts shots per unit before applying them, and marks
/// one-hit kills. The instant outcomes use the old stream.
const EXPECTED: &[(&str, &str, u64)] = &[
    ("small", "default", 0x5407e248a6800f11),
    ("small", "no-steps", 0xd4b052311955acf8),
    ("small", "float-steps", 0x5407e248a6800f11),
    ("small", "float-classic", 0x42a6b326d886d364),
    ("mid", "default", 0x845248cae80ca8d5),
    ("mid", "no-steps", 0xafe2d806cbfc6ea9),
    ("mid", "float-steps", 0x2ecf1ad2b8ba2757),
    ("mid", "float-classic", 0xacaf7edab08259c3),
    ("huge", "default", 0x39f5ed4735a88ac6),
    ("huge", "no-steps", 0x3ce4fad36ff268c5),
    ("huge", "float-steps", 0x39f5ed4735a88ac6),
    ("huge", "float-classic", 0x6da05a13a55356b4),
    ("fodder", "default", 0x3ba9fb1edeeab0b2),
    ("fodder", "no-steps", 0x2eb44247fa243090),
    ("fodder", "float-steps", 0x3ba9fb1edeeab0b2),
    ("fodder", "float-classic", 0xac92e311a919fc8a),
    ("probes", "default", 0xd0a93c35f0df8907),
    ("probes", "no-steps", 0xd0a93c35f0df8907),
    ("probes", "float-steps", 0x7dc8f61b5002d472),
    ("probes", "float-classic", 0x7dc8f61b5002d472),
    ("mixed", "default", 0xc4c2adc39e5ad6c3),
    ("mixed", "no-steps", 0xac7e60b80a390c8d),
    ("mixed", "float-steps", 0xd048d203c4fbeac0),
    ("mixed", "float-classic", 0x6b0063d2b76087ad),
    ("instant", "default", 0x47ec45f602ef52e4),
    ("instant", "no-steps", 0x47ec45f602ef52e4),
    ("instant", "float-steps", 0x47ec45f602ef52e4),
    ("instant", "float-classic", 0xc5a9a52cbfe4c72f),
];

/// The outcomes of the stage 4 per-unit engine (commit `4eb1b9a`), frozen.
const STAGE4: &[(&str, &str, u64)] = &[
    ("small", "default", 0x0c55166891dbcd71),
    ("small", "no-steps", 0x4746bd75f90ee204),
    ("small", "float-steps", 0x0c55166891dbcd71),
    ("small", "float-classic", 0x918a4efa6505fe7d),
    ("mid", "default", 0x0a788f91fddec311),
    ("mid", "no-steps", 0x5bb04e94a67a0d3c),
    ("mid", "float-steps", 0x009445d8c9a71b12),
    ("mid", "float-classic", 0x8f100085047d2df2),
    ("huge", "default", 0x3f2cd940ffac31a0),
    ("huge", "no-steps", 0x2e3f97c2fd236286),
    ("huge", "float-steps", 0x3f2cd940ffac31a0),
    ("huge", "float-classic", 0x0e57042c44741801),
    ("fodder", "default", 0x2b102aa9888ffe2b),
    ("fodder", "no-steps", 0x2b102aa9888ffe2b),
    ("fodder", "float-steps", 0x2b102aa9888ffe2b),
    ("fodder", "float-classic", 0xe9a081459f510507),
    ("probes", "default", 0xd5e9423768854343),
    ("probes", "no-steps", 0xd5e9423768854343),
    ("probes", "float-steps", 0x89d38ad1b25f0f19),
    ("probes", "float-classic", 0x89d38ad1b25f0f19),
    ("mixed", "default", 0x357b58d171659430),
    ("mixed", "no-steps", 0xd12a3d6648e6911b),
    ("mixed", "float-steps", 0x8273aeb86793afa3),
    ("mixed", "float-classic", 0x33344a4804055423),
    ("instant", "default", 0x47ec45f602ef52e4),
    ("instant", "no-steps", 0x47ec45f602ef52e4),
    ("instant", "float-steps", 0x47ec45f602ef52e4),
    ("instant", "float-classic", 0xb55764fa6174d232),
];

fn battles() -> Vec<(&'static str, Battle, u64)> {
    let mut battles: Vec<(&str, Battle, u64)> = scenarios::NAMES
        .iter()
        .map(|&n| {
            let runs = match n {
                "small" => 200,
                "mid" => 10,
                "huge" => 2,
                _ => 1,
            };
            (n, scenarios::by_name(n).unwrap(), runs)
        })
        .collect();
    battles.push(("probes", probes(), 50));
    battles.push(("mixed", mixed(), 20));
    battles.push(("instant", instant(), 5));
    assert!(Prepared::new(&instant(), &Rules::default())
        .unwrap()
        .instant()
        .is_some());
    battles
}

/// Hashes every pinned battle under every rule variant with `run`, and compares with
/// `expected`.
fn check(expected: &[(&str, &str, u64)], mut run: impl FnMut(&Prepared, &mut Rng) -> Outcome) {
    let mut got = Vec::new();
    for (name, battle, runs) in &battles() {
        for (label, rules) in variants() {
            let prep = Prepared::new(battle, &rules).unwrap();
            let mut h = Fnv::default();
            for i in 0..*runs {
                h.outcome(&run(&prep, &mut Rng::for_run(7, i)));
            }
            got.push((*name, label, h.0));
        }
    }
    let table: String = got
        .iter()
        .map(|(n, l, h)| format!("    ({n:?}, {l:?}, {h:#018x}),\n"))
        .collect();
    let same = got.len() == expected.len()
        && got
            .iter()
            .zip(expected)
            .all(|((n, l, h), (en, el, eh))| n == en && l == el && h == eh);
    assert!(
        same,
        "simulated outcomes changed. If that is intended (a rule change), replace the table \
         with:\n{table}"
    );
}

#[test]
fn outcomes_are_pinned() {
    // Traced, so the per-round kills are pinned too; the stream is the same.
    let mut sim = Simulator::traced();
    check(EXPECTED, |p, rng| sim.run(p, rng));
}

/// The reference engine reproduces every outcome of the stage 4 engine bit for bit: it is
/// the per-unit engine the production engine is checked against (`tests/properties.rs`).
#[test]
fn reference_engine_is_the_per_unit_engine() {
    check(STAGE4, |p, rng| reference::run(p, rng, true));
}
