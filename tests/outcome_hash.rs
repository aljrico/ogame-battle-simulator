//! Pins every simulated outcome of the built-in scenarios, bit for bit, under the default
//! rules and the open-rule variants. A refactor of the hot loop that claims "outcomes
//! identical" is proven by this test, without the private corpus.
//!
//! If a rule change alters outcomes on purpose, the test prints the new table: paste it
//! over `EXPECTED` in the same commit, and say why in the commit message.

use ogame_battle_simulator::{
    scenarios, Battle, BounceRule, ExplosionCheck, Fleet, Outcome, Prepared, Rng, Rules, Simulator,
    Tech, Winner,
};

/// FNV-1a, 64-bit: tiny and stable across Rust versions (`DefaultHasher` isn't).
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ x as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn u64(&mut self, x: u64) {
        self.bytes(&x.to_le_bytes());
    }
    fn f64(&mut self, x: f64) {
        self.u64(x.to_bits());
    }
    fn outcome(&mut self, o: &Outcome) {
        self.u64(match o.winner {
            Winner::Attacker => 0,
            Winner::Defender => 1,
            Winner::Draw => 2,
        });
        self.u64(o.rounds as u64);
        self.u64(o.instant as u64);
        for v in [&o.killed, &o.repaired, &o.round_killed] {
            self.u64(v.len() as u64);
            v.iter().for_each(|&x| self.u64(x));
        }
        for r in &o.round_stats {
            for s in [r.attacker, r.defender] {
                self.f64(s.strength);
                self.u64(s.hits);
                self.f64(s.absorbed);
            }
        }
    }
}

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

/// (scenario, rules variant, hash of every outcome).
const EXPECTED: &[(&str, &str, u64)] = &[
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

#[test]
fn outcomes_are_pinned() {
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

    let mut got = Vec::new();
    for (name, battle, runs) in &battles {
        for (label, rules) in variants() {
            let prep = Prepared::new(battle, &rules).unwrap();
            let mut h = Fnv::new();
            // Traced, so the per-round kills are pinned too; the stream is the same.
            let mut sim = Simulator::traced();
            for i in 0..*runs {
                h.outcome(&sim.run(&prep, &mut Rng::for_run(7, i)));
            }
            got.push((*name, label, h.0));
        }
    }
    let table: String = got
        .iter()
        .map(|(n, l, h)| format!("    ({n:?}, {l:?}, {h:#018x}),\n"))
        .collect();
    let same = got.len() == EXPECTED.len()
        && got
            .iter()
            .zip(EXPECTED)
            .all(|((n, l, h), (en, el, eh))| n == en && l == el && h == eh);
    assert!(
        same,
        "simulated outcomes changed. If that is intended (a rule change), replace EXPECTED \
         with:\n{table}"
    );
}
