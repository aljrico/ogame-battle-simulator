//! One battle, simulated shot by shot. Every rule here is specified in `docs/RULES.md`;
//! the section numbers in the comments point there.

use std::fmt;

use crate::data;
use crate::model::{Battle, BounceRule, ExplosionCheck, Rules, Universe};
use crate::rng::{chance_threshold, Rng};
use crate::sample;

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
    /// The attackers firing at the defenders, and the defenders at the attackers.
    att_fire: Volley,
    def_fire: Volley,
    /// Per group, side-local: the shield after `k` lost 1% steps (section 3.4).
    shield_at_att: Vec<ShieldTable>,
    shield_at_def: Vec<ShieldTable>,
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
                    // A finite percentage can still overflow the stat: at +1e308% the shield
                    // is infinite and its table (inf × 0) would hold NaN.
                    if !(weapon.is_finite() && shield.is_finite() && hull.is_finite()) {
                        return Err(Error::InvalidInput("tech percentage overflows a stat"));
                    }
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
        let (shield_at_att, shield_at_def) = (shield_table(att), shield_table(def));
        let att_fire = Volley::new(att, def, &shield_at_def, rules);
        let def_fire = Volley::new(def, att, &shield_at_att, rules);
        let instant = instant_winner(att, def, rules);
        Ok(Prepared {
            groups,
            n_attacker,
            att_fire,
            def_fire,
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
            Side::Attacker => self.att_fire.chains.iter().any(|&c| c),
            Side::Defender => self.def_fire.chains.iter().any(|&c| c),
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
    // NaN fails `contains`, so a NaN share can't reach `Outcome::debris`.
    if !(0.0..=1.0).contains(&u.debris_ships) || !(0.0..=1.0).contains(&u.debris_defense) {
        return Err(Error::InvalidInput("debris shares must be within 0..=1"));
    }
    if !(u.moon_debris_per_pct.is_finite() && u.moon_debris_per_pct > 0.0) {
        return Err(Error::InvalidInput(
            "moon_debris_per_pct must be finite and above 0",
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

/// Shield after `k` lost 1% steps, `k` = 0 to 100 (padded to a power of two).
type ShieldTable = [f64; SHIELD_STEPS];

/// Section 3.4: a shield that has lost `k` of its 100 steps holds max × (100 − k) / 100,
/// computed directly so it is the correctly rounded value (whole whenever that is whole),
/// and exactly the maximum at `k = 0`.
fn shield_table(groups: &[Group]) -> Vec<ShieldTable> {
    groups
        .iter()
        .map(|g| {
            let mut t = [0.0; SHIELD_STEPS];
            t[0] = g.shield;
            for (k, s) in t.iter_mut().enumerate().take(101).skip(1) {
                *s = g.shield * (100 - k) as f64 / 100.0;
            }
            t
        })
        .collect()
}

/// One side firing at the other: what every shooter group's shot does to every target group
/// that depends only on the two groups, computed once per battle.
#[derive(Debug, Clone)]
struct Volley {
    /// `[shooter group × target groups + target group]`, side-local indices.
    pairs: Vec<Pair>,
    /// Per shooter group: whether any target type gives it rapid fire.
    chains: Vec<bool>,
}

#[derive(Debug, Clone, Copy)]
struct Pair {
    /// Section 3.6: after a shot at this type the shooter fires again with this probability,
    /// (n − 1) / n for rapid fire n (0: no rapid fire).
    rf: f64,
    /// Section 3.4: the shield steps a hit takes when the shield absorbs all of it,
    /// floor(damage × 100 / max shield).
    lost: u64,
    /// Every hit on a living unit bounces whatever its state: no damage, or (bouncing off the
    /// maximum shield) less than 1% of it.
    always_bounces: bool,
    /// The hit on a fresh unit (full hull and shield): what its shield absorbs, what happens
    /// to it, the state it is left in if it survives, and its explosion probability if it rolls.
    fresh_absorbed: f64,
    fresh: Hit,
    fresh_after: Unit,
    fresh_explodes: f64,
}

impl Volley {
    fn new(shooters: &[Group], targets: &[Group], shields: &[ShieldTable], rules: &Rules) -> Self {
        let mut pairs = Vec::with_capacity(shooters.len() * targets.len());
        for s in shooters {
            for (g, table) in targets.iter().zip(shields) {
                let n = rapidfire(s.unit, g.unit, rules);
                let rf = if n > 1 {
                    (n - 1) as f64 / n as f64
                } else {
                    0.0
                };
                // `as u64` floors this non-negative quotient (and saturates); with a zero shield
                // every hit reaches the hull, so `lost` is never used.
                let lost = (s.damage * 100.0 / g.shield) as u64;
                let mut after = Unit::fresh(g, rules.shield_step);
                let mut fresh_absorbed = 0.0;
                let fresh = if rules.shield_step {
                    hit::<true>(
                        &mut after,
                        s.damage,
                        lost,
                        g,
                        table,
                        rules,
                        &mut fresh_absorbed,
                    )
                } else {
                    hit::<false>(
                        &mut after,
                        s.damage,
                        lost,
                        g,
                        table,
                        rules,
                        &mut fresh_absorbed,
                    )
                };
                pairs.push(Pair {
                    rf,
                    lost,
                    always_bounces: s.damage <= 0.0
                        || (rules.bounce == BounceRule::MaxShield && s.damage < g.bounce_below),
                    fresh_absorbed,
                    fresh,
                    fresh_after: after,
                    fresh_explodes: 1.0 - after.hull * g.inv_hull,
                });
            }
        }
        let chains = pairs
            .chunks(targets.len().max(1))
            .map(|row| row.iter().any(|p| p.rf > 0.0))
            .collect();
        Volley { pairs, chains }
    }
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

/// Entries per group in a shield table: 0 to 100 lost steps, padded to a power of two.
const SHIELD_STEPS: usize = 128;

/// A unit whose state differs from a fresh one of its group: damaged hull, or a shield hit
/// this round. Fresh units are not stored, only counted (see [`GroupState`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Unit {
    hull: f64,
    /// With shield steps (section 3.4): the 1% steps of the shield lost this round, 0 to 100,
    /// read through the group's [`ShieldTable`]. Without: the current shield's bits.
    shield: u64,
}

impl Unit {
    fn fresh(g: &Group, step: bool) -> Self {
        Unit {
            hull: g.hull,
            shield: if step { 0 } else { g.shield.to_bits() },
        }
    }
}

/// What a hit did to a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    /// Nothing changed: the shot bounced (section 3.4), or it does no damage.
    Unchanged,
    /// The unit survives in a new state.
    Damaged,
    Destroyed,
    /// Its hull is in explosion range (section 3.5): it explodes with probability
    /// 1 − hull / starting hull, and otherwise survives in its new state.
    Rolls,
}

/// One group's units, stored by state rather than one entry per unit.
///
/// Every shot picks a uniformly random unit among those alive at the start of the round
/// (section 3.3), so only the multiset of unit states matters, not which unit is which. The
/// `start` units alive at the start of the round are the group's target slots, in three runs:
/// `hit` units in a non-fresh state (each with an entry in `units[base..]`), then `dead` units
/// destroyed this round, then fresh units (full hull and shield), which are all alike and only
/// counted. A hit moves a unit between runs, which relabels units but never changes what a
/// uniformly random shot can hit, so outcomes keep the per-unit engine's distribution
/// (docs/PERF.md, stage 5b). Fodder that dies to its first hit never touches memory.
#[derive(Debug, Default, Clone, Copy)]
struct GroupState {
    start: u64,
    hit: u64,
    dead: u64,
    alive: u64,
    /// This group's entries are `units[base..base + count]`.
    base: usize,
}

#[derive(Debug, Default, Clone)]
struct SideState {
    groups: Vec<GroupState>,
    alive: u64,
    /// Units alive at the start of the round, per group: this round's shooters.
    start: Vec<u64>,
    units: Vec<Unit>,
}

impl SideState {
    fn reset(&mut self, groups: &[Group]) {
        self.groups.clear();
        // `Prepared::new` checked that the total fits.
        let mut base = 0;
        for g in groups {
            self.groups.push(GroupState {
                alive: g.count,
                base,
                ..GroupState::default()
            });
            base += g.count as usize;
        }
        self.alive = groups.iter().map(|g| g.count).sum();
        // Entries are written before they are read, so a reused array needs no clearing.
        if self.units.len() < base {
            self.units.resize(base, Unit::default());
        }
    }

    /// Start of a round: every living unit becomes a shooter and a target slot.
    fn begin_round(&mut self) {
        self.start.clear();
        for s in &mut self.groups {
            s.start = s.alive;
            s.dead = 0;
            self.start.push(s.alive);
        }
    }

    /// End of round: the destroyed leave (section 3.7) and shields regenerate (section 3.2).
    /// A unit whose hull was never touched is fresh again and goes back to the count.
    fn end_round<const STEP: bool>(&mut self, groups: &[Group]) {
        for (s, g) in self.groups.iter_mut().zip(groups) {
            let full = Unit::fresh(g, STEP).shield;
            let mut kept = s.base;
            for i in s.base..s.base + s.hit as usize {
                let mut u = self.units[i];
                u.shield = full;
                self.units[kept] = u;
                kept += (u.hull < g.hull) as usize;
            }
            s.hit = (kept - s.base) as u64;
        }
    }
}

/// Per-volley scratch: shots per target group, split into the shots after which the shooter
/// stopped and those after which rapid fire made it fire again (section 3.6), and the shot
/// that destroyed each group's last unit.
#[derive(Debug, Default, Clone)]
struct VolleyScratch {
    stops: Vec<u64>,
    conts: Vec<u64>,
    wiped_at: Vec<u64>,
    weights: Vec<f64>,
    /// Shots per group in one generation of a rapid-fire volley, or cells left to place.
    left: Vec<u64>,
    /// Per group, the shots still to place before (or after) its wiping one.
    marks: Vec<u64>,
}

/// Reusable scratch space for simulating one prepared battle many times.
#[derive(Debug, Default, Clone)]
pub struct Simulator {
    att: SideState,
    def: SideState,
    volley: VolleyScratch,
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
        self.att.reset(att_groups);
        self.def.reset(def_groups);
        let mut rounds = 0u8;
        while rounds < rules.max_rounds {
            rounds += 1;
            let mut stats = RoundStats::default();
            // Both sides fire at the state at the start of the round (section 3.3): a unit
            // destroyed in this round still fires, because the shooters are the start counts.
            self.att.begin_round();
            self.def.begin_round();
            stats.defender.absorbed = fire::<STEP>(
                &self.att.start,
                att_groups,
                &prep.att_fire,
                &mut self.def,
                def_groups,
                &prep.shield_at_def,
                rules,
                rng,
                &mut self.volley,
                &mut stats.attacker,
            );
            stats.attacker.absorbed = fire::<STEP>(
                &self.def.start,
                def_groups,
                &prep.def_fire,
                &mut self.att,
                att_groups,
                &prep.shield_at_att,
                rules,
                rng,
                &mut self.volley,
                &mut stats.defender,
            );
            if self.trace {
                for side in [&self.att, &self.def] {
                    round_killed.extend(side.groups.iter().map(|s| s.start - s.alive));
                }
            }
            round_stats.push(stats);
            // The result only needs the live counters, so the last round skips the cleanup.
            if self.att.alive == 0 || self.def.alive == 0 || rounds >= rules.max_rounds {
                break;
            }
            self.att.end_round::<STEP>(att_groups);
            self.def.end_round::<STEP>(def_groups);
        }
        let alive = self
            .att
            .groups
            .iter()
            .chain(&self.def.groups)
            .map(|s| s.alive);
        for ((k, g), a) in killed.iter_mut().zip(&prep.groups).zip(alive) {
            *k = g.count - a;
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

/// One side fires its round (sections 3.3 to 3.6), one shooter group (a volley) at a time.
/// Returns what the targets' shields absorbed.
///
/// A volley isn't simulated shot by shot. Each shot picks a uniformly random target slot and,
/// with rapid fire, chains with a probability set by the type it hit (section 3.6), whatever
/// that target's state. So how many of the volley's shots land on each target group, and how
/// many of those chain, follows a law that only depends on the slot counts: multinomial for
/// shooters without rapid fire, and a branching process (see [`chain_counts`]) for those with
/// it. Target groups don't interact, so each then takes its shots in one tight loop
/// ([`take_shots`]). The only thing that depends on the order of shots across groups is the
/// rule that rapid fire stops once the enemy side is wiped out: it changes nothing but the shot
/// count, which [`hits_until_wipe`] reconstructs exactly.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn fire<const STEP: bool>(
    shooters: &[u64],
    shooter_groups: &[Group],
    volley: &Volley,
    targets: &mut SideState,
    target_groups: &[Group],
    shields: &[ShieldTable],
    rules: &Rules,
    rng: &mut Rng,
    scratch: &mut VolleyScratch,
    stats: &mut RoundSide,
) -> f64 {
    let nt = target_groups.len();
    let needs_living = rules.rapidfire_needs_living_target;
    let mut absorbed = 0.0;
    scratch.stops.resize(nt, 0);
    scratch.conts.resize(nt, 0);
    scratch.wiped_at.resize(nt, 0);
    scratch.weights.resize(nt, 0.0);
    for (i, &count) in shooters.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let dmg = shooter_groups[i].damage;
        let row = &volley.pairs[i * nt..(i + 1) * nt];
        let shots = if needs_living && targets.alive == 0 {
            // Every unit fires its first shot even at a wiped-out side; nothing chains.
            count
        } else {
            let chains = volley.chains[i];
            if chains {
                chain_counts(count, row, targets, rng, scratch);
            } else {
                for (w, s) in scratch.weights.iter_mut().zip(&targets.groups) {
                    *w = s.start as f64;
                }
                sample::multinomial(rng, count, &scratch.weights, &mut scratch.stops);
                scratch.conts.fill(0);
            }
            for g in 0..nt {
                let n = scratch.stops[g] + scratch.conts[g];
                scratch.wiped_at[g] = if n == 0 {
                    0
                } else {
                    take_shots::<STEP>(
                        n,
                        dmg,
                        &row[g],
                        &mut targets.groups[g],
                        &mut targets.units,
                        &target_groups[g],
                        &shields[g],
                        rules,
                        rng,
                        &mut absorbed,
                    )
                };
            }
            targets.alive = targets.groups.iter().map(|s| s.alive).sum();
            let drawn = count + scratch.conts.iter().sum::<u64>();
            if chains && needs_living && targets.alive == 0 {
                hits_until_wipe(count, rng, scratch)
            } else {
                drawn
            }
        };
        stats.hits += shots;
        // Damage is whole, so this is exactly the sum of every shot's damage.
        stats.strength += shots as f64 * dmg;
    }
    absorbed
}

/// A rapid-fire volley of `count` units (section 3.6): fills `scratch.stops[g]` and
/// `scratch.conts[g]` with the shots that land on target group `g` and after which the shooter
/// stops or fires again. Each shot is an independent draw over the 2 × groups cells (group g,
/// chains or not) with probabilities q_g (1 − p_g) and q_g p_g, where q_g is g's share of the
/// target slots and p_g the rapid-fire continuation; the volley ends with its `count`-th stop.
/// Two exact ways to count the cells, picked by cost:
/// - per unit: the chained shots before each unit stops are geometric with the stop
///   probability s = Σ q_g (1 − p_g); summed over units, then split over the cells.
/// - by generation: the first shot of every unit, then the shots chained off those, and so
///   on; each generation is a multinomial over groups and a binomial per group for what chains.
fn chain_counts(
    count: u64,
    row: &[Pair],
    targets: &SideState,
    rng: &mut Rng,
    scratch: &mut VolleyScratch,
) {
    let slots: u64 = targets.groups.iter().map(|s| s.start).sum();
    let chain: f64 = targets
        .groups
        .iter()
        .zip(row)
        .map(|(s, p)| s.start as f64 * p.rf)
        .sum::<f64>()
        / slots as f64;
    // Expected generations until the chains die out, against one geometric per unit.
    let generations = 1.0 + libm::log(count as f64 + 1.0) / -libm::log(chain.max(1e-300));
    if (count as f64) < generations * row.len() as f64 * 4.0 {
        chains_by_unit(count, 1.0 - chain, row, targets, rng, scratch);
    } else {
        chains_by_generation(count, row, targets, rng, scratch);
    }
}

/// [`chain_counts`] with one geometric per unit; `stop` is the probability that a shot ends
/// its unit's chain.
fn chains_by_unit(
    count: u64,
    stop: f64,
    row: &[Pair],
    targets: &SideState,
    rng: &mut Rng,
    scratch: &mut VolleyScratch,
) {
    let chained = sample::geometric_sum(rng, count, stop);
    for ((w, s), p) in scratch.weights.iter_mut().zip(&targets.groups).zip(row) {
        *w = s.start as f64 * (1.0 - p.rf);
    }
    sample::multinomial(rng, count, &scratch.weights, &mut scratch.stops);
    for ((w, s), p) in scratch.weights.iter_mut().zip(&targets.groups).zip(row) {
        *w = s.start as f64 * p.rf;
    }
    sample::multinomial(rng, chained, &scratch.weights, &mut scratch.conts);
}

/// [`chain_counts`] one generation of shots at a time.
fn chains_by_generation(
    count: u64,
    row: &[Pair],
    targets: &SideState,
    rng: &mut Rng,
    scratch: &mut VolleyScratch,
) {
    scratch.stops.fill(0);
    scratch.conts.fill(0);
    for (w, s) in scratch.weights.iter_mut().zip(&targets.groups) {
        *w = s.start as f64;
    }
    let mut wave = count;
    let split = &mut scratch.left;
    split.resize(row.len(), 0);
    while wave > 0 {
        sample::multinomial(rng, wave, &scratch.weights, split);
        wave = 0;
        for (g, &k) in split.iter().enumerate() {
            let again = sample::binomial(rng, k, row[g].rf);
            scratch.conts[g] += again;
            scratch.stops[g] += k - again;
            wave += again;
        }
    }
}

/// The shots a rapid-fire volley fired when it wiped out the enemy side (section 3.6). At the
/// shot that destroys the last living target the current unit's chain stops, and every unit
/// that hadn't fired yet fires once, at nothing. So the volley fired `count` first shots plus
/// the chained shots before that wiping shot.
///
/// The cells of the volley (group, chained or not) were drawn without that rule, as if the
/// chains ran on; that only adds shots after the wipe, which hit dead units and change nothing.
/// In firing order the shots are a uniformly random arrangement of the drawn cells that ends
/// with a stop (every arrangement of the same cells is equally likely). Each group took its
/// shots in that order and lost its last unit at its `wiped_at`-th one, so the wiping shot is
/// the latest of those. This draws the arrangement one position at a time, from whichever end
/// is likely nearer to it, until it is found.
fn hits_until_wipe(count: u64, rng: &mut Rng, scratch: &mut VolleyScratch) -> u64 {
    let VolleyScratch {
        stops,
        conts,
        wiped_at,
        left,
        marks,
        ..
    } = scratch;
    let n = stops.len();
    // `left` holds the cells not yet placed: stops then chained shots, per group.
    left.clear();
    left.extend_from_slice(stops);
    left.extend_from_slice(conts);
    let draw = |left: &mut Vec<u64>, pool: u64, rng: &mut Rng, cells: usize| -> usize {
        let mut x = rng.below(pool);
        let mut c = 0;
        while x >= left[c] {
            x -= left[c];
            c += 1;
        }
        debug_assert!(c < cells);
        left[c] -= 1;
        c
    };
    let mut pool: u64 = left.iter().sum();
    // The last shot is a stop.
    let last = draw(left, stops.iter().sum(), rng, n);
    pool -= 1;
    let shots = |g: usize| stops[g] + conts[g];
    // The wiping shot's share of the way through the volley, roughly the latest share of a
    // group's shots it took to wipe that group.
    let share = (0..n)
        .filter(|&g| wiped_at[g] > 0)
        .map(|g| wiped_at[g] as f64 / shots(g) as f64)
        .fold(0.0, f64::max);
    let chained_left = |left: &[u64]| left[n..].iter().sum::<u64>();
    if share <= 0.5 {
        // Forward from the first shot, counting each group's shots up to its wiping one.
        let todo = marks;
        todo.clear();
        todo.extend_from_slice(wiped_at);
        let mut waiting = todo.iter().filter(|&&k| k > 0).count();
        let mut chained = 0;
        while pool > 0 {
            let c = draw(left, pool, rng, 2 * n);
            pool -= 1;
            let g = c % n;
            if todo[g] > 0 {
                todo[g] -= 1;
                if todo[g] == 0 {
                    waiting -= 1;
                    if waiting == 0 {
                        return count + chained;
                    }
                }
            }
            chained += (c >= n) as u64;
        }
        // Only the last shot is left, so it is the wiping one.
        debug_assert!(waiting == 1 && todo[last] == 1);
        count + chained
    } else {
        // Backward from the last shot, skipping each group's shots after its wiping one.
        let after = marks;
        after.clear();
        after.extend((0..n).map(|g| shots(g) - wiped_at[g]));
        let mut c = last;
        loop {
            let g = c % n;
            if after[g] == 0 {
                // Every cell still unplaced comes before the wiping shot.
                return count + chained_left(left);
            }
            after[g] -= 1;
            c = draw(left, pool, rng, 2 * n);
            pool -= 1;
        }
    }
}

/// `n` shots of damage `dmg` at one target group, each at a uniformly random slot (sections
/// 3.4 and 3.5). Returns the 1-based index of the shot that destroyed the group's last living
/// unit, or 0 if it still has some.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn take_shots<const STEP: bool>(
    n: u64,
    dmg: f64,
    pair: &Pair,
    s: &mut GroupState,
    units: &mut [Unit],
    g: &Group,
    table: &ShieldTable,
    rules: &Rules,
    rng: &mut Rng,
    absorbed: &mut f64,
) -> u64 {
    if s.alive == 0 {
        return 0;
    }
    if pair.always_bounces {
        // Only the shots at living units count as absorbed (none if the shot does no damage).
        if dmg > 0.0 {
            let on_living = sample::binomial(rng, n, s.alive as f64 / s.start as f64);
            *absorbed += on_living as f64 * dmg;
        }
        return 0;
    }
    let units = &mut units[s.base..s.base + s.start as usize];
    let mut fresh_hits = 0u64;
    let mut wiped = 0;
    if s.hit == 0 && pair.fresh == Hit::Destroyed {
        // Fodder: every unit is fresh or destroyed, and one hit destroys a fresh one.
        for j in 1..=n {
            let fresh = rng.below(s.start) >= s.dead;
            s.dead += fresh as u64;
            fresh_hits += fresh as u64;
            if s.dead == s.start {
                wiped = j;
                break;
            }
        }
        s.alive = s.start - s.dead;
    } else {
        for j in 1..=n {
            let slot = rng.below(s.start);
            let destroyed = if slot < s.hit {
                let i = slot as usize;
                let dead =
                    match hit::<STEP>(&mut units[i], dmg, pair.lost, g, table, rules, absorbed) {
                        Hit::Destroyed => true,
                        // Section 3.5: explodes with probability 1 - hull / starting hull.
                        Hit::Rolls => rng.next_f64() < 1.0 - units[i].hull * g.inv_hull,
                        _ => false,
                    };
                if dead {
                    // The last non-fresh unit takes its entry; the dead run grows by one.
                    s.hit -= 1;
                    units[i] = units[s.hit as usize];
                }
                dead
            } else if slot >= s.hit + s.dead {
                fresh_hits += 1;
                let survives = match pair.fresh {
                    Hit::Unchanged => continue,
                    Hit::Destroyed => false,
                    Hit::Damaged => true,
                    Hit::Rolls => rng.next_f64() >= pair.fresh_explodes,
                };
                if survives {
                    // A fresh unit joins the non-fresh run; the dead run moves up one slot.
                    units[s.hit as usize] = pair.fresh_after;
                    s.hit += 1;
                }
                !survives
            } else {
                // Destroyed earlier this round: the shot is wasted.
                false
            };
            if destroyed {
                s.dead += 1;
                s.alive -= 1;
                if s.alive == 0 {
                    wiped = j;
                    break;
                }
            }
        }
    }
    *absorbed += fresh_hits as f64 * pair.fresh_absorbed;
    // I9 (docs/PERF.md, stage 5b): the three runs partition the slots, and the non-fresh run
    // holds living units only.
    debug_assert!(s.hit + s.dead <= s.start && s.alive + s.dead == s.start && s.hit <= s.alive);
    wiped
}

/// A hit of `dmg` on a living unit of group `g` (sections 3.4 and 3.5): updates the unit and
/// what its shield absorbed, and says whether it is destroyed or must roll for an explosion.
/// `lost` is floor(dmg × 100 / max shield); `table` is the group's [`ShieldTable`].
#[inline(always)]
fn hit<const STEP: bool>(
    unit: &mut Unit,
    dmg: f64,
    lost: u64,
    g: &Group,
    table: &ShieldTable,
    rules: &Rules,
    absorbed: &mut f64,
) -> Hit {
    if dmg <= 0.0 {
        return Hit::Unchanged;
    }
    let shield = if STEP {
        table[unit.shield as usize & (SHIELD_STEPS - 1)]
    } else {
        f64::from_bits(unit.shield)
    };
    let bounce_below = if rules.bounce == BounceRule::CurrentShield {
        shield * 0.01
    } else {
        g.bounce_below
    };
    if dmg < bounce_below {
        // Section 3.4: the shot bounces; the shield takes it without loss.
        *absorbed += dmg;
        return Hit::Unchanged;
    }
    let hull_hit = dmg > shield;
    if hull_hit {
        *absorbed += shield;
        unit.shield = if STEP { 100 } else { 0 };
        unit.hull -= dmg - shield;
    } else if STEP {
        // Section 3.4: the shield loses whole 1% steps of its maximum, while the report
        // credits the full damage as absorbed. dmg × 100 / max is exact for whole stats, so a
        // hit of exactly k% loses exactly k steps.
        *absorbed += dmg;
        unit.shield += lost.min(100 - unit.shield);
        debug_assert!(unit.shield <= 100);
    } else {
        *absorbed += dmg;
        unit.shield = (shield - dmg).to_bits();
    }
    if unit.hull <= 0.0 {
        Hit::Destroyed
    } else if (rules.explosion == ExplosionCheck::EveryHit || hull_hit)
        && unit.hull < g.explode_below_hull
    {
        Hit::Rolls
    } else {
        Hit::Damaged
    }
}

/// Simulate one battle with a fresh simulator. For many runs, reuse a [`Simulator`].
pub fn simulate(prep: &Prepared, seed: u64) -> Outcome {
    Simulator::new().run(prep, &mut Rng::new(seed))
}

/// Unit stats for an id, re-exported for convenience.
pub fn unit_name(id: u16) -> &'static str {
    data::unit(id).map(|u| u.name).unwrap_or("?")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Fleet, Tech};
    use crate::rng::Rng;
    use proptest::prelude::{any, prop, prop_assert, prop_assert_eq, proptest};
    use proptest::test_runner::{Config, RngSeed};

    proptest! {
        #![proptest_config(Config {
            cases: 512,
            rng_seed: RngSeed::Fixed(0x5eed),
            failure_persistence: None,
            ..Config::default()
        })]

        /// Stage 4 #3: shields after k lost steps are max × (100 − k) / 100, correctly
        /// rounded; the running subtraction they replaced drifted by an ulp (16196.999999999998
        /// for 16197). And section 3.4: a hit takes floor(damage × 100 / max) steps, so a hit
        /// of exactly k% takes exactly k, checked against integer arithmetic.
        #[test]
        fn shield_steps_are_exact(
            shooter in prop::sample::select(vec![202u16, 204, 205, 206, 207, 213, 214, 215, 401, 406]),
            target in prop::sample::select(vec![202u16, 204, 206, 207, 213, 214, 402, 406, 407, 408]),
            weapon in 0u32..=3_000,
            shield in 0u32..=3_000,
            integer_stats in any::<bool>(),
        ) {
            let b = Battle {
                attackers: vec![Fleet::new(Tech::new(weapon as f64, 0.0, 0.0), &[(shooter, 1)])],
                defenders: vec![Fleet::new(Tech::new(0.0, shield as f64, 0.0), &[(target, 1)])],
            };
            let rules = Rules { integer_stats, ..Rules::default() };
            let p = Prepared::new(&b, &rules).unwrap();
            let (s, g) = (&p.groups[0], &p.groups[1]);
            let table = &p.shield_at_def[0];
            prop_assert_eq!(table[0], g.shield);
            prop_assert_eq!(table[100], 0.0);
            for k in 1..=100 {
                prop_assert!(table[k] <= table[k - 1]);
                let exact = g.shield * (100 - k) as f64;
                if integer_stats && exact % 100.0 == 0.0 {
                    prop_assert_eq!(table[k], exact / 100.0);
                }
            }
            if integer_stats && g.shield > 0.0 {
                let lost = (s.damage as u64 * 100) / g.shield as u64;
                prop_assert_eq!(p.att_fire.pairs[0].lost, lost);
            }
        }
    }

    /// The wiping volley's shot count by brute force: a uniformly random arrangement of the
    /// cells that ends with a stop, walked in firing order.
    fn hits_by_shuffle(count: u64, s: &VolleyScratch, rng: &mut Rng) -> u64 {
        let n = s.stops.len();
        let mut cells: Vec<(usize, bool)> = Vec::new();
        for g in 0..n {
            cells.extend(std::iter::repeat_n((g, true), s.stops[g] as usize));
            cells.extend(std::iter::repeat_n((g, false), s.conts[g] as usize));
        }
        // The last cell is a uniformly chosen stop; the rest are shuffled (Fisher–Yates).
        let stops: Vec<usize> = (0..cells.len()).filter(|&i| cells[i].1).collect();
        let last = stops[rng.below(stops.len() as u64) as usize];
        let end = cells.len() - 1;
        cells.swap(last, end);
        for i in (1..end).rev() {
            cells.swap(i, rng.below(i as u64 + 1) as usize);
        }
        let mut todo = s.wiped_at.clone();
        let mut waiting = todo.iter().filter(|&&k| k > 0).count();
        let mut chained = 0;
        for (g, stop) in cells {
            if todo[g] > 0 {
                todo[g] -= 1;
                if todo[g] == 0 {
                    waiting -= 1;
                    if waiting == 0 {
                        return count + chained;
                    }
                }
            }
            chained += !stop as u64;
        }
        unreachable!("every group is wiped out")
    }

    /// p-value-free check that two histograms come from one law: Wilson–Hilferty z of the
    /// two-sample chi-square over cells with at least 20 entries; z above 6 is p below 1e-9.
    fn same_law(a: &[f64], b: &[f64]) -> Result<(), String> {
        let (mut stat, mut df) = (0.0, 0);
        for (x, y) in a.iter().zip(b) {
            if x + y >= 20.0 {
                stat += (x - y) * (x - y) / (x + y);
                df += 1;
            }
        }
        let k = df.max(1) as f64;
        let z = ((stat / k).cbrt() - (1.0 - 2.0 / (9.0 * k))) / (2.0 / (9.0 * k)).sqrt();
        if z < 6.0 {
            Ok(())
        } else {
            Err(format!("chi2 {stat:.1} on {df}"))
        }
    }

    fn histogram(xs: impl Iterator<Item = u64>) -> Vec<f64> {
        let mut h = Vec::new();
        for x in xs {
            if h.len() <= x as usize {
                h.resize(x as usize + 1, 0.0);
            }
            h[x as usize] += 1.0;
        }
        h
    }

    /// Two histograms padded to the same length.
    fn pad(mut a: Vec<f64>, mut b: Vec<f64>) -> (Vec<f64>, Vec<f64>) {
        let n = a.len().max(b.len());
        a.resize(n, 0.0);
        b.resize(n, 0.0);
        (a, b)
    }

    #[test]
    fn chain_counts_match_shot_by_shot_volleys() {
        // A target side of four groups with different shares and continuation chances, some
        // with units destroyed earlier in the round (they still take shots).
        let mut targets = SideState::default();
        for (start, alive) in [(30, 30), (15, 9), (5, 2), (10, 4)] {
            targets.groups.push(GroupState {
                start,
                alive,
                ..GroupState::default()
            });
        }
        let fresh = Unit::default();
        let pair = |rf: f64| Pair {
            rf,
            lost: 0,
            always_bounces: false,
            fresh_absorbed: 0.0,
            fresh: Hit::Damaged,
            fresh_after: fresh,
            fresh_explodes: 0.0,
        };
        let row = [pair(0.8), pair(0.0), pair(0.95), pair(0.5)];
        let slots = 60;
        let chain = (30.0 * 0.8 + 5.0 * 0.95 + 10.0 * 0.5) / 60.0;
        let mut rng = Rng::new(9);
        for count in [1u64, 7, 40] {
            let draws = 40_000;
            // Shot by shot: a uniform slot, then rapid fire by the group it lands in.
            let mut slow: Vec<Vec<u64>> = vec![Vec::new(); 8];
            for _ in 0..draws {
                let mut cells = [0u64; 8];
                for _ in 0..count {
                    loop {
                        let t = rng.below(slots);
                        let g = match t {
                            0..30 => 0,
                            30..45 => 1,
                            45..50 => 2,
                            _ => 3,
                        };
                        let again = rng.next_f64() < row[g].rf;
                        cells[g + 4 * again as usize] += 1;
                        if !again {
                            break;
                        }
                    }
                }
                for (v, c) in slow.iter_mut().zip(cells) {
                    v.push(c);
                }
            }
            for by_unit in [true, false] {
                let mut s = VolleyScratch::default();
                s.stops.resize(4, 0);
                s.conts.resize(4, 0);
                s.weights.resize(4, 0.0);
                let mut fast: Vec<Vec<u64>> = vec![Vec::new(); 8];
                for _ in 0..draws {
                    if by_unit {
                        chains_by_unit(count, 1.0 - chain, &row, &targets, &mut rng, &mut s);
                    } else {
                        chains_by_generation(count, &row, &targets, &mut rng, &mut s);
                    }
                    for g in 0..4 {
                        fast[g].push(s.stops[g]);
                        fast[g + 4].push(s.conts[g]);
                    }
                }
                for cell in 0..8 {
                    let (a, b) = pad(
                        histogram(fast[cell].iter().copied()),
                        histogram(slow[cell].iter().copied()),
                    );
                    let what = format!("count {count} by_unit {by_unit} cell {cell}");
                    same_law(&a, &b)
                        .map_err(|e| format!("{what}: {e}"))
                        .unwrap();
                }
                // The total chained shots, whose law ties the cells together.
                let total = |v: &[Vec<u64>]| -> Vec<u64> {
                    (0..draws)
                        .map(|i| v[4..].iter().map(|c| c[i]).sum())
                        .collect()
                };
                let (a, b) = pad(
                    histogram(total(&fast).into_iter()),
                    histogram(total(&slow).into_iter()),
                );
                same_law(&a, &b).unwrap();
            }
        }
    }

    #[test]
    fn wipe_fix_up_matches_brute_force() {
        // (stops, chained shots, wiped_at) per group. Shares of the volley before the wipe
        // from tiny to all of it, so both walks run; group 2 of the last case was dead before
        // the volley (wiped_at 0) and still takes shots.
        let cases: [(&[u64], &[u64], &[u64]); 6] = [
            (&[5], &[25], &[4]),
            (&[5], &[25], &[29]),
            (&[3, 2], &[7, 1], &[2, 3]),
            (&[3, 2], &[7, 1], &[10, 3]),
            (&[1, 4, 2], &[0, 9, 3], &[1, 13, 5]),
            (&[2, 3, 1], &[4, 4, 6], &[6, 1, 0]),
        ];
        let mut rng = Rng::new(42);
        for (stops, conts, wiped_at) in cases {
            let count: u64 = stops.iter().sum();
            let mut s = VolleyScratch {
                stops: stops.to_vec(),
                conts: conts.to_vec(),
                wiped_at: wiped_at.to_vec(),
                ..VolleyScratch::default()
            };
            let max = count + conts.iter().sum::<u64>();
            let draws = 200_000;
            let mut fast = vec![0f64; max as usize + 1];
            let mut slow = vec![0f64; max as usize + 1];
            for _ in 0..draws {
                fast[hits_until_wipe(count, &mut rng, &mut s) as usize] += 1.0;
                slow[hits_by_shuffle(count, &s, &mut rng) as usize] += 1.0;
            }
            same_law(&fast, &slow)
                .map_err(|e| format!("{stops:?} {conts:?} {wiped_at:?}: {e}"))
                .unwrap();
        }
    }
}
