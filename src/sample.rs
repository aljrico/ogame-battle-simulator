//! Exact samplers for drawing whole volleys at once: binomial and geometric variates, and the
//! multinomial splits built from them.
//!
//! "Exact" means each sampler produces its distribution up to the precision of the uniform
//! draws (53 bits) and of the floating-point arithmetic: inversion and rejection, never a
//! normal or Poisson approximation. Logarithms come from `libm`, a pure-Rust implementation,
//! so a seed gives the same stream on every platform, WASM included.

use crate::rng::{chance_threshold, Rng};

/// Binomial(n, p): the number of successes in `n` independent trials of probability `p`.
pub fn binomial(rng: &mut Rng, n: u64, p: f64) -> u64 {
    if n == 0 || p <= 0.0 {
        return 0;
    }
    if p >= 1.0 {
        return n;
    }
    if n <= 8 {
        // A few Bernoulli draws are cheaper than setting up either algorithm below.
        let t = chance_threshold(p);
        return (0..n).filter(|_| rng.next_u64() < t).count() as u64;
    }
    // Symmetric in p ↔ 1 − p: sample the side with the smaller mean.
    let (q, flip) = if p > 0.5 { (1.0 - p, true) } else { (p, false) };
    let k = if n as f64 * q < 10.0 {
        binv(rng, n, q)
    } else {
        btpe(rng, n, q)
    };
    if flip {
        n - k
    } else {
        k
    }
}

/// Inversion (Kachitvichyanukul and Schmeiser's BINV): walk the CDF from 0. Used when the mean
/// `n × p` is below 10, so the walk is short and `q^n` doesn't underflow.
fn binv(rng: &mut Rng, n: u64, p: f64) -> u64 {
    // P(X > 110) is below 1e-50 at these means; a walk that long is a rounding artefact
    // (u within an ulp of 1), so it starts over.
    const MAX_X: u64 = 110;
    let q = 1.0 - p;
    let s = p / q;
    let a = (n as f64 + 1.0) * s;
    let r0 = libm::exp(n as f64 * libm::log1p(-p));
    'outer: loop {
        let mut r = r0;
        let mut u = rng.next_f64();
        let mut x = 0;
        while u > r {
            u -= r;
            x += 1;
            if x > MAX_X {
                continue 'outer;
            }
            r *= a / x as f64 - s;
        }
        return x;
    }
}

/// Kachitvichyanukul and Schmeiser's BTPE (Commun. ACM 31(2), 1988): rejection from a
/// triangle, two parallelograms and two exponential tails, with the final test against the
/// exact probability (the signs of the Stirling terms as in GSL). This follows the version in
/// numpy and `rand_distr`. `p <= 0.5` and `n × p >= 10`.
fn btpe(rng: &mut Rng, n: u64, p: f64) -> u64 {
    const SQUEEZE_THRESHOLD: i64 = 20;
    let nf = n as f64;
    let q = 1.0 - p;
    let np = nf * p;
    let npq = np * q;
    let f_m = np + p;
    let m = f_m as i64;
    let p1 = (2.195 * npq.sqrt() - 4.6 * q).floor() + 0.5;
    let x_m = m as f64 + 0.5;
    let x_l = x_m - p1;
    let x_r = x_m + p1;
    let c = 0.134 + 20.5 / (15.3 + m as f64);
    let p2 = p1 * (1.0 + 2.0 * c);
    let lambda = |a: f64| a * (1.0 + 0.5 * a);
    let lambda_l = lambda((f_m - x_l) / (f_m - x_l * p));
    let lambda_r = lambda((x_r - f_m) / (x_r * q));
    let p3 = p2 + c / lambda_l;
    let p4 = p3 + c / lambda_r;
    loop {
        // Step 1: pick a region; the triangle accepts at once.
        let u = rng.next_f64() * p4;
        let mut v = rng.next_f64();
        let y: i64;
        if u <= p1 {
            return (x_m - p1 * v + u) as i64 as u64;
        }
        if u <= p2 {
            // Step 2: the parallelograms.
            let x = x_l + (u - p1) / c;
            v = v * c + 1.0 - (x - x_m).abs() / p1;
            if v > 1.0 {
                continue;
            }
            y = x as i64;
        } else if u <= p3 {
            // Step 3: the left exponential tail. Floored, not truncated: `as i64` rounds
            // toward zero, which would turn every x in (-1, 0) into a proposal for 0.
            y = (x_l + libm::log(v) / lambda_l).floor() as i64;
            if y < 0 {
                continue;
            }
            v *= (u - p2) * lambda_l;
        } else {
            // Step 4: the right exponential tail (positive, so the cast floors).
            y = (x_r - libm::log(v) / lambda_r) as i64;
            if y > 0 && y as u64 > n {
                continue;
            }
            v *= (u - p3) * lambda_r;
        }
        // Step 5: accept or reject y.
        let k = (y - m).abs();
        if k <= SQUEEZE_THRESHOLD || k as f64 >= 0.5 * npq - 1.0 {
            // Step 5.1: f(y) / f(m) by the recurrence, from the mode.
            let s = p / q;
            let a = s * (nf + 1.0);
            let mut f = 1.0;
            if m < y {
                for i in m + 1..=y {
                    f *= a / i as f64 - s;
                }
            } else {
                for i in y + 1..=m {
                    f /= a / i as f64 - s;
                }
            }
            if v <= f {
                return y as u64;
            }
            continue;
        }
        // Step 5.2: squeeze ln(v) between bounds on ln f(y).
        let kf = k as f64;
        let rho = (kf / npq) * ((kf * (kf / 3.0 + 0.625) + 1.0 / 6.0) / npq + 0.5);
        let t = -0.5 * kf * kf / npq;
        let alpha = libm::log(v);
        if alpha < t - rho {
            return y as u64;
        }
        if alpha > t + rho {
            continue;
        }
        // Step 5.3: the exact test, with Stirling's series for the factorials.
        let x1 = (y + 1) as f64;
        let f1 = (m + 1) as f64;
        let z = (n as i64 + 1 - m) as f64;
        let w = (n as i64 - y + 1) as f64;
        let stirling = |a: f64| {
            let a2 = a * a;
            (13860.0 - (462.0 - (132.0 - (99.0 - 140.0 / a2) / a2) / a2) / a2) / a / 166320.0
        };
        let bound = x_m * libm::log(f1 / x1)
            + (nf - m as f64 + 0.5) * libm::log(z / w)
            + (y - m) as f64 * libm::log(w * p / (x1 * q))
            + stirling(f1)
            + stirling(z)
            - stirling(x1)
            - stirling(w);
        if alpha <= bound {
            return y as u64;
        }
    }
}

/// Geometric(s): the number of failures before the first success, success probability `s`
/// in (0, 1]. Inversion: P(G ≥ k) = (1 − s)^k = P(U ≤ (1 − s)^k) for U uniform in (0, 1].
pub fn geometric(rng: &mut Rng, s: f64) -> u64 {
    if s >= 1.0 {
        return 0;
    }
    let u = 1.0 - rng.next_f64();
    // `as u64` floors this non-negative quotient and saturates.
    (libm::log(u) / libm::log1p(-s)) as u64
}

/// The sum of `k` independent Geometric(s) variates: the failures before the `k`-th success
/// (a negative binomial), one inversion per variate.
pub fn geometric_sum(rng: &mut Rng, k: u64, s: f64) -> u64 {
    if s >= 1.0 {
        return 0;
    }
    let ln_fail = libm::log1p(-s);
    (0..k)
        .map(|_| (libm::log(1.0 - rng.next_f64()) / ln_fail) as u64)
        .sum()
}

/// Splits `n` items over cells in proportion to `weights` (non-negative, some positive): a
/// multinomial draw, as one binomial per cell on what the earlier cells left.
pub fn multinomial(rng: &mut Rng, n: u64, weights: &[f64], out: &mut [u64]) {
    let mut left = n;
    // Suffix sums, so each cell's conditional probability is w / (its weight and the rest's).
    let mut rest: f64 = weights.iter().sum();
    let last = weights.iter().rposition(|&w| w > 0.0);
    for (i, (&w, o)) in weights.iter().zip(out.iter_mut()).enumerate() {
        *o = if left == 0 || w <= 0.0 {
            0
        } else if Some(i) == last {
            left
        } else {
            binomial(rng, left, (w / rest).min(1.0))
        };
        left -= *o;
        rest -= w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Binomial PMF by the recurrence, in log space where needed.
    fn pmf(n: u64, p: f64) -> Vec<f64> {
        let ln_choose = |k: u64| -> f64 {
            (1..=k)
                .map(|i| ((n - k + i) as f64).ln() - (i as f64).ln())
                .sum()
        };
        (0..=n)
            .map(|k| (ln_choose(k) + k as f64 * p.ln() + (n - k) as f64 * (1.0 - p).ln()).exp())
            .collect()
    }

    /// Pearson chi-square of `draws` samples against the PMF, pooling cells with fewer than 5
    /// expected; returns (statistic, degrees of freedom).
    fn chi2(counts: &[u64], probs: &[f64], draws: u64) -> (f64, usize) {
        let (mut stat, mut df) = (0.0, 0usize);
        let (mut e_acc, mut o_acc) = (0.0, 0.0);
        for (&o, &p) in counts.iter().zip(probs) {
            e_acc += p * draws as f64;
            o_acc += o as f64;
            if e_acc >= 5.0 {
                stat += (o_acc - e_acc).powi(2) / e_acc;
                df += 1;
                e_acc = 0.0;
                o_acc = 0.0;
            }
        }
        if e_acc > 0.0 {
            stat += (o_acc - e_acc).powi(2) / e_acc.max(1e-9);
            df += 1;
        }
        (stat, df.saturating_sub(1))
    }

    #[test]
    fn binomial_matches_its_pmf() {
        // Every code path: Bernoulli (n ≤ 8), inversion (mean < 10), BTPE, and the p > 0.5 flip.
        let mut rng = Rng::new(11);
        for &(n, p) in &[
            (5u64, 0.3),
            (40, 0.1),
            (200, 0.02),
            (100, 0.5),
            (1000, 0.3),
            (1000, 0.93),
            (5000, 0.011),
            (300, 0.75),
        ] {
            let draws = 40_000;
            let mut counts = vec![0u64; n as usize + 1];
            for _ in 0..draws {
                counts[binomial(&mut rng, n, p) as usize] += 1;
            }
            let (stat, df) = chi2(&counts, &pmf(n, p), draws);
            // The 99.99th percentile of chi-square is below df + 6 sqrt(2 df) + 20 here.
            let limit = df as f64 + 6.0 * (2.0 * df as f64).sqrt() + 20.0;
            assert!(stat < limit, "n {n} p {p}: chi2 {stat:.1} on {df} df");
        }
    }

    #[test]
    fn binomial_left_tail_is_not_doubled() {
        // BTPE's left tail proposes x below 0 and must reject it. Truncating toward zero
        // instead of flooring sent every x in (-1, 0) to 0 and doubled P(X = 0): 3.9e-5
        // became 7.8e-5 at n = 1000, p = 0.0101 (docs/PERF.md, stage 5c). The PMF test above
        // can't see a cell that small, so count the zeros directly.
        let mut rng = Rng::new(21);
        for &(n, p) in &[(1000u64, 0.0101), (200, 0.051)] {
            let draws = 4_000_000u64;
            let zeros = (0..draws).filter(|_| binomial(&mut rng, n, p) == 0).count() as f64;
            let want = pmf(n, p)[0] * draws as f64;
            assert!(
                (zeros - want).abs() < 5.0 * want.sqrt(),
                "n {n} p {p}: {zeros} zeros, expected {want:.1}"
            );
        }
    }

    #[test]
    fn binomial_edges() {
        let mut rng = Rng::new(3);
        assert_eq!(binomial(&mut rng, 0, 0.5), 0);
        assert_eq!(binomial(&mut rng, 10, 0.0), 0);
        assert_eq!(binomial(&mut rng, 10, 1.0), 10);
        for _ in 0..1000 {
            let k = binomial(&mut rng, 1 << 40, 0.37);
            assert!(k <= 1 << 40);
            let mean = (1u64 << 40) as f64 * 0.37;
            assert!((k as f64 - mean).abs() < 10.0 * (mean * 0.63).sqrt(), "{k}");
        }
    }

    #[test]
    fn geometric_matches_its_tail() {
        let mut rng = Rng::new(5);
        for &s in &[0.9, 0.4, 0.05, 0.001] {
            let draws = 200_000;
            let xs: Vec<u64> = (0..draws).map(|_| geometric(&mut rng, s)).collect();
            let mean = xs.iter().sum::<u64>() as f64 / draws as f64;
            let want = (1.0 - s) / s;
            let sd = ((1.0 - s) / (s * s) / draws as f64).sqrt();
            assert!(
                (mean - want).abs() < 6.0 * sd + 1e-9,
                "s {s}: {mean} vs {want}"
            );
            let zero = xs.iter().filter(|&&x| x == 0).count() as f64 / draws as f64;
            let sd0 = (s * (1.0 - s) / draws as f64).sqrt();
            assert!((zero - s).abs() < 6.0 * sd0, "s {s}: P(0) {zero}");
        }
        assert_eq!(geometric(&mut rng, 1.0), 0);
    }

    #[test]
    fn multinomial_conserves_and_matches_means() {
        let mut rng = Rng::new(8);
        let w = [3.0, 0.0, 1.5, 0.5, 5.0];
        let total: f64 = w.iter().sum();
        let mut sums = [0u64; 5];
        let mut out = [0u64; 5];
        for _ in 0..20_000 {
            multinomial(&mut rng, 1000, &w, &mut out);
            assert_eq!(out.iter().sum::<u64>(), 1000);
            assert_eq!(out[1], 0);
            for (s, o) in sums.iter_mut().zip(&out) {
                *s += o;
            }
        }
        for (s, &wi) in sums.iter().zip(&w) {
            let mean = *s as f64 / 20_000.0;
            assert!((mean - 1000.0 * wi / total).abs() < 1.0, "{mean}");
        }
    }
}
