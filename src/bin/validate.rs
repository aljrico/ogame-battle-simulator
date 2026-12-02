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

use ogame_battle_simulator::engine::rebuilt;
use ogame_battle_simulator::json::{unit_map, BattleJson, RoundJson};
use ogame_battle_simulator::mc::{self, Dist, Summary};
use ogame_battle_simulator::rng::{mix64, Rng};
use ogame_battle_simulator::{
    Battle, BounceRule, ExplosionCheck, Fleet, Outcome, Prepared, Rules, Side, Universe, Winner,
    VERSION,
};

const USAGE: &str = "usage: validate <dir> [--runs N] [--seed S] [--seeds K] [--worst K] [--per-battle] [--detail ID]
                [--bounce max|current] [--explosion every|hull] [--rf-living on|off] [--integer-stats on|off]
                [--only ID,ID...]
                [--instant RATIO|off] [--rf SHOOTER:TARGET=N]... [--repair-below N] [--shield-step on|off]
                [--teacher]

Replays every battle JSON in <dir> N times (default 1000) and prints accuracy metrics.
With --seeds K > 1 the corpus is replayed with seeds S..S+K-1 and the headline numbers are
printed as mean ± sd across seeds. The rule switches override the defaults to compare
variants of open rules. --teacher adds teacher-forced rounds: each real round from round 2
on is simulated alone, from the composition the report gives at its start, so its shots
and strength are compared without the drift of earlier rounds. Exits 1 if no battle is
selected or any selected battle fails.";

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
    /// The report's round log is an instant-calculation placeholder (see `synthetic_log`), so
    /// its per-round numbers are not compared, whatever rule variant is being tested.
    synthetic_log: bool,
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
    /// With `--teacher`: rounds 2 and later, each simulated alone from the report's own
    /// composition at its start (see `teacher_forced`).
    teacher: Vec<RoundCmp>,
    /// With `--teacher`: side-rounds where no shot can chain (no rapid fire against any
    /// target type present), so hits and strength are certain: (round, hits exact, strength
    /// exact, relative strength residual).
    exact_rounds: Vec<(usize, bool, bool, f64)>,
    /// Units killed per round, side and type (`stat` unused), against the runs that reached
    /// that round.
    round_kills: Vec<RoundCmp>,
    /// Per real round: the share of runs that reached it.
    reach: Vec<(usize, f64)>,
    /// Rounds in the real log the simulation never reached in any run.
    rounds_unreached: usize,
    /// Per real kill entry (side and type with losses) in a round no run reached: the round.
    /// These count as misses (p 0, outside the band) in the per-round loss columns.
    kills_unreached: Vec<usize>,
    moon: Option<(f64, f64)>,
    repaired: Vec<Cmp>,
    /// Per defense type: (real units lost, the rebuild rule applied to exactly that loss).
    /// Separates the rebuild rule from how well the fight predicts the losses.
    rebuild_given_loss: Vec<(u64, Cmp)>,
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
    seeds: u64,
    worst: usize,
    per_battle: bool,
    teacher: bool,
    rules: Rules,
}

fn parse_args() -> Result<Opts, String> {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut runs = 1000;
    let mut seed = 1;
    let mut seeds = 1;
    let mut worst = 10;
    let mut per_battle = false;
    let mut teacher = false;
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
            "--seeds" => seeds = next(&mut args, &a)?.parse().map_err(|_| "bad --seeds")?,
            "--worst" => worst = next(&mut args, &a)?.parse().map_err(|_| "bad --worst")?,
            "--per-battle" => per_battle = true,
            "--teacher" => teacher = true,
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
                    match v.parse::<f64>() {
                        Ok(r) if r.is_finite() && r >= 1.0 => Some(r),
                        _ => {
                            return Err(format!(
                                "bad --instant {v} (a ratio of at least 1, or off)"
                            ))
                        }
                    }
                }
            }
            "--shield-step" => {
                rules.shield_step = match next(&mut args, &a)?.as_str() {
                    "on" => true,
                    "off" => false,
                    v => return Err(format!("bad --shield-step {v}")),
                }
            }
            "--repair-below" => {
                rules.universe.repair_per_unit_below = next(&mut args, &a)?
                    .parse()
                    .map_err(|_| "bad --repair-below")?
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
        seeds: seeds.max(1),
        worst,
        per_battle,
        teacher,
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

/// Whether a report's round log is the placeholder instant calculation writes (docs/RULES.md
/// section 3.8), judged from the report alone so that no rule switch can change it: exactly
/// one round, one side lost every unit and the other none, and the surviving side's strength
/// is a nonzero multiple of 10⁴. All 16 such logs in the corpus fit, and no real fight does.
fn synthetic_log(bj: &BattleJson, prep: &Prepared, real_killed: &[BTreeMap<u16, u64>; 2]) -> bool {
    let Some([r]) = bj.round_log.as_deref() else {
        return false;
    };
    let killed = |si: usize| real_killed[si].values().sum::<u64>();
    let (na, nd) = (
        prep.total_units(Side::Attacker),
        prep.total_units(Side::Defender),
    );
    let survivor_strength = if killed(0) == na && killed(1) == 0 {
        r.d[0]
    } else if killed(1) == nd && killed(0) == 0 {
        r.a[0]
    } else {
        return false;
    };
    survivor_strength > 0.0 && survivor_strength % 1e4 == 0.0
}

fn evaluate(
    id: String,
    bj: &BattleJson,
    opts: &Opts,
    base_seed: u64,
) -> Result<BattleResult, String> {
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
    let seed = mix64(base_seed ^ fnv(&id));
    let outcomes = mc::run_traced(&prep, opts.runs, seed);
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

    let synthetic = synthetic_log(bj, &prep, &real_killed);
    if base_seed == opts.seed
        && opts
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
    let mut round_kills = Vec::new();
    let mut reach = Vec::new();
    let mut rounds_unreached = 0;
    let mut kills_unreached = Vec::new();
    let n_groups = prep.groups().len();
    let log = bj.round_log.as_deref().filter(|_| !synthetic);
    if let Some(log) = log {
        for (ri, r) in log.iter().enumerate() {
            // A real round is compared with the runs that simulated it. If none did (they
            // ended sooner, or instant calculation skipped the fight) it scores 0.
            let reached: Vec<&Outcome> = outcomes
                .iter()
                .filter(|o| !o.instant && o.round_stats.len() > ri)
                .collect();
            reach.push((ri + 1, reached.len() as f64 / outcomes.len() as f64));
            if reached.is_empty() {
                rounds_unreached += 1;
                for real in [&r.killed_a, &r.killed_d] {
                    let real = unit_map(real).map_err(|e| e.to_string())?;
                    let mut types: Vec<u16> = real
                        .iter()
                        .filter(|&&(_, n)| n > 0)
                        .map(|&(u, _)| u)
                        .collect();
                    types.sort_unstable();
                    types.dedup();
                    kills_unreached.extend(types.iter().map(|_| ri + 1));
                }
                continue;
            }
            for (si, (side, real)) in [(Side::Attacker, &r.killed_a), (Side::Defender, &r.killed_d)]
                .into_iter()
                .enumerate()
            {
                let real = unit_map(real).map_err(|e| e.to_string())?;
                for (unit, (_, cost)) in side_unit_counts(&prep, side) {
                    let sim: Vec<f64> = reached
                        .iter()
                        .map(|o| {
                            let row = &o.round_killed[ri * n_groups..(ri + 1) * n_groups];
                            prep.groups()
                                .iter()
                                .zip(row)
                                .filter(|(g, _)| g.side == side && g.unit == unit)
                                .map(|(_, &k)| k as f64)
                                .sum()
                        })
                        .collect();
                    let real = real
                        .iter()
                        .filter(|(u, _)| *u == unit)
                        .map(|&(_, n)| n as f64)
                        .sum::<f64>();
                    let dist = Dist::new(sim);
                    if real > 0.0 || dist.max() > 0.0 {
                        round_kills.push(RoundCmp {
                            round: ri + 1,
                            stat: si,
                            cmp: Cmp::new(&dist, real, cost),
                        });
                    }
                }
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

    let (teacher, exact_rounds) = match log {
        Some(log) if opts.teacher && stratum == Stratum::Fight => {
            teacher_forced(&battle, log, opts, seed)?
        }
        _ => Default::default(),
    };

    let moon = bj
        .moon
        .as_ref()
        .and_then(|m| m.chance)
        .map(|real| (real, summary.moon_chance.mean()));

    let mut repaired = Vec::new();
    let mut rebuild_given_loss = Vec::new();
    if let Some(rep) = &bj.repaired {
        let rep: BTreeMap<u16, u64> = unit_map(rep)
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
        let mut rng = Rng::new(mix64(seed ^ 0x0052_4542_5549_4c44));
        for (unit, (_, cost)) in side_unit_counts(&prep, Side::Defender) {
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
            repaired.push(Cmp::new(&Dist::new(sim), real, cost));
            let given: Vec<f64> = (0..opts.runs)
                .map(|_| rebuilt(lost, &opts.rules.universe, &mut rng) as f64)
                .collect();
            rebuild_given_loss.push((lost, Cmp::new(&Dist::new(given), real, cost)));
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
        synthetic_log: synthetic,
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
        teacher,
        exact_rounds,
        round_kills,
        reach,
        rounds_unreached,
        kills_unreached,
        moon,
        repaired,
        rebuild_given_loss,
        loot_without_win,
        score,
    })
}

type TeacherForced = (Vec<RoundCmp>, Vec<(usize, bool, bool, f64)>);

/// Teacher forcing (`--teacher`): every real round from round 2 on is simulated alone, from
/// the composition the report gives at its start (the starting units minus the real kills of
/// earlier rounds). Shields regenerate every round and hull damage changes neither who fires
/// nor rapid fire, so shots and strength depend only on that composition: they test the
/// mechanics without the drift that free-running rounds carry. Hull damage from earlier
/// rounds is unknown, so every unit starts the round with a full hull: kills and absorbed are
/// biased (fewer deaths, so fewer wasted shots and more absorbed) and are not compared.
/// Battles with more than one fleet on a side are skipped, because the report's kills don't
/// say which fleet lost them.
fn teacher_forced(
    battle: &Battle,
    log: &[RoundJson],
    opts: &Opts,
    seed: u64,
) -> Result<TeacherForced, String> {
    let (mut cmps, mut exact) = (Vec::new(), Vec::new());
    if battle.attackers.len() != 1 || battle.defenders.len() != 1 {
        return Ok((cmps, exact));
    }
    let rules = Rules {
        max_rounds: 1,
        instant_ratio: None,
        ..opts.rules.clone()
    };
    let mut comp: [BTreeMap<u16, u64>; 2] = [
        battle.attackers[0].units.iter().copied().collect(),
        battle.defenders[0].units.iter().copied().collect(),
    ];
    for (ri, r) in log.iter().enumerate() {
        if ri > 0 {
            let fleet = |si: usize, f: &Fleet| Fleet {
                units: comp[si]
                    .iter()
                    .filter(|(_, &n)| n > 0)
                    .map(|(&u, &n)| (u, n))
                    .collect(),
                ..f.clone()
            };
            let b = Battle {
                attackers: vec![fleet(0, &battle.attackers[0])],
                defenders: vec![fleet(1, &battle.defenders[0])],
            };
            let prep = Prepared::new(&b, &rules).map_err(|e| e.to_string())?;
            if prep.total_units(Side::Attacker) == 0 || prep.total_units(Side::Defender) == 0 {
                return Err(format!("round {} starts with an empty side", ri + 1));
            }
            let outs = mc::run(&prep, opts.runs, mix64(seed ^ (ri as u64 + 1)));
            for (side, real) in [(Side::Attacker, &r.a), (Side::Defender, &r.d)] {
                let stat_of = |o: &Outcome| {
                    let rs = &o.round_stats[0];
                    if side == Side::Attacker {
                        rs.attacker
                    } else {
                        rs.defender
                    }
                };
                for (stat, &real_value) in real.iter().take(2).enumerate() {
                    let vals: Vec<f64> = outs
                        .iter()
                        .map(|o| match stat {
                            0 => stat_of(o).strength,
                            _ => stat_of(o).hits as f64,
                        })
                        .collect();
                    cmps.push(RoundCmp {
                        round: ri + 1,
                        stat,
                        cmp: Cmp::new(&Dist::new(vals), real_value, 1.0),
                    });
                }
                if !prep.can_chain(side) {
                    let shooters = match side {
                        Side::Attacker => prep.attacker_groups(),
                        Side::Defender => prep.defender_groups(),
                    };
                    let strength: f64 = shooters.iter().map(|g| g.damage * g.count as f64).sum();
                    let hits: u64 = shooters.iter().map(|g| g.count).sum();
                    exact.push((
                        ri + 1,
                        hits as f64 == real[1],
                        strength == real[0],
                        (real[0] - strength) / strength.max(1.0),
                    ));
                }
            }
        }
        for (si, m) in [(0, &r.killed_a), (1, &r.killed_d)] {
            for (u, n) in unit_map(m).map_err(|e| e.to_string())? {
                let c = comp[si].entry(u).or_default();
                *c = c
                    .checked_sub(n)
                    .ok_or("the report kills more units than it has")?;
            }
        }
    }
    Ok((cmps, exact))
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

const STRATA: [(&str, Option<Stratum>); 4] = [
    ("all", None),
    ("empty", Some(Stratum::Empty)),
    ("lopsided", Some(Stratum::Lopsided)),
    ("fight", Some(Stratum::Fight)),
];

/// Headline columns: name, and whether the value prints as a percentage.
const COLUMNS: [(&str, bool); 15] = [
    ("winner", true),
    ("P(win)", true),
    ("rnd-in", true),
    ("P(rnd)", true),
    ("loss-n", false),
    ("loss-p", false),
    ("cov90", true),
    ("pct", false),
    ("loss-err", true),
    ("rnd-err", true),
    ("rnd-p", false),
    ("score", false),
    ("rk-n", false),
    ("rk-p", false),
    ("rk-cov", true),
];

/// The headline numbers of one stratum, in [`COLUMNS`] order.
fn headline(rs: &[&BattleResult]) -> [f64; 15] {
    let losses: Vec<&Cmp> = rs.iter().flat_map(|r| &r.losses).collect();
    let rounds: Vec<&RoundCmp> = rs.iter().flat_map(|r| &r.round_cmps).collect();
    let kills: Vec<&Cmp> = rs
        .iter()
        .flat_map(|r| &r.round_kills)
        .map(|c| &c.cmp)
        .collect();
    // Real rounds no run reached score 0 (6 numbers each), as in the per-battle score, and
    // their real kill entries count as misses: a variant that ends battles too early must
    // not look better for it.
    let rounds_missed: usize = rs.iter().map(|r| r.rounds_unreached * 6).sum();
    let kills_missed: usize = rs.iter().map(|r| r.kills_unreached.len()).sum();
    let with_misses = |sum: f64, n: usize, missed: usize| {
        if n + missed == 0 {
            f64::NAN
        } else {
            sum / (n + missed) as f64
        }
    };
    [
        mean(rs.iter().map(|r| r.modal_ok as u8 as f64)),
        mean(rs.iter().map(|r| r.p_winner)),
        mean(rs.iter().map(|r| {
            (r.real_rounds >= r.rounds_min && r.real_rounds <= r.rounds_max) as u8 as f64
        })),
        mean(rs.iter().map(|r| r.p_rounds)),
        losses.len() as f64,
        mean(losses.iter().map(|c| c.p)),
        mean(losses.iter().map(|c| c.in_band as u8 as f64)),
        mean(losses.iter().map(|c| c.pct)),
        weighted_err(&losses),
        mean(rounds.iter().map(|c| c.cmp.rel_err())),
        with_misses(
            rounds.iter().map(|c| c.cmp.p).sum(),
            rounds.len(),
            rounds_missed,
        ),
        mean(rs.iter().map(|r| r.score)),
        (kills.len() + kills_missed) as f64,
        with_misses(kills.iter().map(|c| c.p).sum(), kills.len(), kills_missed),
        with_misses(
            kills.iter().filter(|c| c.in_band).count() as f64,
            kills.len(),
            kills_missed,
        ),
    ]
}

fn in_stratum(results: &[BattleResult], st: Option<Stratum>) -> Vec<&BattleResult> {
    results
        .iter()
        .filter(|r| st.is_none_or(|s| r.stratum == s))
        .collect()
}

fn print_headline(results: &[BattleResult]) {
    let cols = &COLUMNS[..12];
    print!("{:<9} {:>3}", "stratum", "n");
    for (name, _) in cols {
        print!(" {name:>8}");
    }
    println!();
    for (name, st) in STRATA {
        let rs = in_stratum(results, st);
        if rs.is_empty() {
            continue;
        }
        print!("{name:<9} {:>3}", rs.len());
        for ((col, is_pct), v) in cols.iter().zip(headline(&rs)) {
            let cell = match (*is_pct, *col) {
                (true, _) => pct(v),
                (false, "loss-n") => format!("{v:.0}"),
                _ => num(v),
            };
            print!(" {cell:>8}");
        }
        println!();
    }
}

/// `--seeds K`: the headline of every stratum as mean ± sd across seeds.
fn print_seed_summary(per_seed: &[Vec<BattleResult>]) {
    println!();
    println!(
        "across {} seeds, mean ± sd (rk-*: per-round losses by type, see below):",
        per_seed.len()
    );
    print!("{:<9} {:>3}", "stratum", "n");
    let shown: Vec<usize> = (0..COLUMNS.len())
        .filter(|&i| !matches!(COLUMNS[i].0, "loss-n" | "rk-n"))
        .collect();
    for &i in &shown {
        print!(" {:>15}", COLUMNS[i].0);
    }
    println!();
    for (name, st) in STRATA {
        let rows: Vec<[f64; 15]> = per_seed
            .iter()
            .map(|res| in_stratum(res, st))
            .filter(|rs| !rs.is_empty())
            .map(|rs| headline(&rs))
            .collect();
        if rows.is_empty() {
            continue;
        }
        print!("{name:<9} {:>3}", in_stratum(&per_seed[0], st).len());
        for &i in &shown {
            let vals: Vec<f64> = rows.iter().map(|r| r[i]).filter(|v| !v.is_nan()).collect();
            let cell = if vals.is_empty() {
                "-".to_string()
            } else {
                let m = mean(vals.iter().copied());
                let sd = (vals.iter().map(|v| (v - m).powi(2)).sum::<f64>()
                    / (vals.len().max(2) - 1) as f64)
                    .sqrt();
                if COLUMNS[i].1 {
                    format!("{:.1}±{:.1}%", 100.0 * m, 100.0 * sd)
                } else {
                    format!("{m:.3}±{sd:.3}")
                }
            };
            print!(" {cell:>15}");
        }
        println!();
    }
    let unreached: Vec<usize> = per_seed
        .iter()
        .map(|res| res.iter().map(|r| r.rounds_unreached).sum())
        .collect();
    if unreached.iter().any(|&u| u > 0) {
        println!(
            "real rounds never reached by any run, per seed: {unreached:?} (scored as misses)"
        );
    }
}

/// Per-round losses by unit type, fight stratum: when each type dies, not just how many.
fn print_round_kills(results: &[BattleResult]) {
    let fights: Vec<&BattleResult> = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .collect();
    let cmps: Vec<&RoundCmp> = fights.iter().flat_map(|r| &r.round_kills).collect();
    let missed: Vec<usize> = fights
        .iter()
        .flat_map(|r| r.kills_unreached.iter().copied())
        .collect();
    if cmps.is_empty() && missed.is_empty() {
        return;
    }
    println!();
    println!("per-round losses by type, fight stratum (runs that reached the round): n | mean two-sided p | in 5-95% band | mean percentile | value-weighted error; reach = mean share of runs reaching the round. Real losses in a round no run reached count in n, p (as 0) and the band (as out)");
    println!(
        "{:<6} {:>4} {:>8} {:>8} {:>8} {:>9} {:>7}",
        "round", "n", "p", "cov90", "pct", "w-err", "reach"
    );
    let max_round = cmps
        .iter()
        .map(|c| c.round)
        .chain(missed.iter().copied())
        .max()
        .unwrap_or(0);
    let row = |label: String, sel: &dyn Fn(usize) -> bool| {
        let v: Vec<&Cmp> = cmps
            .iter()
            .filter(|c| sel(c.round))
            .map(|c| &c.cmp)
            .collect();
        let m = missed.iter().filter(|&&r| sel(r)).count();
        let n = (v.len() + m).max(1) as f64;
        let (p_sum, band) = v
            .iter()
            .fold((0.0, 0usize), |(p, b), c| (p + c.p, b + c.in_band as usize));
        let reach = mean(
            fights
                .iter()
                .flat_map(|r| &r.reach)
                .filter(|(round, _)| sel(*round))
                .map(|(_, share)| *share),
        );
        println!(
            "{:<6} {:>4} {:>8} {:>8} {:>8} {:>9} {:>7}",
            label,
            v.len() + m,
            num(p_sum / n),
            pct(band as f64 / n),
            num(mean(v.iter().map(|c| c.pct))),
            pct(weighted_err(&v)),
            pct(reach)
        );
    };
    for r in 1..=max_round {
        row(r.to_string(), &|round| round == r);
    }
    row("all".into(), &|_| true);
}

fn print_rounds(results: &[BattleResult]) {
    if !print_round_table(
        results,
        "per round, fight stratum",
        &|r| &r.round_cmps,
        &["strength", "hits", "absorbed"],
    ) {
        return;
    }
    let unreached: usize = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .map(|r| r.rounds_unreached)
        .sum();
    if unreached > 0 {
        println!("(real rounds never reached by any run: {unreached}. This table leaves them out; the headline rnd-p and the score count each of their numbers as p 0)");
    }
}

fn print_round_table(
    results: &[BattleResult],
    title: &str,
    pick: &dyn Fn(&BattleResult) -> &Vec<RoundCmp>,
    stats: &[&str],
) -> bool {
    let cmps: Vec<&RoundCmp> = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .flat_map(pick)
        .collect();
    if cmps.is_empty() {
        return false;
    }
    println!();
    println!("{title}. Per stat: mean relative error of the simulated mean | value-weighted error | share of real values in the simulated 5-95% band | mean two-sided p");
    print!("{:<6} {:>4}", "round", "n");
    for s in stats {
        print!(" {s:>30}");
    }
    println!();
    let max_round = cmps.iter().map(|c| c.round).max().unwrap_or(0);
    let row = |label: String, sel: &dyn Fn(&RoundCmp) -> bool| {
        let per_stat: Vec<String> = (0..stats.len())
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
        print!("{label:<6} {n:>4}");
        for p in &per_stat {
            print!(" {p:>30}");
        }
        println!();
    };
    for r in 1..=max_round {
        if cmps.iter().any(|c| c.round == r) {
            row(r.to_string(), &|c: &RoundCmp| c.round == r);
        }
    }
    row("all".into(), &|_| true);
    true
}

/// `--teacher`: rounds 2+ simulated alone from the report's composition, and the side-rounds
/// whose hits and strength are certain.
fn print_teacher(results: &[BattleResult]) {
    if !print_round_table(
        results,
        "teacher-forced rounds (each simulated alone from the report's composition at its start; full hulls, so kills and absorbed are not compared), fight stratum",
        &|r| &r.teacher,
        &["strength", "hits"],
    ) {
        return;
    }
    let exact: Vec<&(usize, bool, bool, f64)> = results
        .iter()
        .filter(|r| r.stratum == Stratum::Fight)
        .flat_map(|r| &r.exact_rounds)
        .collect();
    let off: Vec<f64> = exact.iter().filter(|e| !e.2).map(|e| e.3).collect();
    println!(
        "certain side-rounds (no rapid fire possible), rounds 2+: n={}, hits exact {}, strength exact {}; strength residuals where not exact: n={}, mean {}, range {} to {}",
        exact.len(),
        exact.iter().filter(|e| e.1).count(),
        exact.iter().filter(|e| e.2).count(),
        off.len(),
        pct(mean(off.iter().copied())),
        pct(off.iter().copied().fold(f64::INFINITY, f64::min)),
        pct(off.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
    );
}

fn print_post(results: &[BattleResult], rules: &Rules) {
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
        "defenses rebuilt: n={}, value-weighted (by unit cost) error {}, in 5-95% band {}, mean two-sided p {}",
        rep.len(),
        pct(weighted_err(&rep)),
        pct(mean(rep.iter().map(|c| c.in_band as u8 as f64))),
        num(mean(rep.iter().map(|c| c.p)))
    );
    let below = rules.universe.repair_per_unit_below;
    for (label, sel) in [
        (
            format!("lost < {below}"),
            &(|l: u64| l < below) as &dyn Fn(u64) -> bool,
        ),
        (format!("lost >= {below}"), &|l: u64| l >= below),
    ] {
        let given: Vec<(u64, &Cmp)> = results
            .iter()
            .flat_map(|r| &r.rebuild_given_loss)
            .filter(|(l, _)| sel(*l))
            .map(|(l, c)| (*l, c))
            .collect();
        let cmps: Vec<&Cmp> = given.iter().map(|(_, c)| *c).collect();
        // Above the rule's 80% ceiling: a sign of an Engineer (section 4). Only meaningful
        // for large losses, where one unit is a small share.
        let high = given
            .iter()
            .filter(|(l, c)| *l >= below && c.real > 0.8 * *l as f64)
            .count();
        println!(
            "  rebuild rule given the real losses, {label}: n={}, mean two-sided p {}, in 5-95% band {}, mean percentile {}, rebuilt above 80% {high}",
            cmps.len(),
            num(mean(cmps.iter().map(|c| c.p))),
            pct(mean(cmps.iter().map(|c| c.in_band as u8 as f64))),
            num(mean(cmps.iter().map(|c| c.pct))),
        );
    }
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
        "bounce={} explosion={} shield-step={} rf-living={} integer-stats={} instant={} rf-overrides={} debris={} moon-cap={}",
        match rules.bounce {
            BounceRule::MaxShield => "max",
            BounceRule::CurrentShield => "current",
        },
        match rules.explosion {
            ExplosionCheck::EveryHit => "every",
            ExplosionCheck::HullDamageOnly => "hull",
        },
        if rules.shield_step { "on" } else { "off" },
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
    let selected: Vec<&(String, BattleJson)> = battles
        .iter()
        .filter(|(id, _)| {
            opts.only.is_empty() || opts.only.iter().any(|p| id.starts_with(p.as_str()))
        })
        .collect();
    if selected.is_empty() {
        eprintln!("no battles selected in {}", opts.dir.display());
        return ExitCode::FAILURE;
    }
    let mut per_seed: Vec<Vec<BattleResult>> = Vec::new();
    let mut failed = 0;
    for k in 0..opts.seeds {
        let base_seed = opts.seed.wrapping_add(k);
        let mut results = Vec::new();
        for (id, bj) in &selected {
            match evaluate(id.clone(), bj, &opts, base_seed) {
                Ok(r) => results.push(r),
                Err(e) => {
                    if k == 0 {
                        failed += 1;
                        eprintln!("failed {id}: {e}");
                    }
                }
            }
        }
        per_seed.push(results);
    }
    let results = &per_seed[0];
    let secs = t0.elapsed().as_secs_f64();

    println!(
        "validate: {} battles, {} runs each, seed {}, engine {VERSION}",
        results.len(),
        opts.runs,
        opts.seed
    );
    if failed > 0 {
        println!(
            "selected {}, evaluated {}, failed {failed}",
            selected.len(),
            results.len()
        );
    }
    println!("rules: {}", rules_line(&opts.rules));
    let count = |s: Stratum| results.iter().filter(|r| r.stratum == s).count();
    println!(
        "strata: empty {}, lopsided {}, fight {}; synthetic (instant-calculation) round logs, not compared: {}",
        count(Stratum::Empty),
        count(Stratum::Lopsided),
        count(Stratum::Fight),
        results.iter().filter(|r| r.synthetic_log).count()
    );
    println!();
    print_headline(results);
    print_rounds(results);
    print_teacher(results);
    print_round_kills(results);
    print_post(results, &opts.rules);
    if per_seed.len() > 1 {
        print_seed_summary(&per_seed);
    }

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
    if failed > 0 {
        eprintln!("{failed} of {} selected battles failed", selected.len());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
