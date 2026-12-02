//! Battle input, rule switches and universe settings.

/// Resolved combat bonuses of one fleet, in percent, as combat reports give them
/// (`combatResearchPercentage`). 210 means +210%, so stats are multiplied by 3.1
/// (docs/RULES.md section 2).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tech {
    /// Weapons (109).
    pub weapon: f64,
    /// Shielding (110).
    pub shield: f64,
    /// Armour (111).
    pub armour: f64,
}

impl Tech {
    pub fn new(weapon: f64, shield: f64, armour: f64) -> Self {
        Tech {
            weapon,
            shield,
            armour,
        }
    }
}

/// One fleet: a player's units on one side of the battle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fleet {
    /// Character class id as reports give it (1 collector, 2 general, 3 discoverer). Not used
    /// by the engine yet: the reports' tech percentages already include class bonuses.
    pub class: Option<u8>,
    pub tech: Tech,
    /// `(unit id, count)`. Ids must exist in `data/units.toml`.
    pub units: Vec<(u16, u64)>,
}

impl Fleet {
    pub fn new(tech: Tech, units: &[(u16, u64)]) -> Self {
        Fleet {
            class: None,
            tech,
            units: units.to_vec(),
        }
    }

    /// Total units, saturating at `u64::MAX`.
    pub fn unit_count(&self) -> u64 {
        self.units
            .iter()
            .fold(0u64, |t, &(_, n)| t.saturating_add(n))
    }
}

/// A battle: attacking fleets against defending fleets (more than one per side is ACS).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Battle {
    pub attackers: Vec<Fleet>,
    pub defenders: Vec<Fleet>,
}

/// When a shot bounces off a shield (docs/RULES.md section 3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BounceRule {
    /// Damage below 1% of the target's maximum shield does nothing.
    MaxShield,
    /// Damage below 1% of the target's current (possibly depleted) shield does nothing.
    CurrentShield,
}

/// After which hits the explosion roll happens (docs/RULES.md section 3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplosionCheck {
    /// After every hit that doesn't bounce, even one the shield absorbs completely.
    EveryHit,
    /// Only after a hit that damages the hull.
    HullDamageOnly,
}

/// Universe settings that change post-battle results, not the fight itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Universe {
    /// Share of destroyed ships' metal and crystal that becomes debris.
    pub debris_ships: f64,
    /// Share of destroyed defenses' metal and crystal that becomes debris (0 = off).
    pub debris_defense: f64,
    /// Whether deuterium goes to the debris field too.
    pub debris_deuterium: bool,
    /// Debris per percentage point of moon chance.
    pub moon_debris_per_pct: f64,
    /// Highest moon chance, in percent.
    pub moon_cap_pct: u32,
    /// Mean share of destroyed defenses rebuilt for free, in percent.
    pub repair_pct: u32,
    /// For larger losses the rebuilt share is drawn uniformly from
    /// `repair_pct ± repair_spread_pct` whole percents (docs/RULES.md section 4).
    pub repair_spread_pct: u32,
    /// Below this many losses of one type, each unit is rebuilt independently with
    /// probability `repair_pct`.
    pub repair_per_unit_below: u64,
}

impl Default for Universe {
    fn default() -> Self {
        Universe {
            debris_ships: 0.3,
            debris_defense: 0.0,
            debris_deuterium: false,
            moon_debris_per_pct: 100_000.0,
            moon_cap_pct: 20,
            repair_pct: 70,
            repair_spread_pct: 10,
            repair_per_unit_below: 10,
        }
    }
}

/// Every combat rule that is still open in docs/RULES.md is a switch here, so the corpus can
/// decide between the variants.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    /// Rounds before the battle is a draw.
    pub max_rounds: u8,
    pub bounce: BounceRule,
    pub explosion: ExplosionCheck,
    /// A unit can explode once its hull is below this share of its starting hull.
    pub explode_below: f64,
    /// Shield and hull after tech are floored to whole points, as per-shot damage always is
    /// (docs/RULES.md section 3.9).
    pub integer_stats: bool,
    /// A hit the shield absorbs completely lowers it in whole steps of 1% of its maximum,
    /// rounded down, while the full damage counts as absorbed (docs/RULES.md section 3.4).
    /// Off: the shield loses exactly the damage.
    pub shield_step: bool,
    /// Rapid fire only continues while the enemy side has at least one living unit
    /// (docs/RULES.md section 3.6). The first shot of every unit is always fired.
    pub rapidfire_needs_living_target: bool,
    /// Instant calculation: if one side's total weapon strength is at least this many times
    /// the other's, the weaker side is destroyed in round 1 and the stronger loses nothing
    /// (docs/RULES.md section 3.8). `None` simulates every battle.
    pub instant_ratio: Option<f64>,
    /// Rapid fire entries `(shooter, target, n)` that override or extend `data/rapidfire.toml`.
    /// `n = 1` removes an entry.
    pub rapidfire_overrides: Vec<(u16, u16, u32)>,
    pub universe: Universe,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            max_rounds: 6,
            bounce: BounceRule::MaxShield,
            explosion: ExplosionCheck::EveryHit,
            explode_below: 0.7,
            integer_stats: true,
            shield_step: true,
            rapidfire_needs_living_target: true,
            instant_ratio: Some(10_000.0),
            rapidfire_overrides: Vec::new(),
            universe: Universe::default(),
        }
    }
}
