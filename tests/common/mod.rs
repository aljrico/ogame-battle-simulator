//! Test support shared by the integration tests.
//!
//! [`reference`] is the per-unit engine of stages 1–4, rewritten as plainly as possible from
//! the public API: one array entry per unit, the rules of docs/RULES.md applied shot by shot.
//! It is the oracle for the production engine. `tests/outcome_hash.rs` pins it bit for bit to
//! the outcomes the stage 4 engine produced, so it *is* that engine's semantics; the property
//! tests then check that the production engine has the same outcome distribution.
#![allow(dead_code)]

pub mod reference;
pub mod stats;

use ogame_battle_simulator::{Outcome, Winner};

/// FNV-1a, 64-bit: tiny and stable across Rust versions (`DefaultHasher` isn't).
pub struct Fnv(pub u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    pub fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ x as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    pub fn u64(&mut self, x: u64) {
        self.bytes(&x.to_le_bytes());
    }
    pub fn f64(&mut self, x: f64) {
        self.u64(x.to_bits());
    }
    /// Every field of an outcome: winner, rounds, kills, rebuilds, per-round numbers and
    /// per-round kills.
    pub fn outcome(&mut self, o: &Outcome) {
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
