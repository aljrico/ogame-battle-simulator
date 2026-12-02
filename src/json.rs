//! The JSON battle format (feature `json`). It is the format of `fixtures/battles/*.json`
//! (written by `tools/anonymize.py`); a hand-written battle only needs `attackers` and
//! `defenders`. The result fields are optional and only the accuracy harness reads them.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::engine::Winner;
use crate::model::{Battle, Fleet, Tech};

#[derive(Debug, Clone, Deserialize)]
pub struct FleetJson {
    #[serde(default)]
    pub class: Option<u8>,
    /// Resolved tech percentages keyed "109", "110", "111".
    #[serde(rename = "techPct", default)]
    pub tech_pct: BTreeMap<String, f64>,
    /// Unit id (as a string) to count.
    #[serde(default)]
    pub units: BTreeMap<String, u64>,
}

/// One round of a real report: `[strength, hits, absorbed]` per side and the units lost.
#[derive(Debug, Clone, Deserialize)]
pub struct RoundJson {
    pub a: [f64; 3],
    pub d: [f64; 3],
    #[serde(rename = "killedA", default)]
    pub killed_a: BTreeMap<String, u64>,
    #[serde(rename = "killedD", default)]
    pub killed_d: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SidesU64 {
    #[serde(default)]
    pub attacker: u64,
    #[serde(default)]
    pub defender: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LeftJson {
    #[serde(default)]
    pub attacker: BTreeMap<String, u64>,
    #[serde(default)]
    pub defender: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MoonJson {
    pub chance: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BattleJson {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    pub attackers: Vec<FleetJson>,
    pub defenders: Vec<FleetJson>,
    /// "attacker", "defender" or "none" (a draw).
    #[serde(default)]
    pub winner: Option<String>,
    #[serde(default)]
    pub rounds: Option<u8>,
    #[serde(default)]
    pub lost: Option<SidesU64>,
    #[serde(default)]
    pub debris: Option<BTreeMap<String, f64>>,
    #[serde(default)]
    pub loot: Option<BTreeMap<String, f64>>,
    #[serde(rename = "lootPct", default)]
    pub loot_pct: Option<f64>,
    #[serde(default)]
    pub repaired: Option<BTreeMap<String, u64>>,
    #[serde(default)]
    pub moon: Option<MoonJson>,
    #[serde(default)]
    pub left: Option<LeftJson>,
    #[serde(rename = "roundLog", default)]
    pub round_log: Option<Vec<RoundJson>>,
}

/// A JSON parse error, or a unit id that isn't a number.
#[derive(Debug)]
pub enum JsonError {
    Parse(serde_json::Error),
    BadUnitId(String),
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JsonError::Parse(e) => write!(f, "invalid battle JSON: {e}"),
            JsonError::BadUnitId(s) => write!(f, "unit id {s:?} is not a number"),
        }
    }
}

impl std::error::Error for JsonError {}

/// Parse `{"202": 5, ...}` keys into unit ids.
pub fn unit_map(m: &BTreeMap<String, u64>) -> Result<Vec<(u16, u64)>, JsonError> {
    m.iter()
        .map(|(k, &v)| {
            k.parse::<u16>()
                .map(|id| (id, v))
                .map_err(|_| JsonError::BadUnitId(k.clone()))
        })
        .collect()
}

impl FleetJson {
    pub fn to_fleet(&self) -> Result<Fleet, JsonError> {
        let pct = |k: &str| self.tech_pct.get(k).copied().unwrap_or(0.0);
        Ok(Fleet {
            class: self.class,
            tech: Tech::new(pct("109"), pct("110"), pct("111")),
            units: unit_map(&self.units)?,
        })
    }
}

impl BattleJson {
    pub fn parse(s: &str) -> Result<Self, JsonError> {
        serde_json::from_str(s).map_err(JsonError::Parse)
    }

    pub fn battle(&self) -> Result<Battle, JsonError> {
        Ok(Battle {
            attackers: self
                .attackers
                .iter()
                .map(FleetJson::to_fleet)
                .collect::<Result<_, _>>()?,
            defenders: self
                .defenders
                .iter()
                .map(FleetJson::to_fleet)
                .collect::<Result<_, _>>()?,
        })
    }

    /// The real winner, if the file records one.
    pub fn real_winner(&self) -> Option<Winner> {
        match self.winner.as_deref()? {
            "attacker" => Some(Winner::Attacker),
            "defender" => Some(Winner::Defender),
            "none" | "draw" => Some(Winner::Draw),
            _ => None,
        }
    }
}
