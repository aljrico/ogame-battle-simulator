//! The stage 6 samplers against their exact laws, at enough draws to see small cell errors
//! (stage 5c: a 4e-5 per-draw error in BTPE slipped past every battle-level test).
//!
//! `occupancy` is checked on its full joint histogram, enumerated exactly over every
//! partition of the shots, in each of its branches; `negative_binomial` against its PMF on
//! both sides of the Poisson switch; and the binomial's new inversion shortcut on P(0).
//!
//! `cargo test --release --test samplers -- --ignored` runs them (a few minutes).

mod common;

use common::stats::chi2_p;
use ogame_battle_simulator::{sample, Rng};
use std::collections::HashMap;

/// A cell fails beyond this many standard deviations, the whole law below this p-value.
const Z_MAX: f64 = 5.5;
const P_MIN: f64 = 1e-6;

/// Pearson chi-square of `observed` against `expected` (counts), pooling cells in the given
/// order until each pooled cell expects at least 20; plus the largest |z| of any single cell
/// that expects at least 20. Returns (p-value, df, max |z|, the cell with it).
fn chi2_and_z(observed: &[u64], expected: &[f64]) -> (f64, usize, f64, usize) {
    let (mut stat, mut df) = (0.0, 0usize);
    let (mut e_acc, mut o_acc) = (0.0, 0.0);
    let (mut z_max, mut z_at) = (0.0f64, 0);
    for (i, (&o, &e)) in observed.iter().zip(expected).enumerate() {
        if e >= 20.0 {
            let z = (o as f64 - e) / e.sqrt();
            if z.abs() > z_max {
                z_max = z.abs();
                z_at = i;
            }
        }
        e_acc += e;
        o_acc += o as f64;
        if e_acc >= 20.0 {
            stat += (o_acc - e_acc).powi(2) / e_acc;
            df += 1;
            e_acc = 0.0;
            o_acc = 0.0;
        }
    }
    if e_acc > 0.0 || o_acc > 0.0 {
        stat += (o_acc - e_acc).powi(2) / e_acc.max(1e-9);
        df += 1;
    }
    let df = df.saturating_sub(1);
    (chi2_p(stat, df), df, z_max, z_at)
}

fn ln_fact(n: u64) -> f64 {
    libm::lgamma(n as f64 + 1.0)
}

/// Every histogram of `shots` uniform shots over `slots` slots, as `occupancy` reports it:
/// (hits, slots with that many hits), ascending, zero counts left out; with its exact
/// probability slots! / ∏ m_h! × shots! / ∏ (h!)^m_h / slots^shots. Histograms below
/// `floor` are left out (their mass becomes one "other" cell).
fn exact_histograms(slots: u64, shots: u64, floor: f64) -> Vec<(Vec<(u64, u64)>, f64)> {
    fn walk(
        left: u64,
        max_part: u64,
        parts: &mut Vec<u64>,
        slots: u64,
        shots: u64,
        floor: f64,
        out: &mut Vec<(Vec<(u64, u64)>, f64)>,
    ) {
        if parts.len() as u64 > slots {
            return;
        }
        if left == 0 {
            let mut hist: Vec<(u64, u64)> = Vec::new();
            let empty = slots - parts.len() as u64;
            if empty > 0 {
                hist.push((0, empty));
            }
            for &p in parts.iter().rev() {
                match hist.last_mut() {
                    Some(last) if last.0 == p => last.1 += 1,
                    _ => hist.push((p, 1)),
                }
            }
            let mut ln_p = ln_fact(slots) + ln_fact(shots) - shots as f64 * (slots as f64).ln();
            for &(h, m) in &hist {
                ln_p -= ln_fact(m) + m as f64 * ln_fact(h);
            }
            let p = ln_p.exp();
            if p >= floor {
                out.push((hist, p));
            }
            return;
        }
        if parts.len() as u64 == slots {
            return;
        }
        for part in (1..=left.min(max_part)).rev() {
            parts.push(part);
            walk(left - part, part, parts, slots, shots, floor, out);
            parts.pop();
        }
    }
    let mut out = Vec::new();
    walk(shots, shots, &mut Vec::new(), slots, shots, floor, &mut out);
    out
}

fn check_occupancy_exact(slots: u64, shots: u64, draws: u64, seed: u64) -> Result<String, String> {
    let law = exact_histograms(slots, shots, 1e-3 / draws as f64);
    let index: HashMap<Vec<(u64, u64)>, usize> = law
        .iter()
        .enumerate()
        .map(|(i, (h, _))| (h.clone(), i))
        .collect();
    let covered: f64 = law.iter().map(|(_, p)| p).sum();
    let mut observed = vec![0u64; law.len() + 1];
    let (mut counts, mut hist, mut rng) = (Vec::new(), Vec::new(), Rng::new(seed));
    for _ in 0..draws {
        sample::occupancy(&mut rng, slots, shots, &mut counts, &mut hist);
        match index.get(&hist) {
            Some(&i) => observed[i] += 1,
            None => observed[law.len()] += 1,
        }
    }
    // Most likely histograms first, so pooling joins the rare ones.
    let mut order: Vec<usize> = (0..law.len()).collect();
    order.sort_by(|&a, &b| law[b].1.total_cmp(&law[a].1));
    let mut obs: Vec<u64> = order.iter().map(|&i| observed[i]).collect();
    let mut exp: Vec<f64> = order.iter().map(|&i| law[i].1 * draws as f64).collect();
    obs.push(observed[law.len()]);
    exp.push((1.0 - covered).max(0.0) * draws as f64);
    let (p, df, z, at) = chi2_and_z(&obs, &exp);
    let msg = format!(
        "occupancy({slots} slots, {shots} shots): {} histograms, p {p:.2e} on {df} df, max |z| {z:.2} at {:?}",
        law.len(),
        order.get(at).map(|&i| &law[i].0)
    );
    if p < P_MIN || z > Z_MAX {
        Err(msg)
    } else {
        Ok(msg)
    }
}

/// Every branch of `occupancy`: per-slot binomials (rate > 8 or at most 8 slots), Poissonized
/// counts with the add/remove correction (64+ shots), geometric skipping (16–63 shots at rate
/// ≤ 1/8), and shot-by-shot placement (the rest), with the switches on both sides.
#[test]
#[ignore = "slow: run with --release"]
fn occupancy_matches_the_exact_joint_histogram() {
    let cases: &[(u64, u64)] = &[
        // per-slot binomials
        (5, 64),
        (8, 40),
        (12, 100),
        (9, 73),
        // Poissonized, rate from 8 down to 6e-4
        (10, 80),
        (9, 64),
        (12, 64),
        (64, 64),
        (200, 64),
        (512, 64),
        (100_000, 64),
        // geometric skipping
        (128, 16),
        (400, 40),
        (504, 63),
        (1_000, 63),
        (1_000_000, 50),
        // shot by shot
        (9, 4),
        (20, 15),
        (127, 16),
        (100, 30),
        (100, 63),
    ];
    let mut failures = Vec::new();
    for (i, &(slots, shots)) in cases.iter().enumerate() {
        match check_occupancy_exact(slots, shots, 2_000_000, 1_000 + i as u64) {
            Ok(m) => eprintln!("ok   {m}"),
            Err(m) => {
                eprintln!("FAIL {m}");
                failures.push(m);
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Engine-sized occupancies (a bucket of 192 to 5,000 identical units) against shots placed
/// one by one: the number of empty slots, of slots hit once and twice, and the maximum load.
#[test]
#[ignore = "slow: run with --release"]
fn occupancy_matches_brute_force_at_engine_sizes() {
    let cases: &[(u64, u64)] = &[
        (192, 17),
        (192, 2_000),
        (2_048, 100),
        (2_048, 2_048),
        (2_500, 5_000),
        (3_000, 20_000),
        (5_000, 300),
        (5_000, 63),
    ];
    let draws = 200_000u64;
    let mut failures = Vec::new();
    for (i, &(slots, shots)) in cases.iter().enumerate() {
        let (mut counts, mut hist) = (Vec::new(), Vec::new());
        let mut fast = Rng::new(50 + i as u64);
        let mut slow = Rng::new(90 + i as u64);
        let mut per_slot = vec![0u32; slots as usize];
        let stats = |hist: &[(u64, u64)]| -> [u64; 4] {
            let get = |h: u64| hist.iter().find(|c| c.0 == h).map_or(0, |c| c.1);
            [get(0), get(1), get(2), hist.last().unwrap().0]
        };
        let (mut a, mut b): (Vec<[u64; 4]>, Vec<[u64; 4]>) = (Vec::new(), Vec::new());
        for _ in 0..draws {
            sample::occupancy(&mut fast, slots, shots, &mut counts, &mut hist);
            a.push(stats(&hist));
            per_slot.iter_mut().for_each(|x| *x = 0);
            for _ in 0..shots {
                per_slot[slow.below(slots) as usize] += 1;
            }
            let mut by_hits: HashMap<u64, u64> = HashMap::new();
            for &x in &per_slot {
                *by_hits.entry(x as u64).or_default() += 1;
            }
            let mut h: Vec<(u64, u64)> = by_hits.into_iter().collect();
            h.sort_unstable();
            b.push(stats(&h));
        }
        for (k, name) in ["empty", "once", "twice", "max"].iter().enumerate() {
            let xa: Vec<f64> = a.iter().map(|s| s[k] as f64).collect();
            let xb: Vec<f64> = b.iter().map(|s| s[k] as f64).collect();
            let (p, bins) = common::stats::two_sample(&xa, &xb);
            let line = format!("occupancy({slots}, {shots}) {name}: p {p:.2e} ({bins} bins)");
            eprintln!("{line}");
            if p < P_MIN {
                failures.push(line);
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Pools adjacent values so each cell expects at least `min` draws, for wide laws.
fn pool(observed: &[u64], probs: &[f64], draws: f64, min: f64) -> (Vec<u64>, Vec<f64>) {
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let (mut oa, mut ea) = (0u64, 0.0);
    for (&x, &p) in observed.iter().zip(probs) {
        oa += x;
        ea += p * draws;
        if ea >= min {
            o.push(oa);
            e.push(ea);
            oa = 0;
            ea = 0.0;
        }
    }
    o.push(oa);
    e.push(ea);
    (o, e)
}

/// Failures before the r-th success, by the exact PMF. Draws are r × 10^k-sized, so the
/// gamma–Poisson path (r ≥ 8) runs on both sides of the Poisson sampler's switch at mean 10,
/// and at rapid-fire stop probabilities from a deathstar's 1/1250 to almost 1.
#[test]
#[ignore = "slow: run with --release"]
fn negative_binomial_matches_its_pmf_at_high_power() {
    let cases: &[(u64, f64)] = &[
        (7, 0.5),
        (8, 0.5),
        (8, 0.45),
        (8, 0.4444),
        (10, 0.5),
        (12, 0.55),
        (9, 0.999),
        (8, 0.98),
        (20, 0.9),
        (20, 1.0 / 6.0),
        (40, 0.8),
        (100, 0.2),
        (100, 0.995),
        (1_000, 0.5),
        (1_000, 1.0 / 1_250.0),
        (100_000, 0.9),
        (3, 1.0 / 1_250.0),
        (16, 1.0 / 1_250.0),
    ];
    let draws = 4_000_000u64;
    let mut failures = Vec::new();
    let mut rng = Rng::new(2026);
    for &(r, s) in cases {
        let mean = r as f64 * (1.0 - s) / s;
        let sd = (mean / s).sqrt();
        let end = (mean + 12.0 * sd + 50.0) as usize;
        let rf = r as f64;
        let probs: Vec<f64> = (0..=end)
            .map(|k| {
                let k = k as f64;
                (libm::lgamma(k + rf) - libm::lgamma(rf) - libm::lgamma(k + 1.0)
                    + rf * s.ln()
                    + k * (-s).ln_1p())
                .exp()
            })
            .collect();
        let mut observed = vec![0u64; end + 2];
        for _ in 0..draws {
            let x = sample::negative_binomial(&mut rng, r, s) as usize;
            observed[x.min(end + 1)] += 1;
        }
        let mut probs = probs;
        probs.push((1.0 - probs.iter().sum::<f64>()).max(0.0));
        let (o, e) = pool(&observed, &probs, draws as f64, 20.0);
        let (p, df, z, at) = chi2_and_z(&o, &e);
        let zero = observed[0] as f64;
        let zero_e = probs[0] * draws as f64;
        let z0 = if zero_e > 0.0 {
            (zero - zero_e) / zero_e.sqrt()
        } else {
            0.0
        };
        let line = format!(
            "NB(r {r}, s {s:.5}): p {p:.2e} on {df} df, max |z| {z:.2} at pooled cell {at}, P(0) z {z0:.2}"
        );
        eprintln!("{line}");
        if p < P_MIN || z > Z_MAX || z0.abs() > Z_MAX {
            failures.push(line);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Stage 6 added a shortcut to the binomial's inversion: return 0 when u ≤ 1 − n p, a lower
/// bound on (1 − p)^n. P(0) and P(1) must not move.
#[test]
#[ignore = "slow: run with --release"]
fn binomial_inversion_shortcut_keeps_p0() {
    let draws = 20_000_000u64;
    let mut rng = Rng::new(77);
    let mut failures = Vec::new();
    for &(n, p) in &[
        (9u64, 0.001),
        (9, 0.4),
        (20, 0.3),
        (1_000, 0.0099),
        (100_000, 1e-5),
        (5_000_000, 1.9e-6),
        (30, 0.33),
    ] {
        let mut c = [0u64; 3];
        for _ in 0..draws {
            let x = sample::binomial(&mut rng, n, p);
            if x < 2 {
                c[x as usize] += 1;
            } else {
                c[2] += 1;
            }
        }
        let p0 = (n as f64 * (-p).ln_1p()).exp();
        let p1 = n as f64 * p * ((n - 1) as f64 * (-p).ln_1p()).exp();
        let e = [p0, p1, 1.0 - p0 - p1].map(|x| x * draws as f64);
        let (pv, _, z, _) = chi2_and_z(&c, &e);
        let line = format!("binomial({n}, {p}): P(0) {c:?} vs {e:.1?}, p {pv:.2e}, max |z| {z:.2}");
        eprintln!("{line}");
        if pv < P_MIN || z > Z_MAX {
            failures.push(line);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// ln(f(k) / f(m)) on `lo..=hi` for Binomial(n, p), m = ⌊(n + 1) p⌋, summed step by step
/// from the mode with f(i) / f(i − 1) = (n − i + 1) p / (i (1 − p)); normalized PMF out.
fn binomial_window(n: u64, p: f64) -> (u64, u64, Vec<f64>) {
    let nf = n as f64;
    let m = ((nf + 1.0) * p).floor() as u64;
    let sd = (nf * p * (1.0 - p)).sqrt();
    let lo = (m as f64 - 40.0 * sd - 80.0).max(0.0) as u64;
    let hi = ((m as f64 + 40.0 * sd + 80.0) as u64).min(n);
    let (lo, hi) = (lo.min(m), hi.max(m));
    let q = 1.0 - p;
    let len = (hi - lo + 1) as usize;
    let at = (m - lo) as usize;
    let mut ln = vec![0.0f64; len];
    for j in at + 1..len {
        let i = (lo + j as u64) as f64;
        ln[j] = ln[j - 1] + ((nf - i + 1.0) * p / (i * q)).ln();
    }
    for j in (0..at).rev() {
        let i = (lo + j as u64 + 1) as f64;
        ln[j] = ln[j + 1] - ((nf - i + 1.0) * p / (i * q)).ln();
    }
    let probs: Vec<f64> = ln.iter().map(|l| l.exp()).collect();
    let total: f64 = probs.iter().sum();
    (lo, m, probs.iter().map(|x| x / total).collect())
}

/// Stage 6 round 3 review: the rebuilt binomial (Bernoulli trials, BINV, BTRS with its
/// product and logarithm acceptance forms) at 10^9 draws per case, on threads, against the
/// exact PMF. Besides chi-square and the largest cell, it checks the regions that only one
/// code path serves: the mass within 16 steps of the mode (BTRS's product form) and beyond it
/// (the logarithm form), and both tails beyond 3 standard deviations. At 10^9 draws a cell of
/// probability 0.1 has a standard deviation of 9.5e-6, so a 4e-5 per-draw error is 4σ.
#[test]
#[ignore = "slow: run with --release (several minutes on 8 threads)"]
fn binomial_review_round_three_at_a_billion_draws() {
    const THREADS: u64 = 8;
    let cases: &[(u64, f64, u64)] = &[
        // Bernoulli trials: n ≤ 48, and n ≤ 128 below a mean of 10, both sides of the flip.
        (48, 0.3, 400_000_000),
        (48, 0.97, 400_000_000),
        (128, 0.07, 200_000_000),
        (128, 0.93, 200_000_000),
        // BINV: n 129, mean just below 10; and a huge n.
        (129, 0.0775, 1_000_000_000),
        (10_000_000, 9.9999e-7, 1_000_000_000),
        // BTRS at the smallest n and mean it serves, and its flip.
        (49, 0.2041, 1_000_000_000),
        (49, 0.7959, 1_000_000_000),
        (129, 10.0 / 129.0, 1_000_000_000),
        (10_000_000, 1e-6, 1_000_000_000),
        // The product/logarithm switch (16 steps) at about 2 standard deviations.
        (200, 0.5, 1_000_000_000),
        (2_000, 0.05, 1_000_000_000),
        (100_000, 0.002, 1_000_000_000),
        // Both sides of n = 2^32 (the product form's limit), small mean; and n = 2^40.
        ((1 << 32) - 1, 10.5 / 4_294_967_296.0, 1_000_000_000),
        (1 << 32, 10.5 / 4_294_967_296.0, 1_000_000_000),
        (1 << 40, 1e-11, 1_000_000_000),
        (1 << 40, 4e-11, 1_000_000_000),
        // A wide flip.
        (1_000_000, 0.999, 1_000_000_000),
    ];
    let mut failures = Vec::new();
    for (ci, &(n, p, draws)) in cases.iter().enumerate() {
        let (lo, m, probs) = binomial_window(n, p);
        let len = probs.len();
        let per = draws / THREADS;
        let counts = std::thread::scope(|s| {
            let handles: Vec<_> = (0..THREADS)
                .map(|t| {
                    s.spawn(move || {
                        let seed = (ci as u64 * 1_000 + t + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                        let mut rng = Rng::new(seed);
                        let mut c = vec![0u64; len + 2];
                        for _ in 0..per {
                            let k = sample::binomial(&mut rng, n, p);
                            if k < lo {
                                c[len] += 1;
                            } else if k - lo >= len as u64 {
                                c[len + 1] += 1;
                            } else {
                                c[(k - lo) as usize] += 1;
                            }
                        }
                        c
                    })
                })
                .collect();
            let mut total = vec![0u64; len + 2];
            for h in handles {
                for (a, b) in total.iter_mut().zip(h.join().unwrap()) {
                    *a += b;
                }
            }
            total
        });
        let d = (per * THREADS) as f64;
        let outside = counts[len] + counts[len + 1];
        let expected: Vec<f64> = probs.iter().map(|x| x * d).collect();
        let (pv, df, z, at) = chi2_and_z(&counts[..len], &expected);
        // Region masses.
        let sd = (n as f64 * p * (1.0 - p)).sqrt();
        let region = |f: &dyn Fn(f64) -> bool| {
            let (mut o, mut e) = (0u64, 0.0);
            for j in 0..len {
                let k = (lo + j as u64) as f64;
                if f(k) {
                    o += counts[j];
                    e += expected[j];
                }
            }
            if e > 0.0 {
                (o as f64 - e) / (e * (1.0 - e / d)).sqrt()
            } else {
                0.0
            }
        };
        let mf = m as f64;
        let z_near = region(&|k| (k - mf).abs() <= 16.0);
        let z_left = region(&|k| k < mf - 3.0 * sd);
        let z_right = region(&|k| k > mf + 3.0 * sd);
        let line = format!(
            "binomial({n}, {p}) × {draws:.0e}: chi2 p {pv:.2e} on {df} df, max cell |z| {z:.2} \
             (k {}), |k − m| ≤ 16 z {z_near:.2}, tails beyond 3σ z {z_left:.2} / {z_right:.2}, \
             outside the window {outside}",
            lo + at as u64
        );
        eprintln!("{line}");
        if pv < P_MIN
            || z > Z_MAX
            || z_near.abs() > 5.0
            || z_left.abs() > 5.0
            || z_right.abs() > 5.0
            || outside > 0
        {
            failures.push(line);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
