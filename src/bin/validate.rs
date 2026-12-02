//! `validate`: replay a corpus of real battle reports and measure how well the simulated
//! outcome distribution covers reality.
//!
//! ```text
//! cargo run --release --bin validate -- fixtures/battles --runs 1000
//! ```
//!
//! The metrics and the score are defined in docs/PERF.md ("How accuracy is measured").
//! Output is deterministic for a given corpus, seed, run count and rule set.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use ogame_battle_simulator::json::{unit_map, BattleJson};
use ogame_battle_simulator::mc::{self, Dist, Summary};
use ogame_battle_simulator::rng::mix64;
use ogame_battle_simulator::{
    BounceRule, ExplosionCheck, Outcome, Prepared, Rules, Side, Universe, Winner, VERSION,
};

const USAGE: &str = "usage: validate <dir> [--runs N] [--seed S] [--worst K] [--per-battle] [--detail ID]
                [--bounce max|current] [--explosion every|hull] [--rf-living on|off] [--integer-stats on|off]
                [--only ID,ID...]
                [--instant RATIO|off] [--rf SHOOTER:TARGET=N]...

Replays every battle JSON in <dir> N times (default 1000) and prints accuracy metrics.
The rule switches override the defaults to compare variants of open rules.";

/// Battles where one side's weapon strength is this many times the other's are reported
/// in their own stratum, whatever the instant-calculation switch says.
const LOPSIDED_RATIO: f64 = 1e4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stratum {
    Empty,
    Lopsided,
    Fight,
}

impl Stratum {
    fn name(self) -> &'static str {
        match self {
            Stratum::Empty => "empty",
            Stratum::Lopsided => "lopsided",
            Stratum::Fight => "fight",
        }
    }
}

/// One real value compared against its simulated distribution.
#[derive(Debug, Clone)]
struct Cmp {
    real: f64,
    mean: f64,
    pct: f64,
    p: f64,
    in_band: bool,
    /// Weight for value-weighted errors (unit cost for losses, 1 otherwise).
    weight: f64,
}

impl Cmp {
    fn new(dist: &Dist, real: f64, weight: f64) -> Self {
        let lo = dist.quantile(0.05);
        let hi = dist.quantile(0.95);
        Cmp {
            real,
            mean: dist.mean(),
            pct: dist.percentile_of(real),
            p: dist.two_sided_p(real),
            in_band: real >= lo && real <= hi,
            weight,
        }
    }

    fn rel_err(&self) -> f64 {
        (self.mean - self.real).abs() / self.real.abs().max(1.0)
    }
}

/// Per-round comparison: round number, stat index (0 strength, 1 hits, 2 absorbed).
#[derive(Debug, Clone)]
struct RoundCmp {
    round: usize,
    stat: usize,
    cmp: Cmp,
}

#[derive(Debug, Clone)]
struct BattleResult {
    id: String,
    stratum: Stratum,
    real_winner: Winner,
    p_winner: f64,
    modal_ok: bool,
    real_rounds: u8,
    rounds_min: u8,
    rounds_max: u8,
    p_rounds: f64,
    losses: Vec<Cmp>,
    lost_value: Vec<Cmp>,
    round_cmps: Vec<RoundCmp>,
    /// Rounds in the real log the simulation never reached in any run.
    rounds_unreached: usize,
    moon: Option<(f64, f64)>,
    repaired: Vec<Cmp>,
    loot_without_win: bool,
    score: f64,
}

fn mean(xs: impl Iterator<Item = f64>) -> f64 {
    let (s, n) = xs.fold((0.0, 0usize), |(s, n), x| (s + x, n + 1));
    if n == 0 {
        f64::NAN
    } else {
        s / n as f64
    }
}

fn pct(x: f64) -> String {
    if x.is_nan() {
        "-".into()
    } else {
        format!("{:.1}%", 100.0 * x)
    }
}

fn num(x: f64) -> String {
    if x.is_nan() {
        "-".into()
    } else {
        format!("{x:.3}")
    }
}

struct Opts {
    dir: PathBuf,
    /// Print round-by-round and unit-by-unit detail for battles whose id starts with this.
    detail: Option<String>,
    /// Only evaluate battles whose id starts with one of these prefixes.
    only: Vec<String>,
    runs: u64,
    seed: u64,
    worst: usize,
    per_battle: bool,
    rules: Rules,
}

fn parse_args() -> Result<Opts, String> {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut runs = 1000;
    let mut seed = 1;
    let mut worst = 10;
    let mut per_battle = false;
    let mut detail = None;
    let mut only: Vec<String> = Vec::new();
    let mut rules = corpus_rules();
    let next = |args: &mut dyn Iterator<Item = String>, flag: &str| {
        args.next().ok_or_else(|| format!("{flag} needs a value"))
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--runs" => runs = next(&mut args, &a)?.parse().map_err(|_| "bad --runs")?,
            "--seed" => seed = next(&mut args, &a)?.parse().map_err(|_| "bad --seed")?,
            "--worst" => worst = next(&mut args, &a)?.parse().map_err(|_| "bad --worst")?,
            "--per-battle" => per_battle = true,
            "--detail" => detail = Some(next(&mut args, &a)?),
            "--bounce" => {
                rules.bounce = match next(&mut args, &a)?.as_str() {
                    "max" => BounceRule::MaxShield,
                    "current" => BounceRule::CurrentShield,
                    v => return Err(format!("bad --bounce {v}")),
                }
            }
            "--explosion" => {
                rules.explosion = match next(&mut args, &a)?.as_str() {
                    "every" => ExplosionCheck::EveryHit,
                    "hull" => ExplosionCheck::HullDamageOnly,
                    v => return Err(format!("bad --explosion {v}")),
                }
            }
            "--integer-stats" => {
                rules.integer_stats = match next(&mut args, &a)?.as_str() {
                    "on" => true,
                    "off" => false,
                    v => return Err(format!("bad --integer-stats {v}")),
                }
            }
            "--only" => {
                only = next(&mut args, &a)?
                    .split(',')
                    .map(str::to_string)
                    .collect()
            }
            "--rf-living" => {
                rules.rapidfire_needs_living_target = match next(&mut args, &a)?.as_str() {
                    "on" => true,
                    "off" => false,
                    v => return Err(format!("bad --rf-living {v}")),
                }
            }
            "--instant" => {
                let v = next(&mut args, &a)?;
                rules.instant_ratio = if v == "off" {
                    None
                } else {
                    Some(v.parse().map_err(|_| format!("bad --instant {v}"))?)
                }
            }
            "--rf" => {
                let v = next(&mut args, &a)?;
                let parsed = (|| {
                    let (pair, n) = v.split_once('=')?;
                    let (s, t) = pair.split_once(':')?;
                    Some((s.parse().ok()?, t.parse().ok()?, n.parse().ok()?))
                })();
                rules
                    .rapidfire_overrides
                    .push(parsed.ok_or_else(|| format!("bad --rf {v}"))?);
            }
            "-h" | "--help" => return Err(USAGE.into()),
            _ if dir.is_none() => dir = Some(PathBuf::from(a)),
            _ => return Err(format!("unexpected argument {a:?}\n\n{USAGE}")),
        }
    }
    Ok(Opts {
        dir: dir.ok_or(USAGE)?,
        detail,
        only,
        runs: runs.max(1),
        seed,
        worst,
        per_battle,
        rules,
    })
}

/// The universe the corpus comes from (docs/RULES.md section 4): debris 60% of ships,
/// none from defenses, and a moon-chance cap of 22% as every high-debris report shows.
fn corpus_rules() -> Rules {
    Rules {
        universe: Universe {
            debris_ships: 0.6,
            moon_cap_pct: 22,
            ..Universe::default()
        },
        ..Rules::default()
    }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

fn side_unit_counts(prep: &Prepared, side: Side) -> BTreeMap<u16, (u64, f64)> {
    let mut m = BTreeMap::new();
    for g in prep.groups().iter().filter(|g| g.side == side) {
        let e = m.entry(g.unit).or_insert((0, 0.0));
        e.0 += g.count;
        e.1 = g.cost.iter().sum();
    }
    m
}

fn evaluate(id: String, bj: &BattleJson, opts: &Opts) -> Result<BattleResult, String> {
    let battle = bj.battle().map_err(|e| e.to_string())?;
    let prep = Prepared::new(&battle, &opts.rules).map_err(|e| e.to_string())?;
    let (sa, sd) = (prep.strength(Side::Attacker), prep.strength(Side::Defender));
    let stratum = if prep.total_units(Side::Attacker) == 0 || prep.total_units(Side::Defender) == 0
    {
        Stratum::Empty
    } else if sa >= sd * LOPSIDED_RATIO || sd >= sa * LOPSIDED_RATIO {
        Stratum::Lopsided
    } else {
        Stratum::Fight
    };
    let seed = mix64(opts.seed ^ fnv(&id));
    let outcomes = mc::run(&prep, opts.runs, seed);
    let summary = Summary::new(&prep, &outcomes);

    let real_winner = bj.real_winner().ok_or("no winner")?;
    let real_rounds = bj.rounds.ok_or("no rounds")?;
    let rounds = Dist::new(outcomes.iter().map(|o| o.rounds as f64).collect());

    // Units destroyed per side and type: summed over the round log; none without rounds.
    let mut real_killed: [BTreeMap<u16, u64>; 2] = Default::default();
    if let Some(log) = &bj.round_log {
        for r in log {
            for (side, m) in [(0, &r.killed_a), (1, &r.killed_d)] {
                for (u, n) in unit_map(m).map_err(|e| e.to_string())? {
                    *real_killed[side].entry(u).or_default() += n;
                }
            }
        }
    } else if real_rounds > 0 {
        return Err("rounds without a round log".into());
    }

    if opts
        .detail
        .as_ref()
        .is_some_and(|d| id.starts_with(d.as_str()))
    {
        print_detail(&id, bj, &prep, &outcomes, &real_killed);
    }

    let mut losses = Vec::new();
    for (si, side) in [Side::Attacker, Side::Defender].into_iter().enumerate() {
        for (unit, (_, cost)) in side_unit_counts(&prep, side) {
            let sim: Vec<f64> = outcomes
                .iter()
                .map(|o| {
                    prep.groups()
                        .iter()
                        .zip(&o.killed)
                        .filter(|(g, _)| g.side == side && g.unit == unit)
                        .map(|(_, &k)| k as f64)
                        .sum()
                })
                .collect();
            let real = real_killed[si].get(&unit).copied().unwrap_or(0) as f64;
            let dist = Dist::new(sim);
            // Only contested entries count: something died in reality or in some run.
            if real > 0.0 || dist.max() > 0.0 {
                losses.push(Cmp::new(&dist, real, cost));
            }
        }
    }

    let mut lost_value = Vec::new();
    if let Some(lost) = &bj.lost {
        for (real, dist) in [
            (lost.attacker, &summary.lost_attacker),
            (lost.defender, &summary.lost_defender),
        ] {
            if real > 0 || dist.max() > 0.0 {
                lost_value.push(Cmp::new(dist, real as f64, 1.0));
            }
        }
    }

    let mut round_cmps = Vec::new();
    let mut rounds_unreached = 0;
    if let Some(log) = &bj.round_log {
        for (ri, r) in log.iter().enumerate() {
            let reached: Vec<&Outcome> = outcomes
                .iter()
                .filter(|o| !o.instant && o.round_stats.len() > ri)
                .collect();
            if reached.is_empty() {
                if !outcomes.iter().all(|o| o.instant) {
                    rounds_unreached += 1;
                }
                continue;
            }
            for (side, real) in [(Side::Attacker, &r.a), (Side::Defender, &r.d)] {
                for (stat, &real_value) in real.iter().enumerate() {
                    let vals: Vec<f64> = reached
                        .iter()
                        .map(|o| {
                            let rs = &o.round_stats[ri];
                            let s = if side == Side::Attacker {
                                &rs.attacker
                            } else {
                                &rs.defender
                            };
                            match stat {
                                0 => s.strength,
                                1 => s.hits as f64,
                                _ => s.absorbed.floor(),
                            }
                        })
                        .collect();
                    round_cmps.push(RoundCmp {
                        round: ri + 1,
                        stat,
                        cmp: Cmp::new(&Dist::new(vals), real_value, 1.0),
                    });
                }
            }
        }
    }

    let moon = bj
        .moon
        .as_ref()
        .and_then(|m| m.chance)
        .map(|real| (real, summary.moon_chance.mean()));

    let mut repaired = Vec::new();
    if let Some(rep) = &bj.repaired {
        let rep: BTreeMap<u16, u64> = unit_map(rep)
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
        for (unit, _) in side_unit_counts(&prep, Side::Defender) {
            if !(400..500).contains(&unit) {
                continue;
            }
            let real = rep.get(&unit).copied().unwrap_or(0) as f64;
            let lost = real_killed[1].get(&unit).copied().unwrap_or(0);
            if lost == 0 {
                continue;
            }
            let sim: Vec<f64> = outcomes
                .iter()
                .map(|o| {
                    prep.groups()
                        .iter()
                        .zip(&o.repaired)
                        .filter(|(g, _)| g.side == Side::Defender && g.unit == unit)
                        .map(|(_, &k)| k as f64)
                        .sum()
                })
                .collect();
            repaired.push(Cmp::new(&Dist::new(sim), real, 1.0));
        }
    }

    let real_loot: f64 = bj.loot.as_ref().map(|l| l.values().sum()).unwrap_or(0.0);
    let loot_without_win = real_loot > 0.0 && real_winner != Winner::Attacker;

    let p_winner = summary.win_share(real_winner);
    let p_rounds = rounds.below_and_equal(real_rounds as f64).1;
    let mut parts = vec![p_winner, p_rounds];
    if !losses.is_empty() {
        parts.push(mean(losses.iter().map(|c| c.p)));
    }
    if !round_cmps.is_empty() || rounds_unreached > 0 {
        // A real round no run reached scores 0 for each of its 6 numbers.
        let n = round_cmps.len() + rounds_unreached * 6;
        let s: f64 = round_cmps.iter().map(|c| c.cmp.p).sum();
        parts.push(s / n as f64);
    }
    let score = mean(parts.into_iter());

    Ok(BattleResult {
        id,
        stratum,
        real_winner,
        p_winner,
        modal_ok: summary.modal_winner() == real_winner,
        real_rounds,
        rounds_min: rounds.min() as u8,
        rounds_max: rounds.max() as u8,
        p_rounds,
        losses,
        lost_value,
        round_cmps,
        rounds_unreached,
        moon,
        repaired,
        loot_without_win,
        score,
    })
}

fn print_detail(
    id: &str,
    bj: &BattleJson,
    prep: &Prepared,
    outcomes: &[Outcome],
    real_killed: &[BTreeMap<u16, u64>; 2],
) {
    let band = |v: Vec<f64>| {
        let d = Dist::new(v);
        format!(
            "{:>12.0} [{:>10.0} {:>10.0}]",
            d.mean(),
            d.quantile(0.05),
            d.quantile(0.95)
        )
    };
    println!(
        "== detail {id}: real winner {:?}, rounds {:?}",
        bj.winner, bj.rounds
    );
    if let Some(log) = &bj.round_log {
        for (ri, r) in log.iter().enumerate() {
            let reached: Vec<&Outcome> = outcomes
                .iter()
                .filter(|o| o.round_stats.len() > ri)
                .collect();
            println!("round {} (reached by {} runs)", ri + 1, reached.len());
            for (si, real) in [(0, &r.a), (1, &r.d)] {
                for (k, name) in ["strength", "hits", "absorbed"].iter().enumerate() {
                    let v: Vec<f64> = reached
                        .iter()
                        .map(|o| {
                            let rs = &o.round_stats[ri];
                            let s = if si == 0 { &rs.attacker } else { &rs.defender };
                            [s.strength, s.hits as f64, s.absorbed.floor()][k]
                        })
                        .collect();
                    println!(
                        "  {} {:<9} real {:>12.0}  sim {}",
                        if si == 0 { "A" } else { "D" },
                        name,
                        real[k],
                        band(v)
                    );
                }
            }
            for (side, m) in [("A", &r.killed_a), ("D", &r.killed_d)] {
                let parts: Vec<String> = m.iter().map(|(u, n)| format!("{u}:{n}")).collect();
                println!("  killed {side} real {}", parts.join(" "));
            }
        }
    }
    println!("total losses per unit (real vs sim mean [p5 p95]):");
    for (si, side) in [Side::Attacker, Side::Defender].into_iter().enumerate() {
        for (unit, (count, _)) in side_unit_counts(prep, side) {
            let v: Vec<f64> = outcomes
                .iter()
                .map(|o| {
                    prep.groups()
                        .iter()
                        .zip(&o.killed)
                        .filter(|(g, _)| g.side == side && g.unit == unit)
                        .map(|(_, &k)| k as f64)
                        .sum()
                })
                .collect();
            println!(
                "  {:?} {unit} of {count}: real {:>8}  sim {}",
                side,
                real_killed[si].get(&unit).copied().unwrap_or(0),
                band(v)
            );
        }
    }
}

fn weighted_err(cmps: &[&Cmp]) -> f64 {
    let num: f64 = cmps
        .iter()
        .map(|c| (c.mean - c.real).abs() * c.weight)
        .sum();
    let den: f64 = cmps.iter().map(|c| c.real.abs() * c.weight).sum();
    if den > 0.0 {
        num / den
    } else {
        f64::NAN
    }
}

fn print_headline(results: &[BattleResult]) {
    println!(
        "{:<9} {:>3} {:>7} {:>7} {:>8} {:>8} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>6} {:>7}",
        "stratum",
        "n",
        "winner",
        "P(win)",
        "rnd-in",
        "P(rnd)",
        "loss-n",
        "loss-p",
        "cov90",
        "pct",
        "loss-err",
        "rnd-err",
        "rnd-p",
        "score"
    );
    let strata: [(&str, Option<Stratum>); 4] = [
        ("all", None),
        ("empty", Some(Stratum::Empty)),
        ("lopsided", Some(Stratum::Lopsided)),
        ("fight", Some(Stratum::Fight)),
    ];
    for (name, st) in strata {
        let rs: Vec<&BattleResult> = results
            .iter()
            .filter(|r| st.is_none_or(|s| r.stratum == s))
            .collect();
        if rs.is_empty() {
            continue;
        }
        let losses: Vec<&Cmp> = rs.iter().flat_map(|r| &r.losses).collect();
        let rounds: Vec<&RoundCmp> = rs.iter().flat_map(|r| &r.round_cmps).collect();
        println!(
            "{:<9} {:>3} {:>7} {:>7} {:>8} {:>8} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>6} {:>7}",
            name,
            rs.len(),
            pct(mean(rs.iter().map(|r| r.modal_ok as u8 as f64))),
            pct(mean(rs.iter().map(|r| r.p_winner))),
            pct(mean(rs.iter().map(|r| {
                (r.real_rounds >= r.rounds_min && r.real_rounds <= r.rounds_max) as u8 as f64
            }))),
            pct(mean(rs.iter().map(|r| r.p_rounds))),
            losses.len(),
            num(mean(losses.iter().map(|c| c.p))),
            pct(mean(losses.iter().map(|c| c.in_band as u8 as f64))),
            num(mean(losses.iter().map(|c| c.pct))),
            pct(weighted_err(&losses)),
            pct(mean(rounds.iter().map(|c| c.cmp.rel_err()))),
            num(mean(rounds.iter().map(|c| c.cmp.p))),
            num(mean(rs.iter().map(|r| r.score))),
        );
    }
}

fn print_rounds(results: &[BattleResult]) {
    let cmps: Vec<&RoundCmp> = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .flat_map(|r| &r.round_cmps)
        .collect();
    if cmps.is_empty() {
        return;
    }
    println!();
    println!("per round, fight stratum. Per stat: mean relative error of the simulated mean | value-weighted error | share of real values in the simulated 5-95% band | mean two-sided p");
    println!(
        "{:<6} {:>4} {:>30} {:>30} {:>30}",
        "round", "n", "strength", "hits", "absorbed"
    );
    let max_round = cmps.iter().map(|c| c.round).max().unwrap_or(0);
    let row = |label: String, sel: &dyn Fn(&RoundCmp) -> bool| {
        let per_stat: Vec<String> = (0..3)
            .map(|s| {
                let v: Vec<&Cmp> = cmps
                    .iter()
                    .filter(|c| c.stat == s && sel(c))
                    .map(|c| &c.cmp)
                    .collect();
                format!(
                    "{} | {} | {} | {}",
                    pct(mean(v.iter().map(|c| c.rel_err()))),
                    pct(weighted_err(&v)),
                    pct(mean(v.iter().map(|c| c.in_band as u8 as f64))),
                    num(mean(v.iter().map(|c| c.p)))
                )
            })
            .collect();
        let n = cmps.iter().filter(|c| c.stat == 0 && sel(c)).count();
        println!(
            "{:<6} {:>4} {:>30} {:>30} {:>30}",
            label, n, per_stat[0], per_stat[1], per_stat[2]
        );
    };
    for r in 1..=max_round {
        row(r.to_string(), &|c: &RoundCmp| c.round == r);
    }
    row("all".into(), &|_| true);
    let unreached: usize = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .map(|r| r.rounds_unreached)
        .sum();
    if unreached > 0 {
        println!("(real rounds never reached by any run: {unreached})");
    }
}

fn print_post(results: &[BattleResult]) {
    println!();
    let moons: Vec<(f64, f64)> = results.iter().filter_map(|r| r.moon).collect();
    let exact = moons
        .iter()
        .filter(|(r, m)| (r - m.round()).abs() < 0.5)
        .count();
    println!(
        "moon chance (debris proxy; fixtures carry no debris): {exact}/{} reports match the rounded simulated mean, mean abs error {:.2} points",
        moons.len(),
        mean(moons.iter().map(|(r, m)| (r - m).abs()))
    );
    let rep: Vec<&Cmp> = results.iter().flat_map(|r| &r.repaired).collect();
    println!(
        "defenses rebuilt: n={}, value-weighted error {}, in 5-95% band {}, mean two-sided p {}",
        rep.len(),
        pct(weighted_err(&rep)),
        pct(mean(rep.iter().map(|c| c.in_band as u8 as f64))),
        num(mean(rep.iter().map(|c| c.p)))
    );
    let lost: Vec<&Cmp> = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .flat_map(|r| &r.lost_value)
        .collect();
    println!(
        "lost resources per side, fight stratum: n={}, mean relative error {}, in 5-95% band {}",
        lost.len(),
        pct(mean(lost.iter().map(|c| c.rel_err()))),
        pct(mean(lost.iter().map(|c| c.in_band as u8 as f64)))
    );
    let bad_loot = results.iter().filter(|r| r.loot_without_win).count();
    println!(
        "loot: not predictable (needs the target's resources); reports with loot but no attacker win: {bad_loot}"
    );
}

fn print_battle(r: &BattleResult) {
    let lp = mean(r.losses.iter().map(|c| c.p));
    let re = mean(r.round_cmps.iter().map(|c| c.cmp.rel_err()));
    println!(
        "{:<16} {:<8} {:>6.3}  winner {:<8} P={:<5.3}  rounds {} [{}-{}] P={:<5.3}  loss-p {:<5}  rnd-err {}",
        r.id,
        r.stratum.name(),
        r.score,
        r.real_winner.as_str(),
        r.p_winner,
        r.real_rounds,
        r.rounds_min,
        r.rounds_max,
        r.p_rounds,
        num(lp),
        pct(re)
    );
}

fn rules_line(rules: &Rules) -> String {
    let rf = if rules.rapidfire_overrides.is_empty() {
        "none".to_string()
    } else {
        rules
            .rapidfire_overrides
            .iter()
            .map(|(s, t, n)| format!("{s}:{t}={n}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "bounce={} explosion={} rf-living={} integer-stats={} instant={} rf-overrides={} debris={} moon-cap={}",
        match rules.bounce {
            BounceRule::MaxShield => "max",
            BounceRule::CurrentShield => "current",
        },
        match rules.explosion {
            ExplosionCheck::EveryHit => "every",
            ExplosionCheck::HullDamageOnly => "hull",
        },
        if rules.rapidfire_needs_living_target {
            "on"
        } else {
            "off"
        },
        if rules.integer_stats { "on" } else { "off" },
        rules
            .instant_ratio
            .map(|r| format!("{r:e}"))
            .unwrap_or_else(|| "off".into()),
        rf,
        rules.universe.debris_ships,
        rules.universe.moon_cap_pct,
    )
}

fn load(dir: &Path) -> Result<Vec<(String, BattleJson)>, String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let bj = BattleJson::parse(&text).map_err(|e| format!("{}: {e}", p.display()))?;
            let id = bj.id.clone().unwrap_or_else(|| {
                p.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
            Ok((id, bj))
        })
        .collect()
}

fn main() -> ExitCode {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let battles = match load(&opts.dir) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let t0 = Instant::now();
    let mut results = Vec::new();
    for (id, bj) in &battles {
        if !opts.only.is_empty() && !opts.only.iter().any(|p| id.starts_with(p.as_str())) {
            continue;
        }
        match evaluate(id.clone(), bj, &opts) {
            Ok(r) => results.push(r),
            Err(e) => eprintln!("skipping {id}: {e}"),
        }
    }
    let secs = t0.elapsed().as_secs_f64();

    println!(
        "validate: {} battles, {} runs each, seed {}, engine {VERSION}",
        results.len(),
        opts.runs,
        opts.seed
    );
    println!("rules: {}", rules_line(&opts.rules));
    let count = |s: Stratum| results.iter().filter(|r| r.stratum == s).count();
    println!(
        "strata: empty {}, lopsided {}, fight {}",
        count(Stratum::Empty),
        count(Stratum::Lopsided),
        count(Stratum::Fight)
    );
    println!();
    print_headline(&results);
    print_rounds(&results);
    print_post(&results);

    let mut sorted: Vec<&BattleResult> = results.iter().collect();
    sorted.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.id.cmp(&b.id)));
    if opts.per_battle {
        println!();
        println!("all battles, worst first:");
        for r in &sorted {
            print_battle(r);
        }
    } else if opts.worst > 0 {
        println!();
        println!("worst {} battles by score:", opts.worst.min(sorted.len()));
        for r in sorted.iter().take(opts.worst) {
            print_battle(r);
        }
    }
    eprintln!("({secs:.1} s)");
    ExitCode::SUCCESS
}
