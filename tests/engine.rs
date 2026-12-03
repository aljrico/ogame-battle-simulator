//! Rule-by-rule tests on tiny battles. Section numbers refer to docs/RULES.md.

use ogame_battle_simulator::mc::{self, Summary};
use ogame_battle_simulator::{
    simulate, Battle, ExplosionCheck, Fleet, Outcome, Prepared, Rng, Rules, Side, Simulator, Tech,
    Universe, Winner,
};

fn fleet(pct: f64, units: &[(u16, u64)]) -> Fleet {
    Fleet::new(Tech::new(pct, pct, pct), units)
}

fn battle(att: Fleet, def: Fleet) -> Battle {
    Battle {
        attackers: vec![att],
        defenders: vec![def],
    }
}

fn prep(b: &Battle) -> Prepared {
    Prepared::new(b, &Rules::default()).unwrap()
}

fn group(p: &Prepared, side: Side, unit: u16) -> &ogame_battle_simulator::Group {
    p.groups()
        .iter()
        .find(|g| g.side == side && g.unit == unit)
        .unwrap()
}

#[test]
fn tech_percent_is_added_to_100_and_damage_is_floored() {
    // Section 2: 250 means +250%, so a small cargo's weapon 5 becomes 17.5, fired as 17
    // (section 3.9).
    let b = Battle {
        attackers: vec![Fleet::new(Tech::new(250.0, 200.0, 220.0), &[(202, 1)])],
        defenders: vec![fleet(200.0, &[(203, 1), (204, 5)])],
    };
    let p = prep(&b);
    let sc = group(&p, Side::Attacker, 202);
    assert_eq!(sc.damage, 17.0);
    assert_eq!(sc.shield, 30.0);
    assert_eq!(sc.hull, 1280.0);
    let o = simulate(&p, 1);
    let r1 = o.round_stats[0];
    assert_eq!(r1.attacker.strength, 17.0);
    assert_eq!(r1.attacker.hits, 1);
    // 1 large cargo (15) + 5 light fighters (150 each): 765.
    assert_eq!(r1.defender.strength, 765.0);
    assert_eq!(r1.defender.hits, 6);
    // The small cargo's whole shield (30) absorbs part of the 765.
    assert_eq!(r1.attacker.absorbed, 30.0);
    assert_eq!(r1.defender.absorbed, 17.0);
}

#[test]
fn unknown_unit_is_an_error() {
    let b = battle(fleet(0.0, &[(999, 1)]), fleet(0.0, &[(401, 1)]));
    assert!(Prepared::new(&b, &Rules::default()).is_err());
}

#[test]
fn empty_defender_means_no_rounds() {
    let b = battle(fleet(0.0, &[(202, 10)]), fleet(0.0, &[]));
    let o = simulate(&prep(&b), 7);
    assert_eq!(o.winner, Winner::Attacker);
    assert_eq!(o.rounds, 0);
    assert!(o.round_stats.is_empty());
}

#[test]
fn shots_below_one_percent_of_shield_bounce() {
    // Section 3.4: a light fighter (50) against a large shield dome (shield 10000): 50 < 100.
    let b = battle(fleet(0.0, &[(204, 500)]), fleet(0.0, &[(408, 1)]));
    let o = simulate(&prep(&b), 3);
    assert_eq!(o.winner, Winner::Draw);
    assert_eq!(o.rounds, 6);
    assert_eq!(o.killed.iter().sum::<u64>(), 0);
    // Bounced shots count as absorbed.
    assert_eq!(o.round_stats[0].defender.absorbed, 500.0 * 50.0);
}

#[test]
fn shields_regenerate_and_hull_does_not() {
    // Section 3.2. Two light fighters (50 each) against one small shield dome (shield 2000,
    // hull 2000): every round the shield absorbs everything, so the dome never takes damage.
    let b = battle(fleet(0.0, &[(204, 30)]), fleet(0.0, &[(407, 1)]));
    let o = simulate(&prep(&b), 5);
    assert_eq!(o.rounds, 6);
    assert_eq!(o.killed.iter().sum::<u64>(), 0);
    for r in &o.round_stats {
        assert_eq!(r.defender.absorbed, 1500.0);
    }
}

#[test]
fn every_unit_fires_once_without_rapid_fire() {
    let b = battle(fleet(0.0, &[(204, 300)]), fleet(0.0, &[(204, 200)]));
    let o = simulate(&prep(&b), 11);
    assert_eq!(o.round_stats[0].attacker.hits, 300);
    assert_eq!(o.round_stats[0].defender.hits, 200);
    assert_eq!(o.round_stats[0].attacker.strength, 300.0 * 50.0);
}

#[test]
fn units_destroyed_in_a_round_still_fire_that_round() {
    // Section 3.3: one battleship one-shots a rocket launcher, which still fires back.
    let b = battle(fleet(0.0, &[(207, 1)]), fleet(0.0, &[(401, 1)]));
    let o = simulate(&prep(&b), 2);
    assert_eq!(o.rounds, 1);
    assert_eq!(o.winner, Winner::Attacker);
    assert_eq!(o.round_stats[0].defender.hits, 1);
    assert_eq!(o.round_stats[0].attacker.absorbed, 80.0);
}

#[test]
fn rapid_fire_averages_n_shots() {
    // Section 3.6: cruiser vs rocket launcher has RF 10, so a cruiser fires 10 shots on
    // average while targets are alive. Launchers at +1000% armour survive the round.
    let b = Battle {
        attackers: vec![fleet(0.0, &[(206, 2000)])],
        defenders: vec![Fleet::new(Tech::new(0.0, 0.0, 1000.0), &[(401, 100_000)])],
    };
    let o = simulate(&prep(&b), 99);
    let hits = o.round_stats[0].attacker.hits as f64;
    assert!((19_000.0..21_000.0).contains(&hits), "{hits}");
}

#[test]
fn rapid_fire_stops_once_every_enemy_is_dead() {
    // Section 3.6: 50 cruisers (RF 10 vs rocket launchers) wipe out 3 launchers at once;
    // after that, each remaining cruiser fires exactly one shot.
    let b = battle(fleet(0.0, &[(206, 50)]), fleet(0.0, &[(401, 3)]));
    let p = prep(&b);
    let mut sim = Simulator::new();
    for seed in 0..50 {
        let o = sim.run(&p, &mut Rng::new(seed));
        let hits = o.round_stats[0].attacker.hits;
        assert!((50..=62).contains(&hits), "{hits}");
    }
    let without = Rules {
        rapidfire_needs_living_target: false,
        ..Rules::default()
    };
    let p2 = Prepared::new(&b, &without).unwrap();
    let o = simulate(&p2, 1);
    assert!(o.round_stats[0].attacker.hits > 300);
}

#[test]
fn explosion_probability_is_one_minus_hull_share() {
    // Section 3.5. A heavy laser (250 damage) hits a light fighter of hull 400 and shield 0
    // (shield tech -100%): hull drops to 150 (37.5%), so it explodes with probability 62.5%.
    let b = Battle {
        attackers: vec![fleet(0.0, &[(403, 1)])],
        defenders: vec![Fleet::new(Tech::new(0.0, -100.0, 0.0), &[(204, 1)])],
    };
    let p = prep(&b);
    let mut sim = Simulator::new();
    let n = 20_000;
    let mut died = 0;
    for seed in 0..n {
        let o = sim.run(&p, &mut Rng::new(seed));
        if o.round_stats[0].attacker.hits == 1 && o.killed[1] == 1 && o.rounds == 1 {
            died += 1;
        }
    }
    let share = died as f64 / n as f64;
    assert!((0.60..0.65).contains(&share), "{share}");
}

#[test]
fn explosion_check_variants_differ_on_absorbed_hits() {
    // A battleship (hull 6000, shield 200) takes 900 hull damage per round from a gauss
    // cannon. Light fighters (50) never get past its regenerated shield, but under EveryHit
    // each of their hits rolls for an explosion once the hull is below 70%.
    let b = battle(fleet(0.0, &[(204, 3), (404, 1)]), fleet(0.0, &[(207, 1)]));
    let share_killed = |check| {
        let rules = Rules {
            explosion: check,
            ..Rules::default()
        };
        let p = Prepared::new(&b, &rules).unwrap();
        let outcomes = mc::run_serial(&p, 4000, 5);
        let bs = p
            .groups()
            .iter()
            .position(|g| g.side == Side::Defender)
            .unwrap();
        outcomes.iter().filter(|o| o.killed[bs] == 1).count() as f64 / 4000.0
    };
    let every = share_killed(ExplosionCheck::EveryHit);
    let hull_only = share_killed(ExplosionCheck::HullDamageOnly);
    assert!(every > hull_only + 0.05, "{every} vs {hull_only}");
}

#[test]
fn shield_step_variant_loses_whole_percent_steps() {
    // Section 3.4: a heavy laser at +210% has shield 310, so 1% is 3.1. 100 small cargos
    // (damage 5) hit it once each in round 1. Exact depletion: 62 hits drain the shield
    // (310 absorbed) and the other 38 reach the hull. Stepped: each hit takes one 3.1 step
    // but counts 5 as absorbed; the 100th hit meets 3.1 of shield, so 498.1 is absorbed.
    let b = Battle {
        attackers: vec![fleet(0.0, &[(202, 100)])],
        defenders: vec![fleet(210.0, &[(403, 1)])],
    };
    for (step, absorbed) in [(false, 310.0), (true, 498.1)] {
        let rules = Rules {
            shield_step: step,
            ..Rules::default()
        };
        let p = Prepared::new(&b, &rules).unwrap();
        let o = simulate(&p, 1);
        let got = o.round_stats[0].defender.absorbed;
        assert!((got - absorbed).abs() < 1e-6, "step {step}: {got}");
        assert_eq!(o.round_stats[0].attacker.strength, 500.0);
    }
}

#[test]
fn instant_calculation_for_overwhelming_strength() {
    // Section 3.8: 2000 battleships against one probe is decided without rounds.
    let b = battle(fleet(0.0, &[(207, 2000)]), fleet(0.0, &[(210, 1)]));
    let p = prep(&b);
    assert_eq!(p.instant(), Some(Winner::Attacker));
    let o = simulate(&p, 1);
    assert!(o.instant);
    assert_eq!(o.rounds, 1);
    assert_eq!(o.winner, Winner::Attacker);
    assert_eq!(o.lost_value(&p, Side::Attacker), 0.0);
    assert_eq!(o.lost_value(&p, Side::Defender), 1000.0);
    // 1000 battleships fire 6000 shots in six rounds, under the shot margin of 10^4 per
    // weak unit, so the battle is simulated (and still won).
    let b = battle(fleet(0.0, &[(207, 1000)]), fleet(0.0, &[(210, 1)]));
    assert_eq!(prep(&b).instant(), None);
}

#[test]
fn no_instant_win_without_the_shot_margin() {
    // Section 3.8: 100 plasma turrets out-gun 600 probes 10^4 to 1 and can fire 600 shots in
    // six rounds, one per probe. But targets are random, so some probes are never hit: the
    // simulation gives a draw in every run.
    for (probes, def) in [(600, (406, 100)), (60, (404, 10))] {
        let b = battle(fleet(100.0, &[(210, probes)]), fleet(100.0, &[def]));
        let p = prep(&b);
        assert_eq!(p.instant(), None, "{probes} probes vs {def:?}");
        let rules = Rules {
            instant_ratio: None,
            ..Rules::default()
        };
        let p = Prepared::new(&b, &rules).unwrap();
        let s = Summary::new(&p, &mc::run(&p, 200, 1));
        assert_eq!(s.draws, 1.0, "{probes} probes vs {def:?}");
    }
    // A stock dome against battleships: 1667 × 6 shots clear 10^4 × 1, 1666 × 6 don't.
    let b = battle(fleet(0.0, &[(207, 1667)]), fleet(0.0, &[(408, 1)]));
    assert_eq!(prep(&b).instant(), Some(Winner::Attacker));
    let b = battle(fleet(0.0, &[(207, 1666)]), fleet(0.0, &[(408, 1)]));
    assert_eq!(prep(&b).instant(), None);
}

#[test]
fn deterministic_and_thread_independent() {
    let b = battle(
        fleet(100.0, &[(204, 500), (206, 100), (207, 20)]),
        fleet(100.0, &[(401, 400), (402, 200), (404, 10)]),
    );
    let p = prep(&b);
    assert_eq!(simulate(&p, 42), simulate(&p, 42));
    let serial: Vec<Outcome> = mc::run_serial(&p, 64, 9);
    let par: Vec<Outcome> = mc::run(&p, 64, 9);
    assert_eq!(serial, par);
}

#[test]
fn draw_after_six_rounds() {
    let b = battle(fleet(0.0, &[(408, 1)]), fleet(0.0, &[(408, 1)]));
    let s = Summary::new(&prep(&b), &mc::run_serial(&prep(&b), 10, 1));
    assert_eq!(s.draws, 1.0);
    assert_eq!(s.rounds[6], 1.0);
}

#[test]
fn defense_rebuild() {
    // Section 4: under 10 losses each unit is rebuilt with 70%; above, 60-80% of the losses.
    let b = battle(
        fleet(500.0, &[(207, 2000)]),
        fleet(0.0, &[(401, 1000), (402, 5)]),
    );
    let p = prep(&b);
    let outcomes = mc::run_serial(&p, 200, 3);
    let rl = p
        .groups()
        .iter()
        .position(|g| g.unit == 401 && g.side == Side::Defender)
        .unwrap();
    let ll = p
        .groups()
        .iter()
        .position(|g| g.unit == 402 && g.side == Side::Defender)
        .unwrap();
    let mut ll_total = 0;
    for o in &outcomes {
        assert_eq!(o.killed[rl], 1000);
        assert!((600..=800).contains(&o.repaired[rl]), "{}", o.repaired[rl]);
        assert!(o.repaired[ll] <= 5);
        ll_total += o.repaired[ll];
        // Ships are never rebuilt.
        assert_eq!(o.repaired[0], 0);
    }
    let ll_share = ll_total as f64 / (5.0 * outcomes.len() as f64);
    assert!((0.6..0.8).contains(&ll_share), "{ll_share}");
}

#[test]
fn debris_and_moon_chance() {
    // 30% of destroyed ships' metal and crystal; 1% moon chance per 100k debris, capped.
    let b = battle(fleet(0.0, &[(207, 1000)]), fleet(0.0, &[(202, 100)]));
    let p = prep(&b);
    let o = simulate(&p, 1);
    assert_eq!(o.debris(&p), [60_000.0, 60_000.0, 0.0]);
    assert_eq!(o.moon_chance(&p), 1);
}

#[test]
fn debris_is_exact_at_moon_chance_boundaries() {
    // Section 4: 235 light fighters (3000 + 1000) and a battleship (45,000 + 15,000) cost
    // exactly 1,000,000; at 70% that is 700,000 debris and a 7% moon chance. Applying 0.7
    // per group in floating point sums to 699,999.9999999999 and a 6% chance.
    let b = battle(
        fleet(0.0, &[(214, 10)]),
        fleet(0.0, &[(204, 235), (207, 1)]),
    );
    let rules = Rules {
        universe: Universe {
            debris_ships: 0.7,
            moon_cap_pct: 22,
            ..Universe::default()
        },
        instant_ratio: None,
        ..Rules::default()
    };
    let p = Prepared::new(&b, &rules).unwrap();
    let o = Outcome {
        winner: Winner::Attacker,
        rounds: 1,
        instant: false,
        killed: vec![0, 235, 1],
        repaired: vec![0; 3],
        round_stats: Vec::new(),
        round_killed: Vec::new(),
    };
    assert_eq!(o.debris(&p), [525_000.0, 175_000.0, 0.0]);
    assert_eq!(o.moon_chance(&p), 7);
    // Every whole-percent share, including those whose `share * 100` isn't whole in floating
    // point (0.07, 0.29, 0.57...), gives exactly pct / 100 of the 1,000,000.
    for pct in 1..=100u32 {
        let rules = Rules {
            universe: Universe {
                debris_ships: pct as f64 / 100.0,
                ..rules.universe.clone()
            },
            ..rules.clone()
        };
        let p = Prepared::new(&b, &rules).unwrap();
        let total: f64 = o.debris(&p).iter().sum();
        assert_eq!(total, (pct * 10_000) as f64, "{pct}%");
    }
}

#[test]
fn tech_scaling_is_exact_at_whole_numbers() {
    // Section 2: 50 × (1 + 130/100) is 114.99999999999999 in floating point; the engine
    // must fire 115. Same boundary for shield (10 × 230 / 100 = 23) and hull
    // (4000 × 230 / 1000 = 920).
    let b = battle(fleet(130.0, &[(204, 1)]), fleet(0.0, &[(401, 1)]));
    let p = prep(&b);
    let lf = group(&p, Side::Attacker, 204);
    assert_eq!(lf.damage, 115.0);
    assert_eq!(lf.shield, 23.0);
    assert_eq!(lf.hull, 920.0);
    // Every whole-percent bonus up to +1000% on every base stat stays exact.
    for pct in 0..=1000 {
        let b = battle(
            fleet(pct as f64, &[(202, 1), (204, 1), (207, 1), (214, 1)]),
            fleet(0.0, &[(401, 1)]),
        );
        let p = prep(&b);
        for g in p.attacker_groups() {
            let s = ogame_battle_simulator::data::unit(g.unit).unwrap();
            let exact = |base: f64, div: u64| ((base as u64) * (100 + pct)) / div;
            assert_eq!(
                g.damage as u64,
                exact(s.weapon, 100),
                "weapon {} +{pct}%",
                g.unit
            );
            assert_eq!(
                g.shield as u64,
                exact(s.shield, 100),
                "shield {} +{pct}%",
                g.unit
            );
            assert_eq!(
                g.hull as u64,
                exact(s.structural_integrity, 1000),
                "hull {} +{pct}%",
                g.unit
            );
        }
    }
}

#[test]
fn missiles_are_ignored_but_unknown_ids_are_not() {
    let plain = battle(fleet(0.0, &[(204, 5)]), fleet(0.0, &[(401, 3)]));
    let with_missiles = battle(
        fleet(0.0, &[(204, 5)]),
        fleet(0.0, &[(401, 3), (502, 10), (503, 2)]),
    );
    let (a, b) = (prep(&plain), prep(&with_missiles));
    assert_eq!(a.groups(), b.groups());
    assert_eq!(simulate(&a, 9), simulate(&b, 9));
    let typo = battle(fleet(0.0, &[(204, 5)]), fleet(0.0, &[(401, 3), (504, 1)]));
    assert!(Prepared::new(&typo, &Rules::default()).is_err());
}

#[test]
fn oversized_counts_are_an_error_not_a_wrap() {
    let b = battle(
        fleet(0.0, &[(204, u64::MAX), (204, 1)]),
        fleet(0.0, &[(401, 1)]),
    );
    assert!(Prepared::new(&b, &Rules::default()).is_err());
    let b = battle(
        fleet(0.0, &[(204, u64::MAX), (202, 1)]),
        fleet(0.0, &[(401, 1)]),
    );
    assert!(Prepared::new(&b, &Rules::default()).is_err());
}

#[test]
fn invalid_inputs_are_errors_not_panics() {
    let ok = battle(fleet(0.0, &[(204, 5)]), fleet(0.0, &[(401, 3)]));
    let float_stats = Rules {
        integer_stats: false,
        ..Rules::default()
    };
    // Armour at -100% leaves no hull: with float stats the unit would start "alive" with hull
    // 0 and break the unit array at the first compaction.
    for (tech, rules) in [
        (Tech::new(0.0, 0.0, -100.0), &float_stats),
        (Tech::new(0.0, -150.0, 0.0), &Rules::default()),
        (Tech::new(f64::NAN, 0.0, 0.0), &Rules::default()),
        (Tech::new(0.0, 0.0, f64::INFINITY), &Rules::default()),
        // Finite, but the scaled stat overflows to infinity (and a shield table of inf × 0
        // would hold NaN).
        (Tech::new(1e308, 0.0, 0.0), &Rules::default()),
        (Tech::new(0.0, 1e308, 0.0), &Rules::default()),
        (Tech::new(0.0, 0.0, 1e308), &float_stats),
    ] {
        let b = battle(Fleet::new(tech, &[(204, 5)]), fleet(0.0, &[(401, 3)]));
        assert!(Prepared::new(&b, rules).is_err(), "{tech:?}");
    }
    // -100% weapons or shields is a valid way to zero a stat.
    let b = battle(
        Fleet::new(Tech::new(-100.0, -100.0, 0.0), &[(204, 5)]),
        fleet(0.0, &[(401, 3)]),
    );
    assert!(Prepared::new(&b, &Rules::default()).is_ok());
    let bad_rules = [
        Rules {
            instant_ratio: Some(0.0),
            ..Rules::default()
        },
        Rules {
            instant_ratio: Some(f64::NAN),
            ..Rules::default()
        },
        Rules {
            explode_below: 1.5,
            ..Rules::default()
        },
        Rules {
            universe: Universe {
                repair_pct: 120,
                ..Universe::default()
            },
            ..Rules::default()
        },
        // A NaN share slips past `share <= 0.0` and makes the debris NaN.
        Rules {
            universe: Universe {
                debris_ships: f64::NAN,
                ..Universe::default()
            },
            ..Rules::default()
        },
        Rules {
            universe: Universe {
                debris_defense: -0.5,
                ..Universe::default()
            },
            ..Rules::default()
        },
        Rules {
            universe: Universe {
                debris_ships: 1.5,
                ..Universe::default()
            },
            ..Rules::default()
        },
        // Zero debris per point would give the full moon chance for one light fighter.
        Rules {
            universe: Universe {
                moon_debris_per_pct: 0.0,
                ..Universe::default()
            },
            ..Rules::default()
        },
        Rules {
            universe: Universe {
                moon_debris_per_pct: f64::INFINITY,
                ..Universe::default()
            },
            ..Rules::default()
        },
    ];
    for r in &bad_rules {
        assert!(Prepared::new(&ok, r).is_err(), "{r:?}");
    }
    let big = Fleet::new(Tech::default(), &[(204, u64::MAX), (205, 1)]);
    assert_eq!(big.unit_count(), u64::MAX);
}

#[test]
fn no_instant_win_when_no_shot_can_reach_the_hull() {
    // Section 3.8: 10 stock battleships deal 10 × 1000 = 10,000 per round, exactly a stock
    // large shield dome's shield, so the dome never loses hull. The ratio (10,000 : 1) would
    // allow instant calculation, but its "weaker side loses everything" is impossible.
    let b = battle(fleet(0.0, &[(207, 10)]), fleet(0.0, &[(408, 1)]));
    let p = prep(&b);
    assert_eq!(p.instant(), None);
    let o = simulate(&p, 1);
    assert_eq!((o.winner, o.rounds), (Winner::Draw, 6));
    // Enough battleships to clear the shot margin break through, and the shortcut applies.
    let b = battle(fleet(0.0, &[(207, 2000)]), fleet(0.0, &[(408, 1)]));
    assert_eq!(prep(&b).instant(), Some(Winner::Attacker));
}

#[test]
fn no_instant_win_when_six_rounds_cannot_reach_explosion_range() {
    // Section 3.8: 10 battleships and a heavy fighter put 10,150 per round on a stock large
    // shield dome (shield 10,000, hull 10,000): 150 reaches the hull each round, 900 in six
    // rounds, and the dome never drops below 70%, so it can't be destroyed.
    let b = battle(fleet(0.0, &[(207, 10), (205, 1)]), fleet(0.0, &[(408, 1)]));
    let p = prep(&b);
    assert_eq!(p.instant(), None);
    let o = simulate(&p, 1);
    assert_eq!((o.winner, o.rounds), (Winner::Draw, 6));
    // 11 battleships put 1000 a round on the hull, so the dome can die, but 66 shots are far
    // below the shot margin: the battle is simulated, not instant.
    let b = battle(fleet(0.0, &[(207, 11)]), fleet(0.0, &[(408, 1)]));
    assert_eq!(prep(&b).instant(), None);
}

#[test]
fn no_instant_win_when_too_few_shooters_can_hurt_a_type() {
    // 10 deathstars and 1000 colony ships against 100 large shield domes: the colony ships'
    // 50 damage bounces off the domes (1% of 10,000 is 100), so only the deathstars' 60 shots
    // in six rounds can land, and at least 40 domes survive.
    let b = battle(
        fleet(0.0, &[(214, 10), (208, 1000)]),
        fleet(0.0, &[(408, 100)]),
    );
    let p = prep(&b);
    assert_eq!(p.instant(), None);
    let o = simulate(&p, 1);
    assert_ne!(o.winner, Winner::Attacker);
}

#[test]
fn instant_guard_uses_rapid_fire_overrides() {
    // 2000 battleships against one light fighter is instant: 50 damage × 6 rounds can't push
    // a battleship (hull 6000) below 70%. With a rapid fire of 10 against battleships it
    // could (50 × 10 × 6 = 3000 > 1800), so the shortcut must be declined.
    let b = battle(fleet(0.0, &[(207, 2000)]), fleet(0.0, &[(204, 1)]));
    assert_eq!(prep(&b).instant(), Some(Winner::Attacker));
    let rules = Rules {
        rapidfire_overrides: vec![(204, 207, 10)],
        ..Rules::default()
    };
    assert_eq!(Prepared::new(&b, &rules).unwrap().instant(), None);
}

#[test]
fn reused_and_traced_simulators_agree_with_fresh_ones() {
    // Scratch reuse (and skipping the last round's compaction) must not leak state between
    // runs, and tracing must not change the RNG stream.
    let b = battle(
        fleet(100.0, &[(204, 300), (206, 40), (207, 10)]),
        fleet(100.0, &[(401, 200), (402, 100), (404, 20), (210, 50)]),
    );
    let p = prep(&b);
    let mut reused = Simulator::new();
    let mut traced = Simulator::traced();
    for seed in 0..50 {
        let fresh = simulate(&p, seed);
        assert_eq!(reused.run(&p, &mut Rng::new(seed)), fresh);
        let t = traced.run(&p, &mut Rng::new(seed));
        let n = p.groups().len();
        assert_eq!(t.round_killed.len(), t.round_stats.len() * n);
        let total: Vec<u64> = (0..n)
            .map(|g| t.round_killed.iter().skip(g).step_by(n).sum())
            .collect();
        assert_eq!(total, fresh.killed);
        assert_eq!(
            Outcome {
                round_killed: Vec::new(),
                ..t
            },
            fresh
        );
    }
}
