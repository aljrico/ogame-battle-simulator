//! The per-unit reference engine: every unit is an array entry, every shot picks one at
//! random. This is the engine of stages 1–4 (its outcomes are pinned bit for bit in
//! `tests/outcome_hash.rs`), written for clarity rather than speed, from the public API only.
//! Section numbers refer to docs/RULES.md.

use ogame_battle_simulator::engine::rebuilt;
use ogame_battle_simulator::rng::chance_threshold;
use ogame_battle_simulator::{
    data, BounceRule, ExplosionCheck, Group, Outcome, Prepared, Rng, RoundSide, RoundStats, Rules,
    Side, Winner,
};

#[derive(Clone, Copy)]
struct Unit {
    group: usize,
    hull: f64,
    /// Shield steps lost this round (section 3.4), with shield steps on.
    steps: u32,
    /// Current shield, with shield steps off.
    shield: f64,
}

struct SideState {
    units: Vec<Unit>,
    alive_by_group: Vec<u64>,
    alive: usize,
}

impl SideState {
    fn new(groups: &[Group]) -> Self {
        let mut units = Vec::new();
        for (i, g) in groups.iter().enumerate() {
            for _ in 0..g.count {
                units.push(Unit {
                    group: i,
                    hull: g.hull,
                    steps: 0,
                    shield: g.shield,
                });
            }
        }
        SideState {
            alive: units.len(),
            alive_by_group: groups.iter().map(|g| g.count).collect(),
            units,
        }
    }

    /// End of round: the dead leave (section 3.7), the living keep their order and get
    /// their shields back (section 3.2).
    fn compact(&mut self, groups: &[Group]) {
        self.units.retain(|u| u.hull > 0.0);
        for u in &mut self.units {
            u.steps = 0;
            u.shield = groups[u.group].shield;
        }
    }
}

/// The shield of a unit of `g` that has lost `k` of its 100 steps.
fn stepped_shield(g: &Group, k: u32) -> f64 {
    if k == 0 {
        g.shield
    } else {
        g.shield * (100 - k) as f64 / 100.0
    }
}

pub fn rapidfire(shooter: u16, target: u16, rules: &Rules) -> u32 {
    let mut n = data::rapidfire(shooter, target);
    for &(a, b, m) in &rules.rapidfire_overrides {
        if a == shooter && b == target {
            n = m;
        }
    }
    n
}

/// Rapid-fire continuation thresholds `[shooter][target]` (section 3.6).
fn rf_table(shooters: &[Group], targets: &[Group], rules: &Rules) -> Vec<Vec<u64>> {
    shooters
        .iter()
        .map(|s| {
            targets
                .iter()
                .map(|t| match rapidfire(s.unit, t.unit, rules) {
                    n if n > 1 => chance_threshold((n - 1) as f64 / n as f64),
                    _ => 0,
                })
                .collect()
        })
        .collect()
}

/// One battle, as the stage 1–4 engine simulated it.
pub fn run(prep: &Prepared, rng: &mut Rng, trace: bool) -> Outcome {
    let groups = prep.groups();
    let mut killed = vec![0u64; groups.len()];
    let mut round_stats = Vec::new();
    let mut round_killed = Vec::new();
    let (na, nd) = (
        prep.total_units(Side::Attacker),
        prep.total_units(Side::Defender),
    );
    let (winner, rounds, instant) = if na == 0 || nd == 0 {
        let w = match (na > 0, nd > 0) {
            (true, false) => Winner::Attacker,
            (false, true) => Winner::Defender,
            _ => Winner::Draw,
        };
        (w, 0, false)
    } else if let Some(w) = prep.instant() {
        let loser = if w == Winner::Attacker {
            Side::Defender
        } else {
            Side::Attacker
        };
        for (k, g) in killed.iter_mut().zip(groups) {
            if g.side == loser {
                *k = g.count;
            }
        }
        (w, 1, true)
    } else {
        fight(
            prep,
            rng,
            trace,
            &mut killed,
            &mut round_stats,
            &mut round_killed,
        )
    };
    let u = &prep.rules().universe;
    let repaired = groups
        .iter()
        .zip(&killed)
        .map(|(g, &k)| {
            if g.side == Side::Defender && g.is_defense {
                rebuilt(k, u, rng)
            } else {
                0
            }
        })
        .collect();
    Outcome {
        winner,
        rounds,
        instant,
        killed,
        repaired,
        round_stats,
        round_killed,
    }
}

fn fight(
    prep: &Prepared,
    rng: &mut Rng,
    trace: bool,
    killed: &mut [u64],
    round_stats: &mut Vec<RoundStats>,
    round_killed: &mut Vec<u64>,
) -> (Winner, u8, bool) {
    let rules = prep.rules();
    let (ag, dg) = (prep.attacker_groups(), prep.defender_groups());
    let (rf_att, rf_def) = (rf_table(ag, dg, rules), rf_table(dg, ag, rules));
    let mut att = SideState::new(ag);
    let mut def = SideState::new(dg);
    let mut rounds = 0u8;
    while rounds < rules.max_rounds {
        rounds += 1;
        let mut stats = RoundStats::default();
        // Units destroyed this round still fire (section 3.3).
        let att_start = att.alive_by_group.clone();
        let def_start = def.alive_by_group.clone();
        stats.defender.absorbed = fire(
            &att_start,
            ag,
            &rf_att,
            &mut def,
            dg,
            rules,
            rng,
            &mut stats.attacker,
        );
        stats.attacker.absorbed = fire(
            &def_start,
            dg,
            &rf_def,
            &mut att,
            ag,
            rules,
            rng,
            &mut stats.defender,
        );
        if trace {
            for (start, side) in [(&att_start, &att), (&def_start, &def)] {
                round_killed.extend(start.iter().zip(&side.alive_by_group).map(|(s, a)| s - a));
            }
        }
        round_stats.push(stats);
        if att.alive == 0 || def.alive == 0 {
            break;
        }
        att.compact(ag);
        def.compact(dg);
    }
    for (k, (g, a)) in killed.iter_mut().zip(
        ag.iter()
            .zip(&att.alive_by_group)
            .chain(dg.iter().zip(&def.alive_by_group)),
    ) {
        *k = g.count - a;
    }
    let w = match (att.alive > 0, def.alive > 0) {
        (true, false) => Winner::Attacker,
        (false, true) => Winner::Defender,
        _ => Winner::Draw,
    };
    (w, rounds, false)
}

/// One side fires its round: shots and strength go to `stats`; returns what the targets'
/// shields absorbed.
#[allow(clippy::too_many_arguments)]
fn fire(
    shooters: &[u64],
    shooter_groups: &[Group],
    rf: &[Vec<u64>],
    targets: &mut SideState,
    target_groups: &[Group],
    rules: &Rules,
    rng: &mut Rng,
    stats: &mut RoundSide,
) -> f64 {
    let n_targets = targets.units.len() as u64;
    let needs_living = rules.rapidfire_needs_living_target;
    let mut absorbed = 0.0;
    for (g, &count) in shooters.iter().enumerate() {
        let dmg = shooter_groups[g].damage;
        for fired in 0..count {
            if needs_living && targets.alive == 0 {
                // Every unit still fires its first shot; nothing chains (section 3.6).
                let left = count - fired;
                stats.hits += left;
                stats.strength += left as f64 * dmg;
                break;
            }
            loop {
                stats.hits += 1;
                stats.strength += dmg;
                let t = rng.below(n_targets) as usize;
                let tg = targets.units[t].group;
                shot(t, dmg, targets, target_groups, rules, rng, &mut absorbed);
                if needs_living && targets.alive == 0 {
                    break;
                }
                let thr = rf[g][tg];
                if thr == 0 || rng.next_u64() >= thr {
                    break;
                }
            }
        }
    }
    absorbed
}

/// One shot at unit `t` (sections 3.4 and 3.5).
fn shot(
    t: usize,
    dmg: f64,
    targets: &mut SideState,
    target_groups: &[Group],
    rules: &Rules,
    rng: &mut Rng,
    absorbed: &mut f64,
) {
    let step = rules.shield_step;
    let unit = &mut targets.units[t];
    if unit.hull <= 0.0 || dmg <= 0.0 {
        return;
    }
    let g = &target_groups[unit.group];
    let shield = if step {
        stepped_shield(g, unit.steps)
    } else {
        unit.shield
    };
    let bounce_below = match rules.bounce {
        BounceRule::CurrentShield => shield * 0.01,
        BounceRule::MaxShield => g.shield * 0.01,
    };
    if dmg < bounce_below {
        *absorbed += dmg;
        return;
    }
    let hull_hit = dmg > shield;
    if hull_hit {
        *absorbed += shield;
        unit.steps = 100;
        unit.shield = 0.0;
        unit.hull -= dmg - shield;
    } else if step {
        *absorbed += dmg;
        let lost = (dmg * 100.0 / g.shield) as u32;
        unit.steps += lost.min(100 - unit.steps);
    } else {
        *absorbed += dmg;
        unit.shield = shield - dmg;
    }
    let rolls = rules.explosion == ExplosionCheck::EveryHit || hull_hit;
    let dead = if unit.hull <= 0.0 {
        true
    } else if rolls && unit.hull < g.hull * rules.explode_below {
        rng.next_f64() < 1.0 - unit.hull * (1.0 / g.hull)
    } else {
        false
    };
    if dead {
        unit.hull = 0.0;
        targets.alive -= 1;
        targets.alive_by_group[unit.group] -= 1;
    }
}
