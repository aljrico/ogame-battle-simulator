//! Monte Carlo over many runs of one battle, serial or (with the `parallel` feature) on
//! all cores. Run `i` always uses the RNG stream `Rng::for_run(seed, i)`, so the outcomes
//! are the same whatever the thread count.

use crate::engine::{Outcome, Prepared, Side, Simulator, Winner};
use crate::rng::Rng;

/// Simulate `runs` battles on the current thread.
pub fn run_serial(prep: &Prepared, runs: u64, seed: u64) -> Vec<Outcome> {
    let mut sim = Simulator::new();
    (0..runs)
        .map(|i| sim.run(prep, &mut Rng::for_run(seed, i)))
        .collect()
}

/// Summarize a serial batch, reusing the outcome buffers between runs.
pub fn summarize_serial(prep: &Prepared, runs: u64, seed: u64) -> (Summary, u64) {
    let mut shots = 0;
    let summary = Summary::collect(prep, runs as usize, |record| {
        let mut add = |out: &Outcome| {
            shots += out
                .round_stats
                .iter()
                .map(|r| r.attacker.hits + r.defender.hits)
                .sum::<u64>();
            record(out);
        };
        if runs > 0 {
            let mut sim = Simulator::new();
            let mut out = sim.run(prep, &mut Rng::for_run(seed, 0));
            add(&out);
            for i in 1..runs {
                sim.run_into(prep, &mut Rng::for_run(seed, i), &mut out);
                add(&out);
            }
        }
    });
    (summary, shots)
}

/// Simulate `runs` battles, in parallel when the `parallel` feature is on.
pub fn run(prep: &Prepared, runs: u64, seed: u64) -> Vec<Outcome> {
    run_with(prep, runs, seed, Simulator::new)
}

/// Like [`run`], with per-round kills recorded ([`Outcome::round_killed`]). The outcomes are
/// otherwise identical.
pub fn run_traced(prep: &Prepared, runs: u64, seed: u64) -> Vec<Outcome> {
    run_with(prep, runs, seed, Simulator::traced)
}

fn run_with(prep: &Prepared, runs: u64, seed: u64, make: fn() -> Simulator) -> Vec<Outcome> {
    #[cfg(feature = "parallel")]
    {
        use rayon::prelude::*;
        (0..runs)
            .into_par_iter()
            .map_init(make, |sim, i| sim.run(prep, &mut Rng::for_run(seed, i)))
            .collect()
    }
    #[cfg(not(feature = "parallel"))]
    {
        let mut sim = make();
        (0..runs)
            .map(|i| sim.run(prep, &mut Rng::for_run(seed, i)))
            .collect()
    }
}

/// Empirical distribution of one quantity over the runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Dist {
    sorted: Vec<f64>,
}

impl Dist {
    pub fn new(mut values: Vec<f64>) -> Self {
        values.sort_by(|a, b| a.total_cmp(b));
        Dist { sorted: values }
    }

    pub fn len(&self) -> usize {
        self.sorted.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }

    pub fn mean(&self) -> f64 {
        if self.sorted.is_empty() {
            return f64::NAN;
        }
        self.sorted.iter().sum::<f64>() / self.sorted.len() as f64
    }

    /// Quantile `q` in `[0, 1]` (nearest rank).
    pub fn quantile(&self, q: f64) -> f64 {
        if self.sorted.is_empty() {
            return f64::NAN;
        }
        let i = ((q * (self.sorted.len() - 1) as f64).round() as usize).min(self.sorted.len() - 1);
        self.sorted[i]
    }

    pub fn min(&self) -> f64 {
        self.quantile(0.0)
    }

    pub fn max(&self) -> f64 {
        self.quantile(1.0)
    }

    /// Share of runs below `x` and share equal to `x`.
    pub fn below_and_equal(&self, x: f64) -> (f64, f64) {
        let n = self.sorted.len() as f64;
        let lo = self.sorted.partition_point(|&v| v < x);
        let hi = self.sorted.partition_point(|&v| v <= x);
        (lo as f64 / n, (hi - lo) as f64 / n)
    }

    /// Mid-rank percentile of `x`: P(X < x) + P(X = x) / 2. Uniform on [0, 1] when `x` is a
    /// draw from the same distribution.
    pub fn percentile_of(&self, x: f64) -> f64 {
        let (below, equal) = self.below_and_equal(x);
        below + equal / 2.0
    }

    /// Two-sided tail probability of `x`: min(1, 2 min(P(X <= x), P(X >= x))). 1 when `x` is
    /// the only value the runs produce; near 0 when the runs never get close.
    pub fn two_sided_p(&self, x: f64) -> f64 {
        let (below, equal) = self.below_and_equal(x);
        let le = below + equal;
        let ge = 1.0 - below;
        (2.0 * le.min(ge)).min(1.0)
    }
}

/// Aggregated results of many runs.
#[derive(Debug, Clone)]
pub struct Summary {
    pub runs: usize,
    /// Share of runs won by the attacker, the defender, and drawn.
    pub attacker_wins: f64,
    pub defender_wins: f64,
    pub draws: f64,
    /// Share of runs that lasted 0..=max_rounds rounds.
    pub rounds: Vec<f64>,
    /// Per group (in `Prepared::groups` order): units destroyed.
    pub killed: Vec<Dist>,
    /// Per group: defenses rebuilt.
    pub repaired: Vec<Dist>,
    pub lost_attacker: Dist,
    pub lost_defender: Dist,
    /// Debris (metal + crystal + deuterium).
    pub debris: Dist,
    pub moon_chance: Dist,
    pub instant: f64,
}

impl Summary {
    pub fn new(prep: &Prepared, outcomes: &[Outcome]) -> Self {
        Self::collect(prep, outcomes.len(), |record| {
            outcomes.iter().for_each(record);
        })
    }

    fn collect(prep: &Prepared, runs: usize, visit: impl FnOnce(&mut dyn FnMut(&Outcome))) -> Self {
        let n = runs.max(1) as f64;
        let max_rounds = prep.rules().max_rounds as usize;
        let mut counts = vec![0usize; max_rounds + 1];
        let mut wins = [0usize; 3];
        let mut instant = 0;
        let groups = prep.groups().len();
        let samples = || {
            (0..groups)
                .map(|_| Vec::with_capacity(runs))
                .collect::<Vec<_>>()
        };
        let mut killed = samples();
        let mut repaired = samples();
        let mut lost_attacker = Vec::with_capacity(runs);
        let mut lost_defender = Vec::with_capacity(runs);
        let mut debris = Vec::with_capacity(runs);
        let mut moon_chance = Vec::with_capacity(runs);
        visit(&mut |o| {
            counts[(o.rounds as usize).min(max_rounds)] += 1;
            wins[o.winner as usize] += 1;
            instant += o.instant as usize;
            for (i, (k, r)) in killed.iter_mut().zip(&mut repaired).enumerate() {
                k.push(o.killed[i] as f64);
                r.push(o.repaired[i] as f64);
            }
            lost_attacker.push(o.lost_value(prep, Side::Attacker));
            lost_defender.push(o.lost_value(prep, Side::Defender));
            let total = o.debris(prep).iter().sum();
            debris.push(total);
            moon_chance.push(Outcome::moon_chance_from_total(prep, total) as f64);
        });
        let rounds = counts.iter().map(|&c| c as f64 / n).collect();
        Summary {
            runs,
            attacker_wins: wins[Winner::Attacker as usize] as f64 / n,
            defender_wins: wins[Winner::Defender as usize] as f64 / n,
            draws: wins[Winner::Draw as usize] as f64 / n,
            rounds,
            killed: killed.into_iter().map(Dist::new).collect(),
            repaired: repaired.into_iter().map(Dist::new).collect(),
            lost_attacker: Dist::new(lost_attacker),
            lost_defender: Dist::new(lost_defender),
            debris: Dist::new(debris),
            moon_chance: Dist::new(moon_chance),
            instant: instant as f64 / n,
        }
    }

    pub fn win_share(&self, w: Winner) -> f64 {
        match w {
            Winner::Attacker => self.attacker_wins,
            Winner::Defender => self.defender_wins,
            Winner::Draw => self.draws,
        }
    }

    /// The most frequent winner (ties go attacker, then defender, then draw).
    pub fn modal_winner(&self) -> Winner {
        let mut best = Winner::Attacker;
        for w in [Winner::Defender, Winner::Draw] {
            if self.win_share(w) > self.win_share(best) {
                best = w;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_summary_matches_retained_outcomes() {
        let prep = Prepared::new(&crate::scenarios::small(), &crate::Rules::default()).unwrap();
        for runs in [0, 100] {
            let outcomes = run_serial(&prep, runs, 91);
            let (summary, shots) = summarize_serial(&prep, runs, 91);
            assert_eq!(
                format!("{summary:?}"),
                format!("{:?}", Summary::new(&prep, &outcomes))
            );
            assert_eq!(
                shots,
                outcomes
                    .iter()
                    .flat_map(|o| &o.round_stats)
                    .map(|r| r.attacker.hits + r.defender.hits)
                    .sum::<u64>()
            );
        }
    }
}
