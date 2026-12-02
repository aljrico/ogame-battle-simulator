//! Fast, correctness-first OGame combat simulator.
//!
//! Every rule implemented here is specified, with its source and confidence,
//! in `docs/RULES.md`. Nothing is implemented yet: the spec comes first.

/// Engine version, reported alongside every simulation result so outcomes can be traced
/// back to the rules that produced them.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_cargo() {
        assert_eq!(super::VERSION, "0.0.1");
    }
}
