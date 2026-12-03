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
    if n <= BERNOULLI_N {
        return bernoulli_trials(rng, n, p);
    }
    // Symmetric in p ↔ 1 − p: sample the side with the smaller mean.
    let (q, flip) = if p > 0.5 { (1.0 - p, true) } else { (p, false) };
    let mean = n as f64 * q;
    let k = if mean >= INVERSION_MEAN {
        btrs(rng, n, q)
    } else if n <= BERNOULLI_N_LOW_MEAN {
        bernoulli_trials(rng, n, q)
    } else {
        binv(rng, n, q)
    };
    if flip {
        n - k
    } else {
        k
    }
}

/// The binomial is drawn by inversion ([`binv`]) below this mean and by rejection ([`btrs`],
/// which needs a mean of at least 10) from it on.
pub const INVERSION_MEAN: f64 = 10.0;
/// Up to this many trials the binomial counts them one by one ([`bernoulli_trials`]); a
/// trial costs about a nanosecond, which beats setting up either algorithm.
pub const BERNOULLI_N: u64 = 48;
/// The same below [`INVERSION_MEAN`], where the alternative is the slower [`binv`] walk.
pub const BERNOULLI_N_LOW_MEAN: u64 = 128;

/// `n` trials of probability `p`, one uniform each, counted.
fn bernoulli_trials(rng: &mut Rng, n: u64, p: f64) -> u64 {
    let t = chance_threshold(p);
    (0..n).filter(|_| rng.next_u64() < t).count() as u64
}

/// Inversion (Kachitvichyanukul and Schmeiser's BINV): walk the CDF from 0. Used when the mean
/// `n × p` is below [`INVERSION_MEAN`] (and p ≤ 0.5), so the walk is short and `q^n` doesn't
/// underflow (it is at least e^-11 here, with n above [`BERNOULLI_N_LOW_MEAN`]).
fn binv(rng: &mut Rng, n: u64, p: f64) -> u64 {
    // P(X > 110) is below 1e-60 at these means; a walk that long is a rounding artefact
    // (u within an ulp of 1), so it starts over.
    const MAX_X: u64 = 110;
    let mut u = rng.next_f64();
    // The union bound gives a cheap lower bound on P(X = 0).
    if u <= 1.0 - n as f64 * p {
        return 0;
    }
    let q = 1.0 - p;
    let s = p / q;
    let a = (n as f64 + 1.0) * s;
    let r0 = libm::exp(n as f64 * libm::log1p(-p));
    'outer: loop {
        let mut r = r0;
        let mut x = 0;
        while u > r {
            u -= r;
            x += 1;
            if x > MAX_X {
                u = rng.next_f64();
                continue 'outer;
            }
            r *= a / x as f64 - s;
        }
        return x;
    }
}

/// Hörmann's transformed rejection with squeeze (BTRS, from "The generation of binomial
/// random variates", J. Statist. Comput. Simul. 46, 1993; the variant TensorFlow and JAX use).
/// `p <= 0.5` and `n × p >= 10`, where Hörmann shows the hat dominates and the squeeze holds
/// (`tests::btrs_hat_and_squeeze_bound_the_pmf` checks both on a grid).
///
/// The proposal x = (2a / u_s + b) u + c, with u uniform on [−½, ½) and u_s = ½ − |u|, has
/// dx / du = a / u_s² + b, so accepting k = ⌊x⌋ when v α / (a / u_s² + b) ≤ f(k) / f(m) (v
/// uniform) gives exactly f wherever that hat is at least f(k) / f(m). The final test takes
/// f(k) / f(m) as a product of whole terms near the mode ([`Btrs::ratio`]) and from Loader's
/// saddle-point form ([`ln_pmf`]) further out; both are accurate to a few ulps.
fn btrs(rng: &mut Rng, n: u64, p: f64) -> u64 {
    let h = Btrs::new(n, p);
    let mut ln_fm = f64::NAN;
    loop {
        let u = rng.next_f64() - 0.5;
        let v = rng.next_f64();
        let (k, us) = h.propose(u);
        // u = −½ gives u_s = 0 and k = −∞, rejected here.
        if k < 0.0 || k > h.n {
            continue;
        }
        if us >= 0.07 && v <= h.v_r {
            return k as u64;
        }
        let hat = h.hat(us);
        if (k - h.m).abs() <= RATIO_STEPS && h.n < RATIO_MAX_N {
            let (num, den) = h.ratio(k);
            if v * hat * den <= num {
                return k as u64;
            }
            continue;
        }
        if ln_fm.is_nan() {
            ln_fm = ln_pmf(h.n, p, h.m);
        }
        if libm::log(v * hat) <= ln_pmf(h.n, p, k) - ln_fm {
            return k as u64;
        }
    }
}

/// The constants of [`btrs`] for one (n, p).
struct Btrs {
    n: f64,
    p: f64,
    q: f64,
    a: f64,
    b: f64,
    c: f64,
    v_r: f64,
    alpha: f64,
    /// The mode, ⌊(n + 1) p⌋.
    m: f64,
}

impl Btrs {
    #[inline(always)]
    fn new(n: u64, p: f64) -> Self {
        let n = n as f64;
        let q = 1.0 - p;
        let spq = (n * p * q).sqrt();
        let b = 1.15 + 2.53 * spq;
        Btrs {
            n,
            p,
            q,
            a: -0.0873 + 0.0248 * b + 0.01 * p,
            b,
            c: n * p + 0.5,
            v_r: 0.92 - 4.2 / b,
            alpha: (2.83 + 5.1 / b) * spq,
            m: ((n + 1.0) * p).floor(),
        }
    }

    /// The proposal for u in [−½, ½): k (not yet checked against 0..=n) and u_s = ½ − |u|.
    #[inline(always)]
    fn propose(&self, u: f64) -> (f64, f64) {
        let us = 0.5 - u.abs();
        (((2.0 * self.a / us + self.b) * u + self.c).floor(), us)
    }

    /// The hat over f / f(m) at u_s: one over the proposal's density, times α.
    #[inline(always)]
    fn hat(&self, us: f64) -> f64 {
        self.alpha / (self.a / (us * us) + self.b)
    }

    /// f(k) / f(m) as a ratio (numerator, denominator) of two products of whole terms,
    /// without division or logarithm: f(i) / f(i − 1) = (n − i + 1) p / (i q).
    #[inline(always)]
    fn ratio(&self, k: f64) -> (f64, f64) {
        let (mut up, mut down) = (1.0, 1.0);
        let (lo, hi) = if k > self.m { (self.m, k) } else { (k, self.m) };
        let mut i = lo + 1.0;
        while i <= hi {
            up *= (self.n - i + 1.0) * self.p;
            down *= i * self.q;
            i += 1.0;
        }
        if k > self.m {
            (up, down)
        } else {
            (down, up)
        }
    }
}

/// [`btrs`] takes f(k) / f(m) as a product when k is at most this many steps from the mode and
/// n is below [`RATIO_MAX_N`], so neither product can overflow: (2^32)^16 = 2^512.
const RATIO_STEPS: f64 = 16.0;
const RATIO_MAX_N: f64 = 4_294_967_296.0;

/// ln P(X = x) for X ~ Binomial(n, p), up to a constant that only depends on (n, p), in
/// Loader's saddle-point form ("Fast and accurate computation of binomial probabilities",
/// 2000): stirlerr(n) − stirlerr(x) − stirlerr(n − x) − bd0(x, np) − bd0(n − x, nq) −
/// ½ ln(x (n − x) / n). Every term is small near the mode and computed without cancellation, so
/// differences of it are accurate even at n = 2^40, where BTPE's form loses digits.
fn ln_pmf(n: f64, p: f64, x: f64) -> f64 {
    let (np, nq) = (n * p, n * (1.0 - p));
    if x == 0.0 {
        return -np - bd0(n, nq) - stirlerr(n) + HALF_LN_2PI;
    }
    if x == n {
        return -nq - bd0(n, np) - stirlerr(n) + HALF_LN_2PI;
    }
    -stirlerr(x) - stirlerr(n - x) - bd0(x, np) - bd0(n - x, nq) - 0.5 * libm::log(x * (n - x) / n)
}

const HALF_LN_2PI: f64 = 0.918_938_533_204_672_8;

/// Loader's bd0(x, M) = x ln(x / M) + M − x, by its series in v = (x − M) / (x + M) near M.
fn bd0(x: f64, m: f64) -> f64 {
    let d = x - m;
    if d.abs() < 0.1 * (x + m) {
        let v = d / (x + m);
        let v2 = v * v;
        let mut sum = d * v;
        let mut term = 2.0 * x * v;
        for j in (3..).step_by(2) {
            term *= v2;
            let next = sum + term / j as f64;
            if next == sum {
                return sum;
            }
            sum = next;
        }
    }
    x * libm::log(x / m) + m - x
}

/// stirlerr(x) = ln x! − (x + ½) ln x + x − ½ ln 2π for whole x ≥ 1: a table below 16 (from
/// 60-digit arithmetic) and Stirling's series from there, where its error is below 2e-16.
fn stirlerr(x: f64) -> f64 {
    const TABLE: [f64; 16] = [
        0.0,
        0.081_061_466_795_327_26,
        0.041_340_695_955_409_3,
        0.027_677_925_684_998_34,
        0.020_790_672_103_765_093,
        0.016_644_691_189_821_193,
        0.013_876_128_823_070_748,
        0.011_896_709_945_891_77,
        0.010_411_265_261_972_096,
        0.009_255_462_182_712_733,
        0.008_330_563_433_362_87,
        0.007_573_675_487_951_841,
        0.006_942_840_107_209_53,
        0.006_408_994_188_004_207,
        0.005_951_370_112_758_847_5,
        0.005_554_733_551_962_801,
    ];
    if x < 16.0 {
        TABLE[x as usize]
    } else {
        stirling(x)
    }
}

fn stirling(a: f64) -> f64 {
    let a2 = a * a;
    (13860.0 - (462.0 - (132.0 - (99.0 - 140.0 / a2) / a2) / a2) / a2) / a / 166320.0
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

/// Failures before the r-th success. Mixing Poisson with a Gamma(r, 1)
/// rate scaled by (1 - s) / s gives the sum of r geometric variates.
pub fn negative_binomial(rng: &mut Rng, r: u64, s: f64) -> u64 {
    let scale = (1.0 - s) / s;
    if r < 8 || scale == 0.0 {
        return geometric_sum(rng, r, s);
    }
    let mean = gamma(rng, r as f64) * scale;
    poisson(rng, mean)
}

/// Marsaglia and Tsang (2000), unit scale and shape ≥ 1.
fn gamma(rng: &mut Rng, shape: f64) -> f64 {
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let x = loop {
            let a = 2.0 * rng.next_f64() - 1.0;
            let b = 2.0 * rng.next_f64() - 1.0;
            let rr = a * a + b * b;
            if rr > 0.0 && rr < 1.0 {
                break a * (-2.0 * libm::log(rr) / rr).sqrt();
            }
        };
        let v = 1.0 + c * x;
        if v <= 0.0 {
            continue;
        }
        let v3 = v * v * v;
        let (u, x2) = (rng.next_f64(), x * x);
        if u < 1.0 - 0.0331 * x2 * x2 || libm::log(u) < 0.5 * x2 + d * (1.0 - v3 + libm::log(v3)) {
            return d * v3;
        }
    }
}

/// Inversion for small means and Hörmann's transformed rejection (PTRS, 1993).
fn poisson(rng: &mut Rng, mean: f64) -> u64 {
    if mean < 10.0 {
        let mut p = libm::exp(-mean);
        let mut u = rng.next_f64();
        let mut k = 0;
        while u > p {
            u -= p;
            k += 1;
            p *= mean / k as f64;
            if k == 110 {
                // The remaining mass is below the precision of the uniform draw.
                u = rng.next_f64();
                p = libm::exp(-mean);
                k = 0;
            }
        }
        return k;
    }
    let b = 0.931 + 2.53 * mean.sqrt();
    let a = -0.059 + 0.02483 * b;
    let inv_a = 1.1239 + 1.1328 / (b - 3.4);
    let v_r = 0.9277 - 3.6224 / (b - 2.0);
    loop {
        let (u, v) = (rng.next_f64() - 0.5, rng.next_f64());
        let us = 0.5 - u.abs();
        if us <= 0.0 {
            continue;
        }
        let k = ((2.0 * a / us + b) * u + mean + 0.43).floor();
        if k < 0.0 || (us < 0.013 && v > us) {
            continue;
        }
        if us >= 0.07 && v <= v_r {
            return k as u64;
        }
        let ln_p = if k < 16.0 {
            -mean + k * libm::log(mean) - (2..=k as u64).map(|i| libm::log(i as f64)).sum::<f64>()
        } else {
            // Write the deviance as a convergent series near the mode, where
            // k × log(k / mean) and mean − k would cancel.
            let ratio = (k - mean) / (k + mean);
            let deviance = if ratio.abs() < 0.1 {
                let mut sum = (k - mean) * ratio;
                let mut term = 2.0 * k * ratio;
                for j in (3..).step_by(2) {
                    term *= ratio * ratio;
                    let next = sum + term / j as f64;
                    if next == sum {
                        break;
                    }
                    sum = next;
                }
                sum
            } else {
                k * libm::log(k / mean) + mean - k
            };
            -deviance - 0.5 * libm::log(2.0 * std::f64::consts::PI * k) - stirling(k)
        };
        if libm::log(v * inv_a / (a / (us * us) + b)) <= ln_p {
            return k as u64;
        }
    }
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

/// Histogram of hits per slot for independent uniform shots. Independent Poisson
/// counts conditioned on their sum are multinomial. If the drawn total is short,
/// add uniform shots; if it is long, remove uniformly chosen shots. Either
/// correction produces the required multinomial even conditional on the old total.
pub fn occupancy(
    rng: &mut Rng,
    slots: u64,
    shots: u64,
    counts: &mut Vec<u64>,
    out: &mut Vec<(u64, u64)>,
) {
    out.clear();
    if shots <= 1 || slots == 1 {
        if shots == 1 && slots > 1 {
            out.push((0, slots - 1));
            out.push((1, 1));
        } else {
            out.push((shots, slots));
        }
        return;
    }

    let rate = shots as f64 / slots as f64;
    if rate > 8.0 || slots <= 8 {
        let mut left = shots;
        for remaining in (1..=slots).rev() {
            if left == 0 {
                out.push((0, remaining));
                break;
            }
            let hits = binomial(rng, left, 1.0 / remaining as f64);
            out.push((hits, 1));
            left -= hits;
        }
        out.sort_unstable_by_key(|&(hits, _)| hits);
        let mut len = 0;
        for i in 0..out.len() {
            let (hits, count) = out[i];
            if len > 0 && out[len - 1].0 == hits {
                out[len - 1].1 += count;
            } else {
                out[len] = (hits, count);
                len += 1;
            }
        }
        out.truncate(len);
        return;
    }

    counts.clear();
    let mut total = 0;
    if shots >= 64 && slots <= u32::MAX as u64 && shots <= u32::MAX as u64 {
        let mut p = libm::exp(-rate);
        let mut tail = 1.0;
        let mut remaining = slots;
        while remaining > 0 {
            let x = counts.len() as u64;
            // Avoid cancellation in the small conditional tail.
            if tail < 1e-6 {
                let mut term = p;
                tail = p;
                let mut k = x;
                loop {
                    k += 1;
                    term *= rate / k as f64;
                    let next = tail + term;
                    if next == tail {
                        break;
                    }
                    tail = next;
                }
            }
            let count = binomial(rng, remaining, p / tail);
            counts.push(count);
            total += x * count;
            remaining -= count;
            tail -= p;
            p *= rate / (x + 1) as f64;
        }
    } else if rate <= 0.125 && shots >= 16 {
        // The number of occupied slots never exceeds shots. Only a
        // `shots / slots` share of throws can possibly revisit one, so generate
        // their positions geometrically and account for the rest in bulk.
        counts.extend([slots, 0]);
        let ln_fail = libm::log1p(-rate);
        while total < shots {
            let skip = ((libm::log(1.0 - rng.next_f64()) / ln_fail) as u64).min(shots - total);
            counts[0] -= skip;
            counts[1] += skip;
            total += skip;
            if total == shots {
                break;
            }
            let mut slot = rng.below(shots);
            let mut hits = 1;
            while hits < counts.len() && slot >= counts[hits] {
                slot -= counts[hits];
                hits += 1;
            }
            if hits == counts.len() {
                hits = 0;
            }
            counts[hits] -= 1;
            if hits + 1 == counts.len() {
                counts.push(1);
            } else {
                counts[hits + 1] += 1;
            }
            total += 1;
        }
    } else {
        counts.push(slots);
    }

    while total < shots {
        let mut pick = rng.below(slots);
        let mut x = 0;
        while pick >= counts[x] {
            pick -= counts[x];
            x += 1;
        }
        counts[x] -= 1;
        if x + 1 == counts.len() {
            counts.push(1);
        } else {
            counts[x + 1] += 1;
        }
        total += 1;
    }
    while total > shots {
        let mut pick = rng.below(total);
        let mut x = 1;
        while pick >= x as u64 * counts[x] {
            pick -= x as u64 * counts[x];
            x += 1;
        }
        counts[x] -= 1;
        counts[x - 1] += 1;
        total -= 1;
    }
    out.extend(
        counts
            .iter()
            .enumerate()
            .filter(|&(_, &count)| count != 0)
            .map(|(hits, &count)| (hits as u64, count)),
    );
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

    fn check_pmf(counts: &[u64], probs: &[f64], case: impl std::fmt::Debug) {
        let draws = counts.iter().sum();
        let (stat, df) = chi2(counts, probs, draws);
        assert!(
            stat < df as f64 + 6.0 * (2.0 * df as f64).sqrt() + 20.0,
            "{case:?}: chi2 {stat:.1} on {df} df"
        );
    }

    #[test]
    fn occupancy_matches_exact_histograms() {
        use std::collections::BTreeMap;

        const SLOTS: u64 = 9;
        const SHOTS: u32 = 4;
        let arrangements = SLOTS.pow(SHOTS);
        let mut law = BTreeMap::new();
        for mut assignment in 0..arrangements {
            let mut hits = [0; SLOTS as usize];
            for _ in 0..SHOTS {
                hits[(assignment % SLOTS) as usize] += 1;
                assignment /= SLOTS;
            }
            let mut key = [0; SHOTS as usize + 1];
            for hits in hits {
                key[hits] += 1;
            }
            law.entry(key).or_insert((0, 0.0)).1 += 1.0 / arrangements as f64;
        }
        let (mut counts, mut hist, mut rng) = (Vec::new(), Vec::new(), Rng::new(73));
        for _ in 0..200_000 {
            occupancy(&mut rng, SLOTS, SHOTS.into(), &mut counts, &mut hist);
            let mut key = [0; SHOTS as usize + 1];
            for &(hits, count) in &hist {
                key[hits as usize] = count;
            }
            law.get_mut(&key).unwrap().0 += 1;
        }
        let (actual, expected): (Vec<_>, Vec<_>) = law.into_values().unzip();
        check_pmf(&actual, &expected, "joint occupancy");
    }

    #[test]
    fn occupied_counts_match_exact_pmf_at_switches() {
        let (mut counts, mut hist, mut rng) = (Vec::new(), Vec::new(), Rng::new(81));
        for (slots, shots) in [
            (1, 200),
            (30, 0),
            (30, 1),
            (64, 15),
            (64, 16),
            (512, 63),
            (512, 64),
            (16, 128),
            (16, 129),
            (8, 128),
            (9, 128),
            (2_000, 128),
        ] {
            let mut p = vec![0.0; slots + 1];
            p[0] = 1.0;
            for _ in 0..shots {
                for occupied in (1..=slots).rev() {
                    p[occupied] = p[occupied] * occupied as f64 / slots as f64
                        + p[occupied - 1] * (slots + 1 - occupied) as f64 / slots as f64;
                }
                p[0] = 0.0;
            }
            let mut actual = vec![0; p.len()];
            for _ in 0..80_000 {
                occupancy(&mut rng, slots as u64, shots, &mut counts, &mut hist);
                assert_eq!(hist.iter().map(|&(_, c)| c).sum::<u64>(), slots as u64);
                assert_eq!(hist.iter().map(|&(h, c)| h * c).sum::<u64>(), shots);
                let empty = hist
                    .first()
                    .filter(|&&(hits, _)| hits == 0)
                    .map_or(0, |&(_, c)| c);
                actual[slots - empty as usize] += 1;
            }
            check_pmf(&actual, &p, (slots, shots));
        }
    }

    #[test]
    fn poissonized_occupancy_matches_maximum_load_pmf() {
        const SLOTS: usize = 16;
        const SHOTS: usize = 128;
        const TAIL: usize = 28;
        let cdf = |cap: usize| {
            // Peel off one slot at a time, conditioning on its exact binomial load.
            let mut last = std::array::from_fn::<_, { SHOTS + 1 }, _>(|k| (k <= cap) as u8 as f64);
            for slots in 2..=SLOTS {
                last = std::array::from_fn(|k| {
                    let mut weight = (1.0 - 1.0 / slots as f64).powi(k as i32);
                    let mut p = weight * last[k];
                    for j in 1..=k.min(cap) {
                        weight *= (k + 1 - j) as f64 / (j * (slots - 1)) as f64;
                        p += weight * last[k - j];
                    }
                    p
                });
            }
            last[SHOTS]
        };
        let mut p = Vec::new();
        let mut prev = 0.0;
        for max in 0..TAIL {
            let c = cdf(max);
            p.push((c - prev).max(0.0));
            prev = c;
        }
        p.push(1.0 - prev);
        let (mut counts, mut hist, mut rng) = (Vec::new(), Vec::new(), Rng::new(89));
        let mut actual = vec![0; p.len()];
        for _ in 0..240_000 {
            occupancy(&mut rng, SLOTS as u64, SHOTS as u64, &mut counts, &mut hist);
            actual[(hist.last().unwrap().0 as usize).min(TAIL)] += 1;
        }
        check_pmf(&actual, &p, "maximum occupancy");
    }

    #[test]
    fn poisson_and_negative_binomial_match_their_pmfs() {
        let mut rng = Rng::new(991);
        for mean in [0.0_f64, 0.07, 9.99, 10.0, 100.0, 10_000.0] {
            let end = (mean + 12.0 * mean.sqrt() + 15.0) as usize;
            let mut actual = vec![0; end + 1];
            let mut expected = vec![0.0; end + 1];
            if mean == 0.0 {
                expected[0] = 1.0;
            } else {
                for (k, p) in expected.iter_mut().enumerate() {
                    *p = (k as f64 * mean.ln() - mean - libm::lgamma(k as f64 + 1.0)).exp();
                }
            }
            for _ in 0..160_000 {
                actual[poisson(&mut rng, mean) as usize] += 1;
            }
            check_pmf(&actual, &expected, mean);
        }
        for (r, s) in [
            (0, 0.5_f64),
            (8, 1.0),
            (7, 0.2),
            (8, 0.2),
            (15, 0.51),
            (100, 0.8),
            (250, 0.2),
        ] {
            let mean = r as f64 * (1.0 - s) / s;
            let end = (mean + 14.0 * (mean / s).sqrt() + 70.0) as usize;
            let mut actual = vec![0; end + 1];
            let mut expected = vec![0.0; end + 1];
            if r == 0 || s == 1.0 {
                expected[0] = 1.0;
            } else {
                for (k, p) in expected.iter_mut().enumerate() {
                    let k = k as f64;
                    let r = r as f64;
                    *p = (libm::lgamma(k + r) - libm::lgamma(r) - libm::lgamma(k + 1.0)
                        + r * s.ln()
                        + k * (1.0 - s).ln())
                    .exp();
                }
            }
            let draws = if r == 15 { 2_000_000 } else { 160_000 };
            for _ in 0..draws {
                actual[negative_binomial(&mut rng, r, s) as usize] += 1;
            }
            check_pmf(&actual, &expected, (r, s));
            if r == 15 {
                let zeros = expected[0] * draws as f64;
                assert!((actual[0] as f64 - zeros).abs() < 5.0 * zeros.sqrt());
            }
        }
    }

    /// Stage 6 review: the Poisson sampler alone, at 10^8 draws per mean, so a cell error of a
    /// few 1e-5 (the size of stage 5c's BTPE bug) shows: inversion just below 10, PTRS just
    /// above, its exact log-factorial below k = 16 and Stirling above, and the series deviance
    /// near the mode at large means.
    #[test]
    #[ignore = "slow: run with --release"]
    fn poisson_matches_its_pmf_at_high_power() {
        const DRAWS: u64 = 100_000_000;
        let mut rng = Rng::new(4242);
        let mut failures = Vec::new();
        for mean in [
            9.999_f64, 10.0, 10.5, 12.0, 15.5, 16.0, 25.0, 100.0, 1e4, 1e6,
        ] {
            let end = (mean + 14.0 * mean.sqrt() + 30.0) as usize;
            let probs: Vec<f64> = (0..=end)
                .map(|k| (k as f64 * mean.ln() - mean - libm::lgamma(k as f64 + 1.0)).exp())
                .collect();
            let mut counts = vec![0u64; end + 2];
            for _ in 0..DRAWS {
                counts[(poisson(&mut rng, mean) as usize).min(end + 1)] += 1;
            }
            // Per cell z, and a chi-square over cells pooled to at least 20 expected.
            let (mut stat, mut df, mut z_max) = (0.0, 0usize, 0.0f64);
            let (mut e_acc, mut o_acc) = (0.0, 0.0);
            for (k, &p) in probs.iter().enumerate() {
                let e = p * DRAWS as f64;
                if e >= 20.0 {
                    z_max = z_max.max((counts[k] as f64 - e).abs() / e.sqrt());
                }
                e_acc += e;
                o_acc += counts[k] as f64;
                if e_acc >= 20.0 {
                    stat += (o_acc - e_acc).powi(2) / e_acc;
                    df += 1;
                    (e_acc, o_acc) = (0.0, 0.0);
                }
            }
            o_acc += counts[end + 1] as f64;
            stat += (o_acc - e_acc).powi(2) / e_acc.max(1e-9);
            let z_chi = (stat - df as f64) / (2.0 * df as f64).sqrt();
            let line = format!("poisson({mean}): chi2 {stat:.0} on {df} df (z {z_chi:.2}), max cell |z| {z_max:.2}");
            eprintln!("{line}");
            if z_chi > 6.0 || z_max > 5.5 {
                failures.push(line);
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Stage 6 round 2 moved the switch from inversion to BTPE from a mean of 10 to 20: the
    /// binomial at 5 × 10^7 draws per case on both sides of the old and the new switch, with
    /// small and large n and the p > 0.5 flip.
    #[test]
    #[ignore = "slow: run with --release"]
    fn binomial_matches_its_pmf_at_high_power() {
        const DRAWS: u64 = 50_000_000;
        let mut rng = Rng::new(2020);
        let mut failures = Vec::new();
        for &(n, p) in &[
            (40u64, 0.24975),
            (1_000, 0.01),
            (40, 0.49975),
            (2_000, 0.009_995),
            (20_000, 0.000_999_5),
            (2_000, 0.01),
            (40, 0.5),
            (100, 0.25),
            (2_500, 0.992),
            (30, 0.6667),
        ] {
            let probs = pmf(n, p);
            let mut counts = vec![0u64; n as usize + 1];
            for _ in 0..DRAWS {
                counts[binomial(&mut rng, n, p) as usize] += 1;
            }
            let (mut stat, mut df, mut z_max) = (0.0, 0usize, 0.0f64);
            let (mut e_acc, mut o_acc) = (0.0, 0.0);
            for (k, &q) in probs.iter().enumerate() {
                let e = q * DRAWS as f64;
                if e >= 20.0 {
                    z_max = z_max.max((counts[k] as f64 - e).abs() / e.sqrt());
                }
                e_acc += e;
                o_acc += counts[k] as f64;
                if e_acc >= 20.0 {
                    stat += (o_acc - e_acc).powi(2) / e_acc;
                    df += 1;
                    (e_acc, o_acc) = (0.0, 0.0);
                }
            }
            stat += (o_acc - e_acc).powi(2) / e_acc.max(1e-9);
            let z_chi = (stat - df as f64) / (2.0 * df as f64).sqrt();
            let line = format!(
                "binomial({n}, {p}): chi2 {stat:.0} on {df} df (z {z_chi:.2}), max cell |z| {z_max:.2}"
            );
            eprintln!("{line}");
            if z_chi > 6.0 || z_max > 5.5 {
                failures.push(line);
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// ln(f(k) / f(m)) for k in `lo..=hi` around the mode m of Binomial(n, p), by summing
    /// ln((n − i + 1) p / (i q)) step by step from m: independent of [`ln_pmf`] and [`Btrs`].
    fn ln_ratio_window(n: f64, p: f64, m: f64, lo: f64, hi: f64) -> Vec<f64> {
        assert!(lo == lo.floor() && hi == hi.floor() && lo <= m && m <= hi);
        let q = 1.0 - p;
        let len = (hi - lo) as usize + 1;
        let mut out = vec![0.0; len];
        let at = (m - lo) as usize;
        for j in at + 1..len {
            let i = lo + j as f64;
            out[j] = out[j - 1] + (((n - i + 1.0) * p) / (i * q)).ln();
        }
        for j in (0..at).rev() {
            let i = lo + j as f64 + 1.0;
            out[j] = out[j + 1] - (((n - i + 1.0) * p) / (i * q)).ln();
        }
        out
    }

    /// The window of Binomial(n, p) outside which the PMF is below e^-700 of the mode's (or
    /// the whole support), and the exact PMF on it, normalized.
    fn pmf_window(n: u64, p: f64) -> (u64, Vec<f64>) {
        let nf = n as f64;
        let m = ((nf + 1.0) * p).floor();
        let sd = (nf * p * (1.0 - p)).sqrt();
        let lo = (m - 40.0 * sd - 60.0).max(0.0).floor();
        let hi = (m + 40.0 * sd + 60.0).min(nf).ceil();
        let ln = ln_ratio_window(nf, p, m, lo, hi);
        let probs: Vec<f64> = ln.iter().map(|l| l.exp()).collect();
        let total: f64 = probs.iter().sum();
        (lo as u64, probs.iter().map(|x| x / total).collect())
    }

    /// The (n, p) every BTRS check runs on: means from exactly 10 up, p from 1e-11 to ½, n up
    /// to 2^40, and both sides of the product/logarithm switches in the final test.
    const BTRS_CASES: [(u64, f64); 14] = [
        (20, 0.5),
        (21, 0.476_2),
        (49, 0.3),
        (129, 0.077_6),
        (1_000, 0.01),
        (10_000_000, 1e-6),
        (40, 0.25),
        (100, 0.5),
        (1_000, 0.3),
        (100_000, 0.5),
        (1 << 20, 0.000_1),
        (1 << 33, 30.0 / 8_589_934_592.0),
        (1 << 40, 1e-11),
        (1 << 40, 1e-4),
    ];

    /// BTRS is exact only if, for every u that proposes k, the hat α / (a / u_s² + b) is at
    /// least f(k) / f(m) (Hörmann proves it for means of 10 and up), and its squeeze (accept
    /// at once when u_s ≥ 0.07 and v ≤ v_r) only accepts below f(k) / f(m). Checked on a grid
    /// of 400,000 values of u per case, against an independent f(k) / f(m). Both margins
    /// shrink as the standard deviation grows and settle near −4.6e-3 (in ln) from about 10^4
    /// on, so the last cases, up to a standard deviation of 5 × 10^5, stand for every larger n.
    /// Beyond 12 standard deviations f(k) / f(m) is below e^-72 while the hat falls off only as
    /// 1 / (x − c)², so the check stops there.
    #[test]
    fn btrs_hat_and_squeeze_bound_the_pmf() {
        const GRID: usize = 400_000;
        let large = [
            (1_000_000, 0.5),
            (10_000_000, 0.3),
            (100_000_000, 0.5),
            (1 << 36, 0.5),
            (1 << 40, 0.37),
        ];
        for &(n, p) in BTRS_CASES.iter().chain(&large) {
            let h = Btrs::new(n, p);
            let sd = (h.n * p * h.q).sqrt();
            let lo = (h.m - 12.0 * sd - 100.0).max(0.0).floor();
            let hi = (h.m + 12.0 * sd + 100.0).min(h.n).ceil();
            let ln = ln_ratio_window(h.n, p, h.m, lo, hi);
            let (mut worst_hat, mut worst_squeeze) = (f64::MIN, f64::MIN);
            for i in 0..GRID {
                let u = -0.5 + (i as f64 + 0.5) / GRID as f64;
                let (k, us) = h.propose(u);
                if k < 0.0 || k > h.n {
                    continue;
                }
                if k < lo || k > hi {
                    continue;
                }
                let g = ln[(k - lo) as usize];
                let hat = h.hat(us).ln();
                worst_hat = worst_hat.max(g - hat);
                if us >= 0.07 {
                    worst_squeeze = worst_squeeze.max(h.v_r.ln() + hat - g);
                }
            }
            eprintln!("({n}, {p}): hat margin {worst_hat:.2e}, squeeze margin {worst_squeeze:.2e}");
            assert!(
                worst_hat <= 1e-9 && worst_squeeze <= 1e-9,
                "({n}, {p}): ln f/f(m) exceeds the hat by {worst_hat:e}, the squeeze exceeds \
                 it by {worst_squeeze:e}"
            );
        }
    }

    /// The two forms [`btrs`] tests acceptance with, the product [`Btrs::ratio`] and the
    /// logarithms of [`ln_pmf`], against the step-by-step sum, from the mode out to 30
    /// standard deviations (and to 0 and n where those are near).
    #[test]
    fn btrs_acceptance_ratios_match_the_pmf() {
        for &(n, p) in &BTRS_CASES {
            let h = Btrs::new(n, p);
            let sd = (h.n * p * h.q).sqrt();
            let lo = (h.m - 30.0 * sd).max(0.0).floor();
            let hi = (h.m + 30.0 * sd).min(h.n).floor();
            let ln = ln_ratio_window(h.n, p, h.m, lo, hi);
            let ln_fm = ln_pmf(h.n, p, h.m);
            let step = ((hi - lo) / 2_000.0).max(1.0).floor();
            let mut k = lo;
            while k <= hi {
                let want = ln[(k - lo) as usize];
                let got = ln_pmf(h.n, p, k) - ln_fm;
                // Both sides carry rounding of order 1e-16 per step from the mode.
                let tol = 1e-12 * (1.0 + want.abs()) + 1e-15 * (k - h.m).abs();
                assert!(
                    (got - want).abs() <= tol,
                    "ln_pmf({n}, {p}, {k}): {got} against {want}"
                );
                if (k - h.m).abs() <= RATIO_STEPS && h.n < RATIO_MAX_N {
                    let (num, den) = h.ratio(k);
                    let got = (num / den).ln();
                    assert!(
                        (got - want).abs() <= 1e-13 * (1.0 + want.abs()),
                        "ratio({n}, {p}, {k}): {got} against {want}"
                    );
                }
                k += if (k - h.m).abs() <= 2.0 * RATIO_STEPS {
                    1.0
                } else {
                    step
                };
            }
        }
    }

    /// [`stirlerr`]'s table against ln x! − (x + ½) ln x + x − ½ ln 2π summed directly
    /// (which loses under 1e-14 to cancellation up to 15), and its series against values
    /// from 60-digit arithmetic.
    #[test]
    fn stirlerr_matches_its_definition() {
        let mut ln_fact = 0.0;
        for x in 1..16u32 {
            let xf = x as f64;
            ln_fact += xf.ln();
            let direct = ln_fact - (xf + 0.5) * xf.ln() + xf - HALF_LN_2PI;
            let got = stirlerr(xf);
            assert!(
                (got - direct).abs() < 1e-14,
                "stirlerr({x}): {got} against {direct}"
            );
        }
        for (x, want) in [
            (16.0, 0.005_207_655_919_609_640_4),
            (17.0, 0.004_901_395_948_434_738),
            (20.0, 0.004_166_319_691_996_922),
            (25.0, 0.003_333_155_636_728_093),
            (30.0, 0.002_777_674_929_752_693_6),
            (40.0, 0.002_083_289_938_302_421_8),
            (100.0, 0.000_833_330_555_634_914_7),
        ] {
            let got = stirlerr(x);
            // The series is cut after its x^-9 term: off by 1.1e-16 at 16, less beyond.
            assert!((got - want).abs() < 1.5e-16, "stirlerr({x}): {got}");
        }
    }

    /// Stage 6 round 3 rebuilt the binomial: Bernoulli trials up to n = 48 (and up to 128
    /// below a mean of 10), BINV below a mean of 10, BTRS from 10 on. 5 × 10^7 draws per case
    /// on both sides of every switch, with tiny p, huge n and the p > ½ flip. Each case is
    /// checked by pooled chi-square, by the largest single-cell |z|, and by both tails: the
    /// pooled cells at the two ends of the support, with at least 20 draws expected, which
    /// hold probabilities of a few times 1e-7.
    #[test]
    #[ignore = "slow: run with --release"]
    fn binomial_switches_match_their_pmf_at_high_power() {
        const DRAWS: u64 = 50_000_000;
        let mut rng = Rng::new(2026);
        let mut failures = Vec::new();
        for &(n, p) in &[
            (48u64, 0.3),
            (48, 0.9),
            (49, 0.3),
            (49, 0.7),
            (49, 0.1),
            (128, 0.077_9),
            (129, 0.077_5),
            (129, 0.077_6),
            (129, 0.922_4),
            (1_000, 0.009_999),
            (1_000, 0.01),
            (10_000_000, 1e-6),
            (1_000_000_000, 5e-9),
            (50, 0.5),
            (1_000, 0.3),
            (100_000, 0.5),
            (1 << 33, 30.0 / 8_589_934_592.0),
            (1 << 33, 0.5),
        ] {
            let (lo, probs) = pmf_window(n, p);
            let mut counts = vec![0u64; probs.len()];
            for _ in 0..DRAWS {
                let k = binomial(&mut rng, n, p);
                assert!(
                    k >= lo && k - lo < probs.len() as u64,
                    "({n}, {p}) drew {k}"
                );
                counts[(k - lo) as usize] += 1;
            }
            let (mut stat, mut cells, mut z_max) = (0.0, Vec::new(), 0.0f64);
            let (mut e_acc, mut o_acc) = (0.0, 0.0);
            for (k, &q) in probs.iter().enumerate() {
                let e = q * DRAWS as f64;
                if e >= 20.0 {
                    z_max = z_max.max((counts[k] as f64 - e).abs() / e.sqrt());
                }
                e_acc += e;
                o_acc += counts[k] as f64;
                if e_acc >= 20.0 {
                    stat += (o_acc - e_acc).powi(2) / e_acc;
                    cells.push((o_acc, e_acc));
                    (e_acc, o_acc) = (0.0, 0.0);
                }
            }
            // The right tail: the remainder joins the last pooled cell.
            if let Some(last) = cells.last_mut() {
                stat -= (last.0 - last.1).powi(2) / last.1;
                last.0 += o_acc;
                last.1 += e_acc;
                stat += (last.0 - last.1).powi(2) / last.1;
            }
            let df = cells.len() - 1;
            let z_chi = (stat - df as f64) / (2.0 * df as f64).sqrt();
            let tail = |(o, e): (f64, f64)| (o - e) / e.sqrt();
            let (z_left, z_right) = (tail(cells[0]), tail(*cells.last().unwrap()));
            let line = format!(
                "binomial({n}, {p}): chi2 {stat:.0} on {df} df (z {z_chi:.2}), max cell |z| \
                 {z_max:.2}, tails z {z_left:.2} (p {:.1e}) and {z_right:.2} (p {:.1e})",
                cells[0].1 / DRAWS as f64,
                cells.last().unwrap().1 / DRAWS as f64,
            );
            eprintln!("{line}");
            if z_chi > 6.0 || z_max > 5.5 || z_left.abs() > 5.0 || z_right.abs() > 5.0 {
                failures.push(line);
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn binomial_matches_its_pmf() {
        // Every code path: Bernoulli trials, inversion (mean < 10), BTRS, and the p > 0.5 flip.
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
        // BTPE's left tail proposed x below 0 and had to reject it (BTRS, its replacement,
        // floors its proposals the same way). Truncating toward zero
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
