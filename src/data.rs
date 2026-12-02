//! Unit stats and rapid fire, embedded at build time from `data/units.toml` and
//! `data/rapidfire.toml` (see `build.rs`). Provenance lives in those files and in
//! `docs/RULES.md` section 7.

/// Base stats of one unit type, before any technology bonus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitStats {
    /// Technology id (202 Small Cargo … 408 Large Shield Dome).
    pub id: u16,
    /// English in-game name.
    pub name: &'static str,
    /// Build cost.
    pub metal: f64,
    pub crystal: f64,
    pub deuterium: f64,
    /// Structural integrity. Combat hull is SI / 10 (docs/RULES.md section 1).
    pub structural_integrity: f64,
    pub shield: f64,
    pub weapon: f64,
    pub cargo: f64,
    pub speed: f64,
    pub fuel: f64,
}

impl UnitStats {
    /// Defenses have ids 401..=408. They never leave the planet and can be rebuilt after a battle.
    pub fn is_defense(&self) -> bool {
        (400..500).contains(&self.id)
    }

    /// Total build cost (metal + crystal + deuterium), the unit of the reports' "lost" field.
    pub fn total_cost(&self) -> f64 {
        self.metal + self.crystal + self.deuterium
    }
}

include!(concat!(env!("OUT_DIR"), "/data_tables.rs"));

/// Interplanetary (503) and anti-ballistic (502) missiles. They are not in the unit table
/// because they never take part in combat; a battle may still list them.
pub fn is_missile(id: u16) -> bool {
    matches!(id, 502 | 503)
}

/// Index of a unit id into [`UNITS`], or `None` if the id is unknown.
pub fn unit_index(id: u16) -> Option<usize> {
    UNITS.binary_search_by_key(&id, |u| u.id).ok()
}

/// Base stats for a unit id.
pub fn unit(id: u16) -> Option<&'static UnitStats> {
    unit_index(id).map(|i| &UNITS[i])
}

/// Rapid fire of `shooter` against `target` from the data table (1 means none).
pub fn rapidfire(shooter: u16, target: u16) -> u32 {
    RAPIDFIRE
        .binary_search_by_key(&(shooter, target), |&(s, t, _)| (s, t))
        .map(|i| RAPIDFIRE[i].2)
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_complete() {
        assert_eq!(UNIT_COUNT, 25);
        assert!(RAPIDFIRE.len() >= 84);
        assert_eq!(unit(204).unwrap().name, "Light Fighter");
        assert_eq!(unit(210).unwrap().weapon, 0.01);
        assert!(unit(999).is_none());
    }

    #[test]
    fn rapidfire_lookup() {
        assert_eq!(rapidfire(214, 210), 1250);
        assert_eq!(rapidfire(206, 204), 6);
        assert_eq!(rapidfire(405, 218), 2);
        assert_eq!(rapidfire(204, 204), 1);
    }
}
