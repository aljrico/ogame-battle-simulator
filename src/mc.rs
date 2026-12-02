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
        let n = outcomes.len().max(1) as f64;
        let share = |w: Winner| outcomes.iter().filter(|o| o.winner == w).count() as f64 / n;
        let max_rounds = prep.rules().max_rounds as usize;
        let mut counts = vec![0usize; max_rounds + 1];
        for o in outcomes {
            counts[(o.rounds as usize).min(max_rounds)] += 1;
        }
        let rounds = counts.iter().map(|&c| c as f64 / n).collect();
        let per_group = |f: &dyn Fn(&Outcome, usize) -> u64| -> Vec<Dist> {
            (0..prep.groups().len())
                .map(|g| Dist::new(outcomes.iter().map(|o| f(o, g) as f64).collect()))
                .collect()
        };
        Summary {
            runs: outcomes.len(),
            attacker_wins: share(Winner::Attacker),
            defender_wins: share(Winner::Defender),
            draws: share(Winner::Draw),
            rounds,
            killed: per_group(&|o, g| o.killed[g]),
            repaired: per_group(&|o, g| o.repaired[g]),
            lost_attacker: Dist::new(
                outcomes
                    .iter()
                    .map(|o| o.lost_value(prep, Side::Attacker))
                    .collect(),
            ),
            lost_defender: Dist::new(
                outcomes
                    .iter()
                    .map(|o| o.lost_value(prep, Side::Defender))
                    .collect(),
            ),
            debris: Dist::new(
                outcomes
                    .iter()
                    .map(|o| o.debris(prep).iter().sum())
                    .collect(),
            ),
            moon_chance: Dist::new(
                outcomes
                    .iter()
                    .map(|o| o.moon_chance(prep) as f64)
                    .collect(),
            ),
            instant: outcomes.iter().filter(|o| o.instant).count() as f64 / n,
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
