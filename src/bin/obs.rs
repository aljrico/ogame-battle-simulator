//! `obs`: simulate one battle many times and print the outcome distribution.
//!
//! ```text
//! cargo run --release --bin obs -- battle.json --runs 1000 --seed 1
//! ```

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Instant;

use ogame_battle_simulator::engine::unit_name;
use ogame_battle_simulator::json::BattleJson;
use ogame_battle_simulator::mc::{self, Dist, Summary};
use ogame_battle_simulator::{scenarios, Prepared, Rules, Side, VERSION};

const USAGE: &str = "usage: obs <battle.json> [--runs N] [--seed S] [--serial]
       obs --scenario small|mid|huge|fodder [--runs N] [--seed S] [--serial]

Simulates the battle N times (default 1000) from seed S (default 1) and prints the
distribution of winners, rounds, losses, debris and moon chance. --serial runs on one
thread. --scenario runs one of the built-in benchmark battles instead of a file.
The battle format is that of fixtures/battles (only `attackers` and `defenders` are
required).";

fn short(x: f64) -> String {
    let a = x.abs();
    if a >= 1e9 {
        format!("{:.2}G", x / 1e9)
    } else if a >= 1e6 {
        format!("{:.2}M", x / 1e6)
    } else if a >= 1e4 {
        format!("{:.1}k", x / 1e3)
    } else if x.fract() == 0.0 {
        format!("{x:.0}")
    } else {
        format!("{x:.1}")
    }
}

fn spread(d: &Dist) -> String {
    format!(
        "{} [p5 {}, p50 {}, p95 {}]",
        short(d.mean()),
        short(d.quantile(0.05)),
        short(d.quantile(0.5)),
        short(d.quantile(0.95))
    )
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    let mut runs = 1000u64;
    let mut seed = 1u64;
    let mut serial = false;
    let mut scenario = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--runs" | "-n" => runs = args.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--seed" | "-s" => match args.next().and_then(|v| v.parse().ok()) {
                Some(s) => seed = s,
                None => {
                    eprintln!("--seed must be an unsigned integer");
                    return ExitCode::from(2);
                }
            },
            "--serial" => serial = true,
            "--scenario" => scenario = args.next(),
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if path.is_none() => path = Some(a),
            _ => {
                eprintln!("unexpected argument {a:?}\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if runs == 0 {
        eprintln!("--runs must be a positive integer");
        return ExitCode::from(2);
    }
    let (battle, path) = if let Some(name) = scenario {
        match scenarios::by_name(&name) {
            Some(b) => (b, format!("scenario {name}")),
            None => {
                eprintln!("unknown scenario {name:?}; known: {:?}", scenarios::NAMES);
                return ExitCode::from(2);
            }
        }
    } else {
        let Some(path) = path else {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("cannot read {path}: {e}");
                return ExitCode::FAILURE;
            }
        };
        match BattleJson::parse(&text).and_then(|b| b.battle()) {
            Ok(b) => (b, path),
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::FAILURE;
            }
        }
    };
    let rules = Rules::default();
    let prep = match Prepared::new(&battle, &rules) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };

    let t0 = Instant::now();
    let (s, shots) = if serial {
        mc::summarize_serial(&prep, runs, seed)
    } else {
        let outcomes = mc::run(&prep, runs, seed);
        let shots = outcomes
            .iter()
            .flat_map(|o| &o.round_stats)
            .map(|r| r.attacker.hits + r.defender.hits)
            .sum();
        (Summary::new(&prep, &outcomes), shots)
    };
    let secs = t0.elapsed().as_secs_f64();
    // Buffered, so a closed pipe (`obs ... | head`) ends quietly instead of panicking.
    let mut out = String::new();

    writeln!(
        out,
        "ogame-battle-simulator {VERSION}: {runs} runs, seed {seed}, {:.3} s ({:.0} sims/s{})",
        secs,
        runs as f64 / secs.max(1e-9),
        if serial { ", 1 thread" } else { "" }
    )
    .unwrap();
    writeln!(out,
        "attacker: {} fleet(s), {} units, weapon strength {} | defender: {} fleet(s), {} units, weapon strength {}",
        battle.attackers.len(),
        prep.total_units(Side::Attacker),
        short(prep.strength(Side::Attacker)),
        battle.defenders.len(),
        prep.total_units(Side::Defender),
        short(prep.strength(Side::Defender)),
    ).unwrap();
    let per_run = shots as f64 / runs as f64;
    writeln!(
        out,
        "shots per run {:.0}; {:.1} ns per shot{}",
        per_run,
        secs * 1e9 / shots.max(1) as f64,
        if serial {
            ""
        } else {
            " (wall clock, all threads)"
        }
    )
    .unwrap();
    if s.instant > 0.0 {
        writeln!(
            out,
            "instant calculation: the weaker side is destroyed without a fight (RULES 3.8)"
        )
        .unwrap();
    }
    out.push('\n');
    writeln!(
        out,
        "winner   attacker {:5.1}%   defender {:5.1}%   draw {:5.1}%",
        100.0 * s.attacker_wins,
        100.0 * s.defender_wins,
        100.0 * s.draws
    )
    .unwrap();
    let rounds: Vec<String> = s
        .rounds
        .iter()
        .enumerate()
        .filter(|(_, &p)| p > 0.0)
        .map(|(r, p)| format!("{r}: {:.1}%", 100.0 * p))
        .collect();
    writeln!(out, "rounds   {}", rounds.join("   ")).unwrap();
    writeln!(out, "lost     attacker {}", spread(&s.lost_attacker)).unwrap();
    writeln!(out, "         defender {}", spread(&s.lost_defender)).unwrap();
    writeln!(out, "debris   {}", spread(&s.debris)).unwrap();
    writeln!(out, "moon     {}%", spread(&s.moon_chance)).unwrap();
    out.push('\n');
    writeln!(
        out,
        "{:<9} {:<22} {:>10} {:>10} {:>8} {:>8} {:>8} {:>10}",
        "side", "unit", "count", "lost mean", "p5", "p50", "p95", "rebuilt"
    )
    .unwrap();
    for (i, g) in prep.groups().iter().enumerate() {
        let k = &s.killed[i];
        let side = match g.side {
            Side::Attacker => "attacker",
            Side::Defender => "defender",
        };
        let rebuilt = if g.is_defense && g.side == Side::Defender {
            short(s.repaired[i].mean())
        } else {
            String::new()
        };
        writeln!(
            out,
            "{:<9} {:<22} {:>10} {:>10} {:>8} {:>8} {:>8} {:>10}",
            side,
            format!("{} ({})", unit_name(g.unit), g.unit),
            g.count,
            short(k.mean()),
            short(k.quantile(0.05)),
            short(k.quantile(0.5)),
            short(k.quantile(0.95)),
            rebuilt
        )
        .unwrap();
    }
    let _ = std::io::stdout().write_all(out.as_bytes());
    ExitCode::SUCCESS
}
