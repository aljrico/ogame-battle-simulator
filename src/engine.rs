//! One battle, simulated shot by shot. Every rule here is specified in `docs/RULES.md`;
//! the section numbers in the comments point there.

use std::fmt;

use crate::data;
use crate::model::{Battle, BounceRule, ExplosionCheck, Rules, Universe};
use crate::rng::{chance_threshold, Rng};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Attacker,
    Defender,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Winner {
    Attacker,
    Defender,
    Draw,
}

impl Winner {
    pub fn as_str(self) -> &'static str {
        match self {
            Winner::Attacker => "attacker",
            Winner::Defender => "defender",
            Winner::Draw => "draw",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    UnknownUnit(u16),
    /// A side has more units than a `u64` (or, for the unit array, a `usize`) can count.
    TooManyUnits,
    /// A technology percentage or rule setting outside its valid range.
    InvalidInput(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownUnit(id) => write!(f, "unknown unit id {id}"),
            Error::TooManyUnits => write!(f, "too many units on one side"),
            Error::InvalidInput(what) => write!(f, "invalid input: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// All units of one type in one fleet, with stats after technology (section 2).
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub side: Side,
    /// Index of the fleet within its side.
    pub fleet: usize,
    pub unit: u16,
    pub count: u64,
    /// Damage per shot: weapon after tech, floored to an integer (sections 3.9 and 7).
    pub damage: f64,
    /// Weapon after tech, not floored. Used for the instant-calculation strength ratio.
    pub weapon: f64,
    /// Shield after tech.
    pub shield: f64,
    /// Starting hull: SI / 10 after armour tech (section 1).
    pub hull: f64,
    /// Build cost (metal, crystal, deuterium) of one unit.
    pub cost: [f64; 3],
    pub is_defense: bool,
    bounce_below: f64,
    explode_below_hull: f64,
    inv_hull: f64,
}

/// A battle turned into per-group stats and rapid-fire tables, ready to be simulated many
/// times. Building it is the only place that allocates per battle.
#[derive(Debug, Clone)]
pub struct Prepared {
    groups: Vec<Group>,
    n_attacker: usize,
    /// Rapid-fire continuation thresholds, `[shooter group][target group]`, side-local
    /// indices. `0` means no rapid fire.
    rf_att: Vec<u64>,
    rf_def: Vec<u64>,
    /// Per shooter group: whether any rapid-fire entry in its row is nonzero.
    chains_att: Vec<bool>,
    chains_def: Vec<bool>,
    /// Shield after `k` lost 1% steps, `[group × SHIELD_STEPS + k]`, side-local groups.
    shield_at_att: Vec<f64>,
    shield_at_def: Vec<f64>,
    instant: Option<Winner>,
    rules: Rules,
}

impl Prepared {
    pub fn new(battle: &Battle, rules: &Rules) -> Result<Self, Error> {
        check_rules(rules)?;
        let mut groups = Vec::new();
        let mut side_total = [0u64; 2];
        for (side, fleets) in [
            (Side::Attacker, &battle.attackers),
            (Side::Defender, &battle.defenders),
        ] {
            for (fi, fleet) in fleets.iter().enumerate() {
                // Firing order within a side: fleet by fleet, unit ids ascending (section 3.3).
                let mut units: Vec<(u16, u64)> = Vec::new();
                for &(id, n) in &fleet.units {
                    // Missiles can sit in a planet's inventory but never fight (section 3).
                    if data::is_missile(id) {
                        continue;
                    }
                    data::unit(id).ok_or(Error::UnknownUnit(id))?;
                    if n == 0 {
                        continue;
                    }
                    match units.iter_mut().find(|(u, _)| *u == id) {
                        Some((_, c)) => *c = c.checked_add(n).ok_or(Error::TooManyUnits)?,
                        None => units.push((id, n)),
                    }
                    let t = &mut side_total[side as usize];
                    *t = t.checked_add(n).ok_or(Error::TooManyUnits)?;
                }
                units.sort_unstable();
                // Section 2: stat × (100 + pct) / 100. Multiplying before dividing keeps whole
                // results exact: 50 × (1 + 130 / 100) is 114.99999999999999 in floating point
                // and would floor to 114, while 50 × 230 / 100 is exactly 115.
                let t = &fleet.tech;
                // -100% zeroes a stat; anything lower, or not finite, has no meaning.
                if [t.weapon, t.shield, t.armour]
                    .iter()
                    .any(|p| !p.is_finite() || *p < -100.0)
                {
                    return Err(Error::InvalidInput(
                        "tech percentages must be finite and at least -100",
                    ));
                }
                for (id, count) in units {
                    let s = data::unit(id).expect("checked above");
                    let weapon = s.weapon * (100.0 + t.weapon) / 100.0;
                    let (mut shield, mut hull) = (
                        s.shield * (100.0 + t.shield) / 100.0,
                        s.structural_integrity * (100.0 + t.armour) / 1000.0,
                    );
                    if rules.integer_stats {
                        shield = shield.floor();
                        hull = hull.floor().max(1.0);
                    }
                    // A unit with no hull would start alive and never die (tech is finite here).
                    if hull <= 0.0 {
                        return Err(Error::InvalidInput("armour leaves a unit with no hull"));
                    }
                    groups.push(Group {
                        side,
                        fleet: fi,
                        unit: id,
                        count,
                        damage: weapon.floor(),
                        weapon,
                        shield,
                        hull,
                        cost: [s.metal, s.crystal, s.deuterium],
                        is_defense: s.is_defense(),
                        bounce_below: shield * 0.01,
                        explode_below_hull: hull * rules.explode_below,
                        inv_hull: 1.0 / hull,
                    });
                }
            }
        }
        // The unit array of each side is materialized per run.
        if side_total.iter().any(|&n| usize::try_from(n).is_err()) {
            return Err(Error::TooManyUnits);
        }
        let n_attacker = groups
            .iter()
            .take_while(|g| g.side == Side::Attacker)
            .count();
        let (att, def) = groups.split_at(n_attacker);
        let rf_att = rf_table(att, def, rules);
        let rf_def = rf_table(def, att, rules);
        let chains = |rf: &[u64], nt: usize| -> Vec<bool> {
            rf.chunks(nt.max(1))
                .map(|row| row.iter().any(|&t| t > 0))
                .collect()
        };
        let chains_att = chains(&rf_att, def.len());
        let chains_def = chains(&rf_def, att.len());
        let instant = instant_winner(att, def, rules);
        let (shield_at_att, shield_at_def) = (shield_table(att), shield_table(def));
        Ok(Prepared {
            groups,
            n_attacker,
            rf_att,
            rf_def,
            chains_att,
            chains_def,
            shield_at_att,
            shield_at_def,
            instant,
            rules: rules.clone(),
        })
    }

    /// All groups: attackers first, then defenders. Outcome vectors use this order.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn attacker_groups(&self) -> &[Group] {
        &self.groups[..self.n_attacker]
    }

    pub fn defender_groups(&self) -> &[Group] {
        &self.groups[self.n_attacker..]
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether any unit of `side` has rapid fire against any unit type on the other side.
    /// If not, every unit fires exactly once a round.
    pub fn can_chain(&self, side: Side) -> bool {
        match side {
            Side::Attacker => self.chains_att.iter().any(|&c| c),
            Side::Defender => self.chains_def.iter().any(|&c| c),
        }
    }

    /// The instant-calculation winner if this battle is decided without rounds (section 3.8).
    pub fn instant(&self) -> Option<Winner> {
        self.instant
    }

    pub fn total_units(&self, side: Side) -> u64 {
        self.groups
            .iter()
            .filter(|g| g.side == side)
            .map(|g| g.count)
            .sum()
    }

    /// Total weapon strength of one side (unfloored weapon x count).
    pub fn strength(&self, side: Side) -> f64 {
        side_strength(match side {
            Side::Attacker => self.attacker_groups(),
            Side::Defender => self.defender_groups(),
        })
    }
}

/// Rule settings the engine can't run with: they would panic or invert a rule.
fn check_rules(rules: &Rules) -> Result<(), Error> {
    if rules
        .instant_ratio
        .is_some_and(|r| !r.is_finite() || r < 1.0)
    {
        return Err(Error::InvalidInput(
            "instant_ratio must be finite and at least 1",
        ));
    }
    if !(0.0..=1.0).contains(&rules.explode_below) {
        return Err(Error::InvalidInput("explode_below must be within 0..=1"));
    }
    let u = &rules.universe;
    if u.repair_pct > 100 || u.repair_spread_pct > 100 {
        return Err(Error::InvalidInput(
            "repair_pct and repair_spread_pct must be at most 100",
        ));
    }
    Ok(())
}

fn side_strength(groups: &[Group]) -> f64 {
    groups.iter().map(|g| g.weapon * g.count as f64).sum()
}

/// Rapid fire of `shooter` against `target`: the data table, then the rule overrides.
fn rapidfire(shooter: u16, target: u16, rules: &Rules) -> u32 {
    let mut n = data::rapidfire(shooter, target);
    for &(a, b, m) in &rules.rapidfire_overrides {
        if a == shooter && b == target {
            n = m;
        }
    }
    n
}

fn rf_table(shooters: &[Group], targets: &[Group], rules: &Rules) -> Vec<u64> {
    let mut t = Vec::with_capacity(shooters.len() * targets.len());
    for s in shooters {
        for g in targets {
            let n = rapidfire(s.unit, g.unit, rules);
            // Section 3.6: after a shot at this type, fire again with probability (n-1)/n.
            t.push(if n > 1 {
                chance_threshold((n - 1) as f64 / n as f64)
            } else {
                0
            });
        }
    }
    t
}

/// Section 3.4: a shield that has lost `k` of its 100 steps holds max × (100 − k) / 100,
/// computed directly so it is the correctly rounded value (whole whenever that is whole),
/// and exactly the maximum at `k = 0`.
fn shield_table(groups: &[Group]) -> Vec<f64> {
    let mut t = Vec::with_capacity(groups.len() * SHIELD_STEPS);
    for g in groups {
        t.push(g.shield);
        t.extend((1..=100).map(|k| g.shield * (100 - k) as f64 / 100.0));
        t.resize(t.len() + SHIELD_STEPS - 101, 0.0);
    }
    t
}

fn instant_winner(att: &[Group], def: &[Group], rules: &Rules) -> Option<Winner> {
    let ratio = rules.instant_ratio?;
    if att.is_empty() || def.is_empty() {
        return None;
    }
    let (a, d) = (side_strength(att), side_strength(def));
    let (winner, strong, weak) = if a >= d * ratio && a > 0.0 {
        (Winner::Attacker, att, def)
    } else if d >= a * ratio && d > 0.0 {
        (Winner::Defender, def, att)
    } else {
        return None;
    };
    // Extra conditions (section 3.8), all conservative: every weak unit type can be destroyed
    // at all, the strong side has enough shooters to reach every weak unit, and the weak side
    // cannot even bring one strong unit into explosion range in six rounds.
    // "Can be destroyed" is the most generous case for the strong side, without rapid fire:
    // every shot that doesn't bounce off the type lands on one unit of it, round after round.
    // If the hull damage that leaves over `max_rounds` can't push it into explosion range (or
    // to zero), no unit of that type can die and "the weaker side loses everything" is
    // impossible. Each type also needs `ratio × count` shots over the battle from shooters
    // that don't bounce off it.
    let rounds = rules.max_rounds as u64;
    let hurts = |s: &Group, w: &Group| s.damage > 0.0 && s.damage >= w.bounce_below;
    let reachable = weak.iter().all(|w| {
        let (mut concentrated, mut shooters) = (0.0, 0u64);
        for s in strong.iter().filter(|s| hurts(s, w)) {
            concentrated += s.damage * s.count as f64;
            shooters = shooters.saturating_add(s.count);
        }
        let hull_left = w.hull - (concentrated - w.shield).max(0.0) * rounds as f64;
        let destroyable = hull_left <= 0.0 || hull_left < w.explode_below_hull;
        // The shot margin (maximalcode's `WIPE_CERTAINTY_MARGIN`, the same 10^4 as the strength
        // ratio): with random targeting, shots pile up on some units and miss others, so
        // "one shot per unit" isn't enough to wipe a side. 100 plasma turrets fire 6 shots per
        // probe at 600 probes over 6 rounds, yet every simulated run ends in a draw, with
        // about 14% of the probes alive on average.
        destroyable && (shooters.saturating_mul(rounds) as f64) >= ratio * w.count as f64
    });
    let armed: u64 = strong
        .iter()
        .filter(|s| weak.iter().any(|w| hurts(s, w)))
        .map(|s| s.count)
        .fold(0, u64::saturating_add);
    let weak_units: u64 = weak.iter().map(|w| w.count).fold(0, u64::saturating_add);
    let max_rf = weak
        .iter()
        .flat_map(|w| {
            strong
                .iter()
                .map(move |s| rapidfire(w.unit, s.unit, rules) as f64)
        })
        .fold(1.0, f64::max);
    let weak_damage: f64 = weak.iter().map(|w| w.damage * w.count as f64).sum::<f64>()
        * max_rf
        * rules.max_rounds as f64;
    let min_strong_hull = strong.iter().map(|s| s.hull).fold(f64::INFINITY, f64::min);
    let harmless = weak_damage < (1.0 - rules.explode_below) * min_strong_hull;
    let enough_shots = (armed.saturating_mul(rounds) as f64) >= ratio * weak_units as f64;
    (reachable && harmless && enough_shots).then_some(winner)
}

/// What one side did in one round, as combat reports show it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RoundSide {
    /// Total damage of every shot fired (after flooring each shot).
    pub strength: f64,
    /// Shots fired, rapid fire included.
    pub hits: u64,
    /// Damage absorbed by this side's shields.
    pub absorbed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RoundStats {
    pub attacker: RoundSide,
    pub defender: RoundSide,
}

/// The result of one simulated battle.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub winner: Winner,
    /// Rounds fought: 0 if a side had no units, 1 for instant calculation.
    pub rounds: u8,
    /// Decided by instant calculation (section 3.8); `round_stats` is then empty.
    pub instant: bool,
    /// Units destroyed per group, in [`Prepared::groups`] order.
    pub killed: Vec<u64>,
    /// Destroyed defenses rebuilt after the battle, per group (section 4).
    pub repaired: Vec<u64>,
    pub round_stats: Vec<RoundStats>,
    /// Units destroyed per round and group: `round_killed[r * groups + g]`. Empty unless the
    /// simulator was built with [`Simulator::traced`].
    pub round_killed: Vec<u64>,
}

impl Outcome {
    /// Resource value (metal + crystal + deuterium) of one side's destroyed units, before
    /// any rebuild. This is what reports call "lost".
    pub fn lost_value(&self, prep: &Prepared, side: Side) -> f64 {
        prep.groups
            .iter()
            .zip(&self.killed)
            .filter(|(g, _)| g.side == side)
            .map(|(g, &k)| k as f64 * (g.cost[0] + g.cost[1] + g.cost[2]))
            .sum()
    }

    /// Debris field (metal, crystal, deuterium), section 4.
    ///
    /// Costs are summed first (whole numbers, exact in `f64` below 2^53) and the share is
    /// applied once per resource. A whole-percent share is applied as `sum × pct / 100`, which
    /// is exact: `0.7` itself isn't representable, and multiplying each group by it can land
    /// just under a 100,000 boundary and cost a point of moon chance.
    pub fn debris(&self, prep: &Prepared) -> [f64; 3] {
        let u = &prep.rules.universe;
        // Raw destroyed cost, [ships, defenses] × [metal, crystal, deuterium].
        let mut raw = [[0.0; 3]; 2];
        for (g, &k) in prep.groups.iter().zip(&self.killed) {
            for (r, c) in raw[g.is_defense as usize].iter_mut().zip(g.cost) {
                *r += k as f64 * c;
            }
        }
        let mut d = [0.0; 3];
        for (bucket, share) in raw.iter().zip([u.debris_ships, u.debris_defense]) {
            if share <= 0.0 {
                continue;
            }
            // `0.57 * 100.0` is 56.99999999999999, so snap to the whole percent it means.
            let pct = (share * 100.0).round();
            let whole = (share * 100.0 - pct).abs() < 1e-9;
            let apply = |x: f64| {
                if whole {
                    x * pct / 100.0
                } else {
                    x * share
                }
            };
            d[0] += apply(bucket[0]);
            d[1] += apply(bucket[1]);
            if u.debris_deuterium {
                d[2] += apply(bucket[2]);
            }
        }
        d
    }

    /// Moon chance in whole percent, section 4.
    pub fn moon_chance(&self, prep: &Prepared) -> u32 {
        let u = &prep.rules.universe;
        let total: f64 = self.debris(prep).iter().sum();
        ((total / u.moon_debris_per_pct).floor() as u32).min(u.moon_cap_pct)
    }
}

/// Entries per group in a shield table: 0 to 100 lost steps, padded to a power of two so
/// the index is a shift, not a multiply, on the path to every hit's shield.
const SHIELD_STEPS: usize = 128;

/// One unit in combat: 16 bytes, so a side of 100,000 units is 1.6 MB. Parallel Monte Carlo
/// on big battles is memory-bound: the 24-byte unit this replaced (with an `f64` shield and
/// a separate group) cost about 18% more cycles on the corpus at 12 threads (docs/PERF.md,
/// stage 4). The group and the shield steps share one index so that the shield is a single
/// load: split into two fields, the extra arithmetic cost 2–4% on one thread.
#[derive(Debug, Clone, Copy)]
struct Unit {
    hull: f64,
    /// `group × SHIELD_STEPS + steps`. Under shield steps (section 3.4), `steps` is the 1%
    /// steps of the shield lost this round, 0 to 100, and the shield is `shield_at[slot]`:
    /// exact, not a running difference. Without shield steps `steps` stays 0 and the shield
    /// is in `SideState::shields` instead.
    slot: u32,
}

impl Unit {
    #[inline(always)]
    fn group(self) -> usize {
        self.slot as usize / SHIELD_STEPS
    }
    #[inline(always)]
    fn steps(self) -> u32 {
        self.slot % SHIELD_STEPS as u32
    }
}

#[derive(Debug, Default, Clone)]
struct SideState {
    units: Vec<Unit>,
    /// Without shield steps only: each unit's current shield, parallel to `units`.
    shields: Vec<f64>,
    alive_by_group: Vec<u64>,
    alive: usize,
}

impl SideState {
    fn reset<const STEP: bool>(&mut self, groups: &[Group]) {
        self.units.clear();
        self.shields.clear();
        self.alive_by_group.clear();
        // One allocation of the final size. Growing by doubling costs a fresh, page-faulting
        // buffer per step in every new simulator, and Rayon builds close to one per run.
        // `Prepared::new` checked that the total fits a `usize`.
        let total = groups.iter().map(|g| g.count as usize).sum();
        self.units.reserve_exact(total);
        for (i, g) in groups.iter().enumerate() {
            self.units.extend(std::iter::repeat_n(
                Unit {
                    hull: g.hull,
                    slot: (i * SHIELD_STEPS) as u32,
                },
                g.count as usize,
            ));
            self.alive_by_group.push(g.count);
        }
        self.alive = self.units.len();
        if !STEP {
            self.shields.reserve_exact(total);
            self.refill_shields(groups);
        }
    }

    /// Without shield steps: every living unit's shield back to full, group by group.
    fn refill_shields(&mut self, groups: &[Group]) {
        self.shields.clear();
        for (g, &n) in groups.iter().zip(&self.alive_by_group) {
            self.shields
                .extend(std::iter::repeat_n(g.shield, n as usize));
        }
    }

    /// End of round: drop destroyed units (section 3.7) and regenerate shields for the next
    /// round (section 3.2). `start` holds the living count per group at the start of the
    /// round: `units` is laid out group by group (`reset` builds it that way and this keeps
    /// the order), so each group's units are the next `start[g]` entries. The loop is
    /// branch-free: every unit is written and the cursor only advances for living ones,
    /// which avoids a mispredicted branch per unit when deaths are random.
    fn compact<const STEP: bool>(&mut self, groups: &[Group], start: &[u64]) {
        let mut src = 0;
        let mut dst = 0;
        for (&n, &alive) in start.iter().zip(&self.alive_by_group) {
            let n = n as usize;
            if alive > 0 {
                for i in src..src + n {
                    let mut u = self.units[i];
                    u.slot -= u.steps();
                    let keep = u.hull > 0.0;
                    // dst <= i, so this never overwrites a unit not yet read.
                    self.units[dst] = u;
                    dst += keep as usize;
                }
            }
            src += n;
        }
        self.units.truncate(dst);
        debug_assert_eq!(dst, self.alive);
        if !STEP {
            self.refill_shields(groups);
        }
    }
}

/// Reusable scratch space for simulating one prepared battle many times.
#[derive(Debug, Default, Clone)]
pub struct Simulator {
    att: SideState,
    def: SideState,
    att_shooters: Vec<u64>,
    def_shooters: Vec<u64>,
    trace: bool,
}

impl Simulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// A simulator that also records the units destroyed per round and group
    /// ([`Outcome::round_killed`]). Same RNG stream and results as [`Simulator::new`].
    pub fn traced() -> Self {
        Simulator {
            trace: true,
            ..Self::default()
        }
    }

    /// Simulate one battle. The outcome depends only on `prep` and the RNG state.
    pub fn run(&mut self, prep: &Prepared, rng: &mut Rng) -> Outcome {
        let rules = &prep.rules;
        let mut killed = vec![0u64; prep.groups.len()];
        let mut round_stats = Vec::new();
        let mut round_killed = Vec::new();

        let n_att = prep.total_units(Side::Attacker);
        let n_def = prep.total_units(Side::Defender);
        let (winner, rounds, instant) = if n_att == 0 || n_def == 0 {
            // No combat: the side with units wins without a round (section 3).
            let w = if n_def == 0 && n_att > 0 {
                Winner::Attacker
            } else if n_att == 0 && n_def > 0 {
                Winner::Defender
            } else {
                Winner::Draw
            };
            (w, 0, false)
        } else if let Some(w) = prep.instant {
            let loser = if w == Winner::Attacker {
                Side::Defender
            } else {
                Side::Attacker
            };
            for (k, g) in killed.iter_mut().zip(&prep.groups) {
                if g.side == loser {
                    *k = g.count;
                }
            }
            (w, 1, true)
        } else if rules.shield_step {
            self.fight::<true>(prep, rng, &mut killed, &mut round_stats, &mut round_killed)
        } else {
            self.fight::<false>(prep, rng, &mut killed, &mut round_stats, &mut round_killed)
        };

        let repaired = repairs(prep, &killed, rng);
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

    /// The rounds of a battle that isn't decided without them. `STEP` is
    /// `Rules::shield_step`, made a constant so each variant gets its own hot loop.
    fn fight<const STEP: bool>(
        &mut self,
        prep: &Prepared,
        rng: &mut Rng,
        killed: &mut [u64],
        round_stats: &mut Vec<RoundStats>,
        round_killed: &mut Vec<u64>,
    ) -> (Winner, u8, bool) {
        let att_groups = prep.attacker_groups();
        let def_groups = prep.defender_groups();
        let rules = &prep.rules;
        self.att.reset::<STEP>(att_groups);
        self.def.reset::<STEP>(def_groups);
        let mut rounds = 0u8;
        while rounds < rules.max_rounds {
            rounds += 1;
            let mut stats = RoundStats::default();
            // Both sides fire at the state at the start of the round (section 3.3): a
            // unit destroyed in this round still fires, because it stays in the shooter
            // counts and only leaves at compaction.
            self.att_shooters.clone_from(&self.att.alive_by_group);
            self.def_shooters.clone_from(&self.def.alive_by_group);
            fire::<STEP>(
                &self.att_shooters,
                att_groups,
                &prep.rf_att,
                &prep.chains_att,
                &mut self.def,
                def_groups,
                &prep.shield_at_def,
                rules,
                rng,
                &mut stats.attacker,
                &mut stats.defender.absorbed,
            );
            fire::<STEP>(
                &self.def_shooters,
                def_groups,
                &prep.rf_def,
                &prep.chains_def,
                &mut self.att,
                att_groups,
                &prep.shield_at_att,
                rules,
                rng,
                &mut stats.defender,
                &mut stats.attacker.absorbed,
            );
            if self.trace {
                for (side, start) in [
                    (&self.att, &self.att_shooters),
                    (&self.def, &self.def_shooters),
                ] {
                    round_killed.extend(start.iter().zip(&side.alive_by_group).map(|(s, a)| s - a));
                }
            }
            round_stats.push(stats);
            // The result only needs the live counters, so the last round skips compaction.
            if self.att.alive == 0 || self.def.alive == 0 || rounds >= rules.max_rounds {
                break;
            }
            self.att.compact::<STEP>(att_groups, &self.att_shooters);
            self.def.compact::<STEP>(def_groups, &self.def_shooters);
        }
        for (i, k) in killed.iter_mut().enumerate() {
            *k = if i < prep.n_attacker {
                att_groups[i].count - self.att.alive_by_group[i]
            } else {
                let j = i - prep.n_attacker;
                def_groups[j].count - self.def.alive_by_group[j]
            };
        }
        let w = match (self.att.alive > 0, self.def.alive > 0) {
            (true, false) => Winner::Attacker,
            (false, true) => Winner::Defender,
            _ => Winner::Draw,
        };
        (w, rounds, false)
    }
}

/// Defense rebuild after the battle (section 4). Only the defender's defenses are rebuilt.
fn repairs(prep: &Prepared, killed: &[u64], rng: &mut Rng) -> Vec<u64> {
    let u = &prep.rules.universe;
    let mut out = vec![0u64; killed.len()];
    for (i, g) in prep.groups.iter().enumerate() {
        if g.side == Side::Defender && g.is_defense {
            out[i] = rebuilt(killed[i], u, rng);
        }
    }
    out
}

/// How many of `lost` destroyed defenses of one type are rebuilt (section 4). Draws from
/// `rng` only when something can be rebuilt.
pub fn rebuilt(lost: u64, u: &Universe, rng: &mut Rng) -> u64 {
    if lost == 0 || u.repair_pct == 0 {
        return 0;
    }
    if lost < u.repair_per_unit_below {
        let t = chance_threshold(u.repair_pct as f64 / 100.0);
        (0..lost).filter(|_| rng.next_u64() < t).count() as u64
    } else {
        let lo = u.repair_pct.saturating_sub(u.repair_spread_pct);
        let hi = (u.repair_pct + u.repair_spread_pct).min(100);
        let pct = lo as u64 + rng.below((hi - lo + 1) as u64);
        ((lost as f64 * pct as f64 / 100.0).round() as u64).min(lost)
    }
}

/// One side fires its round (sections 3.3 to 3.6).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn fire<const STEP: bool>(
    shooters: &[u64],
    shooter_groups: &[Group],
    rf: &[u64],
    chains: &[bool],
    targets: &mut SideState,
    target_groups: &[Group],
    shield_at: &[f64],
    rules: &Rules,
    rng: &mut Rng,
    stats: &mut RoundSide,
    target_absorbed: &mut f64,
) {
    let n_targets = targets.units.len() as u64;
    let nt = target_groups.len();
    let needs_living = rules.rapidfire_needs_living_target;
    let every_hit = rules.explosion == ExplosionCheck::EveryHit;
    let bounce_current = rules.bounce == BounceRule::CurrentShield;
    let mut absorbed = 0.0;
    for (g, &count) in shooters.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let dmg = shooter_groups[g].damage;
        let row = &rf[g * nt..(g + 1) * nt];
        let mut remaining = count;
        if !chains[g] {
            // No rapid fire against any target type: one shot per unit (same RNG draws).
            while remaining > 0 {
                if needs_living && targets.alive == 0 {
                    stats.hits += remaining;
                    stats.strength += remaining as f64 * dmg;
                    break;
                }
                remaining -= 1;
                stats.hits += 1;
                stats.strength += dmg;
                shot::<STEP>(
                    dmg,
                    targets,
                    target_groups,
                    shield_at,
                    n_targets,
                    every_hit,
                    bounce_current,
                    rng,
                    &mut absorbed,
                );
            }
            continue;
        }
        while remaining > 0 {
            if needs_living && targets.alive == 0 {
                // Every unit fires its first shot even at a wiped-out side; nothing chains.
                stats.hits += remaining;
                stats.strength += remaining as f64 * dmg;
                break;
            }
            remaining -= 1;
            loop {
                stats.hits += 1;
                stats.strength += dmg;
                let tg = shot::<STEP>(
                    dmg,
                    targets,
                    target_groups,
                    shield_at,
                    n_targets,
                    every_hit,
                    bounce_current,
                    rng,
                    &mut absorbed,
                );
                if needs_living && targets.alive == 0 {
                    break;
                }
                let thr = row[tg];
                if thr == 0 || rng.next_u64() >= thr {
                    break;
                }
            }
        }
    }
    *target_absorbed += absorbed;
}

/// One shot at a uniformly random unit (sections 3.4 and 3.5). Returns the target's group.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn shot<const STEP: bool>(
    dmg: f64,
    targets: &mut SideState,
    target_groups: &[Group],
    shield_at: &[f64],
    n_targets: u64,
    every_hit: bool,
    bounce_current: bool,
    rng: &mut Rng,
    absorbed: &mut f64,
) -> usize {
    let t = rng.below(n_targets) as usize;
    let unit = &mut targets.units[t];
    let tg = unit.group();
    if unit.hull > 0.0 && dmg > 0.0 {
        let tgrp = &target_groups[tg];
        let shield = if STEP {
            shield_at[unit.slot as usize]
        } else {
            targets.shields[t]
        };
        let bounce_below = if bounce_current {
            shield * 0.01
        } else {
            tgrp.bounce_below
        };
        if dmg < bounce_below {
            // Section 3.4: the shot bounces; the shield takes it without loss.
            *absorbed += dmg;
        } else {
            let hull_hit = dmg > shield;
            if hull_hit {
                *absorbed += shield;
                if STEP {
                    unit.slot += 100 - unit.steps();
                } else {
                    targets.shields[t] = 0.0;
                }
                unit.hull -= dmg - shield;
            } else if STEP {
                // Section 3.4: the shield loses whole 1% steps of its maximum, while the
                // report credits the full damage as absorbed. dmg × 100 / max is exact for
                // whole stats, so a hit of exactly k% loses exactly k steps. Here max > 0,
                // because a hit on a zero shield always reaches the hull.
                *absorbed += dmg;
                // `as u32` floors this non-negative quotient (and saturates).
                let lost = (dmg * 100.0 / tgrp.shield) as u32;
                let steps = unit.steps();
                unit.slot += lost.min(100 - steps);
            } else {
                *absorbed += dmg;
                targets.shields[t] = shield - dmg;
            }
            let dead = if unit.hull <= 0.0 {
                true
            } else if (every_hit || hull_hit) && unit.hull < tgrp.explode_below_hull {
                // Section 3.5: explodes with probability 1 - hull / starting hull.
                rng.next_f64() < 1.0 - unit.hull * tgrp.inv_hull
            } else {
                false
            };
            if dead {
                unit.hull = 0.0;
                targets.alive -= 1;
                targets.alive_by_group[tg] -= 1;
            }
        }
    }
    tg
}

/// Simulate one battle with a fresh simulator. For many runs, reuse a [`Simulator`].
pub fn simulate(prep: &Prepared, seed: u64) -> Outcome {
    Simulator::new().run(prep, &mut Rng::new(seed))
}

/// Unit stats for an id, re-exported for convenience.
pub fn unit_name(id: u16) -> &'static str {
    data::unit(id).map(|u| u.name).unwrap_or("?")
}
