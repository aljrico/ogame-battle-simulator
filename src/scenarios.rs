//! Synthetic battles used by the benchmarks and for profiling (`obs --scenario NAME`). They
//! are made up, shaped like the fights in the corpus, and don't depend on any fixture.

use crate::model::{Battle, Fleet, Tech};

fn tech() -> Tech {
    Tech::new(200.0, 200.0, 200.0)
}

/// A small raid: ~460 attackers against ~210 defenses, decided in 1-2 rounds.
pub fn small() -> Battle {
    Battle {
        attackers: vec![Fleet::new(tech(), &[(203, 400), (211, 60)])],
        defenders: vec![Fleet::new(
            tech(),
            &[(401, 100), (402, 100), (403, 10), (404, 2)],
        )],
    }
}

/// A mid-size fleet fight: ~5,700 mixed ships against ~10,000 ships and defenses.
pub fn mid() -> Battle {
    Battle {
        attackers: vec![Fleet::new(
            tech(),
            &[
                (204, 1000),
                (205, 500),
                (206, 2000),
                (207, 1000),
                (213, 200),
                (215, 500),
                (218, 100),
                (210, 400),
            ],
        )],
        defenders: vec![Fleet::new(
            tech(),
            &[
                (204, 900),
                (206, 300),
                (207, 200),
                (212, 400),
                (401, 5000),
                (402, 2500),
                (403, 400),
                (404, 150),
                (405, 300),
                (406, 100),
                (407, 1),
                (408, 1),
            ],
        )],
    }
}

/// A huge battle: 100,000 ships against 100,000 ships and defenses, several rounds.
pub fn huge() -> Battle {
    Battle {
        attackers: vec![Fleet::new(
            tech(),
            &[(206, 40_000), (207, 30_000), (215, 20_000), (213, 10_000)],
        )],
        defenders: vec![Fleet::new(
            tech(),
            &[
                (204, 20_000),
                (207, 10_000),
                (401, 40_000),
                (402, 20_000),
                (403, 5_000),
                (404, 3_000),
                (406, 2_000),
            ],
        )],
    }
}

/// A fodder-heavy battle shaped like the fights that dominate corpus simulation time: a
/// large fleet against an even larger swarm of solar satellites and crawlers behind rocket
/// launchers and lasers, 5 rounds. Most shots kill fodder outright, so under 2% of shots roll
/// for an explosion (13% in `huge`), about a third roll for rapid fire and a fifth land on
/// units already destroyed. Its 413,000 units are twice `huge`'s, so it shows the memory
/// effects that `huge` hides when every core runs at once.
pub fn fodder() -> Battle {
    Battle {
        attackers: vec![Fleet::new(
            tech(),
            &[
                (206, 5_000),
                (207, 20_000),
                (213, 3_000),
                (214, 20),
                (215, 25_000),
            ],
        )],
        defenders: vec![Fleet::new(
            tech(),
            &[(212, 150_000), (217, 120_000), (401, 60_000), (402, 30_000)],
        )],
    }
}

/// All scenarios by name.
pub fn by_name(name: &str) -> Option<Battle> {
    match name {
        "small" => Some(small()),
        "mid" => Some(mid()),
        "huge" => Some(huge()),
        "fodder" => Some(fodder()),
        _ => None,
    }
}

pub const NAMES: [&str; 4] = ["small", "mid", "huge", "fodder"];
