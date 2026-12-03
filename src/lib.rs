//! Fast, correctness-first OGame combat simulator.
//!
//! Every rule implemented here is specified, with its source and confidence, in
//! `docs/RULES.md`. Unit stats and rapid fire come from `data/*.toml`, embedded at build time.
//!
//! ```
//! use ogame_battle_simulator::{mc, Battle, Fleet, Prepared, Rules, Tech};
//!
//! let battle = Battle {
//!     attackers: vec![Fleet::new(Tech::new(100.0, 100.0, 100.0), &[(206, 50)])],
//!     defenders: vec![Fleet::new(Tech::new(100.0, 100.0, 100.0), &[(401, 200)])],
//! };
//! let prep = Prepared::new(&battle, &Rules::default()).unwrap();
//! let outcomes = mc::run(&prep, 100, 42);
//! let summary = mc::Summary::new(&prep, &outcomes);
//! assert!(summary.attacker_wins > 0.9);
//! ```
//!
//! Features: `parallel` (Rayon, on by default) spreads Monte Carlo runs over threads; `json`
//! (on by default) reads the battle format of `fixtures/battles`. The library builds for
//! `wasm32-unknown-unknown` with `--no-default-features`.

pub mod data;
pub mod engine;
#[cfg(feature = "json")]
pub mod json;
pub mod mc;
pub mod model;
pub mod rng;
pub mod sample;
pub mod scenarios;

pub use engine::{
    simulate, Group, Outcome, Prepared, RoundSide, RoundStats, Side, Simulator, Winner,
};
pub use model::{Battle, BounceRule, ExplosionCheck, Fleet, Rules, Tech, Universe};
pub use rng::Rng;

/// Engine version, reported alongside every simulation result so outcomes can be traced
/// back to the rules that produced them.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_cargo() {
        assert_eq!(super::VERSION, "0.1.0");
    }
}
