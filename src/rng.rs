//! Deterministic, seedable random numbers.
//!
//! The generator is wyrand: one 64-bit add and one 64x64->128 multiply per draw. It is
//! implemented here rather than taken from `rand` so the stream is identical on every
//! platform (including 32-bit WASM) and every crate version: a seed reproduces a battle
//! bit for bit.

/// wyrand generator. Not cryptographic.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

/// SplitMix64 finalizer, used to derive well-mixed seeds from (seed, index) pairs.
#[inline]
pub fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Rng {
    /// A generator for `seed`. Nearby seeds give unrelated streams.
    pub fn new(seed: u64) -> Self {
        Rng { state: mix64(seed) }
    }

    /// The generator for Monte Carlo run `run` of a batch seeded with `seed`. Each run's
    /// stream depends only on `(seed, run)`, so results don't depend on thread count.
    pub fn for_run(seed: u64, run: u64) -> Self {
        Rng::new(mix64(seed) ^ mix64(run.wrapping_mul(0xD1B5_4A32_D192_ED03)))
    }

    #[inline(always)]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0xA076_1D64_78BD_642F);
        let t = (self.state as u128).wrapping_mul((self.state ^ 0xE703_7ED1_A0B4_28DB) as u128);
        ((t >> 64) as u64) ^ (t as u64)
    }

    /// Uniform integer in `0..n` (`n > 0`). Multiply-shift: the bias is at most n / 2^64.
    #[inline(always)]
    pub fn below(&mut self, n: u64) -> u64 {
        (((self.next_u64() as u128) * (n as u128)) >> 64) as u64
    }

    /// Uniform float in `[0, 1)` with 53 random bits.
    #[inline(always)]
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

/// The `u64` threshold `t` such that `next_u64() < t` happens with probability `p`.
pub fn chance_threshold(p: f64) -> u64 {
    if p <= 0.0 {
        0
    } else if p >= 1.0 {
        u64::MAX
    } else {
        (p * 18_446_744_073_709_551_616.0) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..1000 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
        assert_ne!(Rng::for_run(7, 0).next_u64(), Rng::for_run(7, 1).next_u64());
    }

    #[test]
    fn below_is_in_range_and_roughly_uniform() {
        let mut r = Rng::new(3);
        let mut counts = [0u32; 7];
        for _ in 0..70_000 {
            counts[r.below(7) as usize] += 1;
        }
        for c in counts {
            assert!((9_000..11_000).contains(&c), "{counts:?}");
        }
    }

    #[test]
    fn floats_and_thresholds() {
        let mut r = Rng::new(9);
        let t = chance_threshold(0.8);
        let hits = (0..100_000).filter(|_| r.next_u64() < t).count();
        assert!((79_000..81_000).contains(&hits), "{hits}");
        for _ in 0..1000 {
            let x = r.next_f64();
            assert!((0.0..1.0).contains(&x));
        }
        assert_eq!(chance_threshold(0.0), 0);
        assert_eq!(chance_threshold(1.0), u64::MAX);
    }
}
