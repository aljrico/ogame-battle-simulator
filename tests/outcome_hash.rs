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

/// (scenario, rules variant, hash of every outcome). Stage 5b changed every hash but the
/// instant battle's: the volley sampler draws its random numbers in a different order than
/// the per-unit engine, with the same outcome distribution ().
const EXPECTED: &[(&str, &str, u64)] = &[
    ("small", "default", 0x4ec9ef430e4ecc74),
    ("small", "no-steps", 0x15b5f1a9182b494c),
    ("small", "float-steps", 0x4ec9ef430e4ecc74),
    ("small", "float-classic", 0x33a56c4fdd07581a),
    ("mid", "default", 0x2beb96d611b02c7c),
    ("mid", "no-steps", 0xc48ac1c9ee52fe0b),
    ("mid", "float-steps", 0x4d142f2fed8980ad),
    ("mid", "float-classic", 0x66a170e484623233),
    ("huge", "default", 0x3d5c0be177a7a38c),
    ("huge", "no-steps", 0xdc1930160f4f7a17),
    ("huge", "float-steps", 0x3d5c0be177a7a38c),
    ("huge", "float-classic", 0xe784d223efe724dd),
    ("fodder", "default", 0xe750c39a3c2d498a),
    ("fodder", "no-steps", 0xe750c39a3c2d498a),
    ("fodder", "float-steps", 0xe750c39a3c2d498a),
    ("fodder", "float-classic", 0x3611f6b1662a7aeb),
    ("probes", "default", 0x3909e134b349c0b3),
    ("probes", "no-steps", 0x3909e134b349c0b3),
    ("probes", "float-steps", 0x10325766fb359b42),
    ("probes", "float-classic", 0x10325766fb359b42),
    ("mixed", "default", 0xeef33350b4861dba),
    ("mixed", "no-steps", 0xf6986f6e74a01889),
    ("mixed", "float-steps", 0x877b5ddc78396237),
    ("mixed", "float-classic", 0xfdba34e13e43f692),
    ("instant", "default", 0x47ec45f602ef52e4),
    ("instant", "no-steps", 0x47ec45f602ef52e4),
    ("instant", "float-steps", 0x47ec45f602ef52e4),
    ("instant", "float-classic", 0xbe140fb6265c4d5f),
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
