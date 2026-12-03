//! Invariants of the engine, checked on random battles over the whole rule space, and the
//! counterexamples to invariants one might assume but that don't hold.
//!
//! These come from the stage 5 mission on the `gemini-xhigh` branch (docs/PERF.md, stage 5c
//! lists each invariant with its status). They complement `tests/properties.rs`, whose
//! battles are small: a third of the battles here have up to 700 units per type, the rules
//! vary `max_rounds` and `explode_below` too, and fleets fight in ACS.

use ogame_battle_simulator::data;
use ogame_battle_simulator::engine::{rebuilt, Error};
use ogame_battle_simulator::mc::{self, Dist};
use ogame_battle_simulator::rng::chance_threshold;
use ogame_battle_simulator::{
    simulate, Battle, BounceRule, ExplosionCheck, Fleet, Prepared, Rng, Rules, Side, Simulator,
    Tech, Universe, Winner,
};

fn rand_fleet(rng: &mut Rng, max_types: usize, max_count: u64, allow_def: bool) -> Fleet {
    let n_types = rng.below(max_types as u64 + 1) as usize;
    let tech = Tech::new(
        (rng.below(300) as f64) - 50.0,
        (rng.below(300) as f64) - 50.0,
        (rng.below(300) as f64) - 50.0,
    );
    let pool: Vec<u16> = data::UNITS
        .iter()
        .filter(|u| allow_def || !u.is_defense())
        .map(|u| u.id)
        .collect();
    let mut units = Vec::with_capacity(n_types);
    for _ in 0..n_types {
        let id = pool[rng.below(pool.len() as u64) as usize];
        let count = 1 + rng.below(max_count);
        units.push((id, count));
    }
    Fleet::new(tech, &units)
}

fn rand_rules(rng: &mut Rng) -> Rules {
    Rules {
        max_rounds: 1 + rng.below(6) as u8,
        bounce: if rng.below(2) == 0 {
            BounceRule::MaxShield
        } else {
            BounceRule::CurrentShield
        },
        explosion: if rng.below(2) == 0 {
            ExplosionCheck::EveryHit
        } else {
            ExplosionCheck::HullDamageOnly
        },
        // The ends are valid and are where a batched engine is easiest to get wrong.
        explode_below: match rng.below(8) {
            0 => 0.0,
            1 => 1.0,
            _ => 0.3 + rng.next_f64() * 0.6,
        },
        integer_stats: rng.below(2) == 0,
        shield_step: rng.below(2) == 0,
        rapidfire_needs_living_target: rng.below(2) == 0,
        instant_ratio: if rng.below(3) == 0 {
            None
        } else {
            Some(10_000.0)
        },
        rapidfire_overrides: vec![],
        universe: Universe {
            debris_ships: (rng.below(9) as f64) / 10.0,
            debris_defense: (rng.below(5) as f64) / 10.0,
            debris_deuterium: rng.below(2) == 0,
            moon_cap_pct: 20 + rng.below(10) as u32,
            repair_pct: (rng.below(101)) as u32,
            repair_spread_pct: (rng.below(21)) as u32,
            repair_per_unit_below: 5 + rng.below(15),
            ..Universe::default()
        },
    }
}

#[test]
fn empty_sides_fight_no_round_and_instant_battles_one() {
    let mut rng = Rng::new(1002);
    for _ in 0..100 {
        let f = rand_fleet(&mut rng, 4, 500, true);
        let empty = Fleet::default();
        for (a, d, exp_w) in [
            (
                vec![f.clone()],
                vec![empty.clone()],
                if f.unit_count() > 0 {
                    Winner::Attacker
                } else {
                    Winner::Draw
                },
            ),
            (
                vec![empty.clone()],
                vec![f.clone()],
                if f.unit_count() > 0 {
                    Winner::Defender
                } else {
                    Winner::Draw
                },
            ),
            (vec![empty.clone()], vec![empty.clone()], Winner::Draw),
        ] {
            let prep = Prepared::new(
                &Battle {
                    attackers: a,
                    defenders: d,
                },
                &Rules::default(),
            )
            .unwrap();
            let o = simulate(&prep, rng.next_u64());
            assert_eq!(o.winner, exp_w);
            assert_eq!(o.rounds, 0);
            assert!(!o.instant);
            assert!(o.round_stats.is_empty());
        }
        // An overwhelming battle: thousands of deathstars against one probe.
        let n_ds = 2_000 + rng.below(5_000);
        let b = Battle {
            attackers: vec![Fleet::new(Tech::default(), &[(214, n_ds)])],
            defenders: vec![Fleet::new(Tech::default(), &[(210, 1)])],
        };
        let prep = Prepared::new(&b, &Rules::default()).unwrap();
        let o = simulate(&prep, rng.next_u64());
        assert_eq!((o.winner, o.rounds, o.instant), (Winner::Attacker, 1, true));
        assert_eq!(o.killed, vec![0, 1]);
    }
}

#[test]
fn rapid_fire_stops_at_the_wipe_for_any_fleet_size() {
    let mut rng = Rng::new(1003);
    // From a handful of shooters to thousands: every way the volley sampler counts chains.
    for &n_ds in &[5u64, 50, 500, 1500, 5000] {
        let b = Battle {
            attackers: vec![Fleet::new(Tech::default(), &[(214, n_ds)])],
            defenders: vec![Fleet::new(Tech::default(), &[(210, 1)])],
        };
        let rules = Rules {
            instant_ratio: None,
            rapidfire_needs_living_target: true,
            ..Rules::default()
        };
        let prep = Prepared::new(&b, &rules).unwrap();
        for _ in 0..20 {
            let o = simulate(&prep, rng.next_u64());
            assert_eq!(o.round_stats[0].attacker.hits, n_ds, "n_ds={n_ds}");
            assert_eq!(o.killed, vec![0, 1]);
        }
    }
}

#[test]
fn data_tables_are_well_formed() {
    assert_eq!(data::rapidfire(217, 210), 5);
    assert!(data::UNITS.windows(2).all(|w| w[0].id < w[1].id));
    for u in &data::UNITS {
        assert_eq!(
            u.structural_integrity,
            u.metal + u.crystal,
            "SI != M+C for {}",
            u.id
        );
        assert!(u.structural_integrity > 0.0);
        assert!(u.shield >= 0.0 && u.weapon >= 0.0);
    }
    assert!(data::RAPIDFIRE
        .windows(2)
        .all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)));
    for &(s, t, n) in &data::RAPIDFIRE {
        assert!(data::unit(s).is_some() && data::unit(t).is_some());
        assert!(n >= 2);
        assert_eq!(data::rapidfire(s, t), n);
    }
}

#[test]
fn rebuild_follows_both_regimes_and_only_for_defender_defenses() {
    let mut rng = Rng::new(1006);
    for _ in 0..500 {
        let pct = rng.below(101) as u32;
        let spread = rng.below(31) as u32;
        let below = 2 + rng.below(20);
        let u = Universe {
            repair_pct: pct,
            repair_spread_pct: spread,
            repair_per_unit_below: below,
            ..Universe::default()
        };
        let lost = rng.below(5_000);
        let r = rebuilt(lost, &u, &mut rng);
        assert!(r <= lost);
        if lost == 0 || pct == 0 {
            assert_eq!(r, 0);
        } else if lost >= below {
            let lo = pct.saturating_sub(spread);
            let hi = (pct + spread).min(100);
            let on_grid =
                (lo..=hi).any(|p| ((lost as f64 * p as f64 / 100.0).round() as u64).min(lost) == r);
            assert!(on_grid, "lost={lost} r={r} lo={lo} hi={hi}");
        }
    }
    // Attacker defenses & defender ships NEVER rebuild
    let b = Battle {
        attackers: vec![Fleet::new(Tech::default(), &[(401, 50), (204, 50)])],
        defenders: vec![Fleet::new(Tech::default(), &[(204, 50), (401, 50)])],
    };
    let prep = Prepared::new(&b, &Rules::default()).unwrap();
    for seed in 1..=50 {
        let o = simulate(&prep, seed);
        assert_eq!(o.repaired[0], 0); // attacker RL
        assert_eq!(o.repaired[1], 0); // attacker LF
        assert_eq!(o.repaired[2], 0); // defender LF
        assert!(o.repaired[3] <= o.killed[3]);
    }
}

#[test]
fn outcome_invariants_hold_on_500_random_battles() {
    let mut rng = Rng::new(4000);
    for trial in 0..500 {
        let large = trial % 3 == 0;
        let max_c = if large { 700 } else { 90 };
        let na_f = 1 + rng.below(2) as usize;
        let nd_f = 1 + rng.below(2) as usize;
        let b = Battle {
            attackers: (0..na_f)
                .map(|_| rand_fleet(&mut rng, 3, max_c, false))
                .collect(),
            defenders: (0..nd_f)
                .map(|_| rand_fleet(&mut rng, 3, max_c, true))
                .collect(),
        };
        let rules = rand_rules(&mut rng);
        let prep = Prepared::new(&b, &rules).unwrap();
        let seed = rng.next_u64();

        // I1 & I2: Determinism + thread independence (checked on first 30 trials)
        let mut sim = Simulator::traced();
        let o = sim.run(&prep, &mut Rng::new(seed));
        assert_eq!(o, Simulator::traced().run(&prep, &mut Rng::new(seed)));
        if trial < 30 {
            assert_eq!(mc::run_serial(&prep, 8, seed), mc::run(&prep, 8, seed));
        }

        // I3 & I9: Unit conservation and defense rebuild bounds
        let ng = prep.groups().len();
        assert_eq!(o.killed.len(), ng);
        assert_eq!(o.repaired.len(), ng);
        let (mut att_surv, mut def_surv) = (0u64, 0u64);
        for (i, g) in prep.groups().iter().enumerate() {
            assert!(o.killed[i] <= g.count);
            assert!(o.repaired[i] <= o.killed[i]);
            if g.side == Side::Attacker || !g.is_defense {
                assert_eq!(o.repaired[i], 0);
            }
            let surv = g.count - o.killed[i];
            if g.side == Side::Attacker {
                att_surv += surv;
            } else {
                def_surv += surv;
            }
        }

        // I5: Winner-survivor biconditional
        let exp_w = match (att_surv > 0, def_surv > 0) {
            (true, false) => Winner::Attacker,
            (false, true) => Winner::Defender,
            _ => Winner::Draw,
        };
        assert_eq!(o.winner, exp_w);

        // I6: Round bounds
        assert!(o.rounds <= rules.max_rounds);
        let (na, nd) = (
            prep.total_units(Side::Attacker),
            prep.total_units(Side::Defender),
        );
        if na == 0 || nd == 0 {
            assert_eq!(o.rounds, 0);
        } else if o.instant {
            assert_eq!(o.rounds, 1);
            assert!(o.round_stats.is_empty());
        } else {
            // I4, I7, I8: Trace conservation, shot/strength bounds, absorption conservation
            assert_eq!(o.round_stats.len(), o.rounds as usize);
            assert_eq!(o.round_killed.len(), o.rounds as usize * ng);
            let mut cur_alive: Vec<u64> = prep.groups().iter().map(|g| g.count).collect();
            for (r, rs) in o.round_stats.iter().enumerate() {
                let row = &o.round_killed[r * ng..(r + 1) * ng];
                let att_al: u64 = prep
                    .groups()
                    .iter()
                    .zip(&cur_alive)
                    .filter(|(g, _)| g.side == Side::Attacker)
                    .map(|(_, &a)| a)
                    .sum();
                let def_al: u64 = prep
                    .groups()
                    .iter()
                    .zip(&cur_alive)
                    .filter(|(g, _)| g.side == Side::Defender)
                    .map(|(_, &a)| a)
                    .sum();
                assert!(rs.attacker.hits >= att_al);
                assert!(rs.defender.hits >= def_al);
                assert!(
                    rs.defender.absorbed >= 0.0
                        && rs.defender.absorbed <= rs.attacker.strength + 1e-6
                );
                assert!(
                    rs.attacker.absorbed >= 0.0
                        && rs.attacker.absorbed <= rs.defender.strength + 1e-6
                );
                for i in 0..ng {
                    assert!(row[i] <= cur_alive[i]);
                    cur_alive[i] -= row[i];
                }
            }
            for i in 0..ng {
                assert_eq!(prep.groups()[i].count - cur_alive[i], o.killed[i]);
            }
        }

        // I10: Debris & moon bounds
        let deb = o.debris(&prep);
        for d in deb {
            assert!(d.is_finite() && d >= 0.0);
        }
        if !rules.universe.debris_deuterium {
            assert_eq!(deb[2], 0.0);
        }
        assert!(o.moon_chance(&prep) <= rules.universe.moon_cap_pct);
    }

    // I11: Attacker / Defender symmetry (ships only)
    let f1 = Fleet::new(
        Tech::new(120.0, 110.0, 100.0),
        &[(204, 800), (206, 200), (207, 100)],
    );
    let f2 = Fleet::new(
        Tech::new(100.0, 120.0, 110.0),
        &[(204, 600), (206, 250), (215, 80)],
    );
    let p_ab = Prepared::new(
        &Battle {
            attackers: vec![f1.clone()],
            defenders: vec![f2.clone()],
        },
        &Rules::default(),
    )
    .unwrap();
    let p_ba = Prepared::new(
        &Battle {
            attackers: vec![f2],
            defenders: vec![f1],
        },
        &Rules::default(),
    )
    .unwrap();
    let s_ab = mc::Summary::new(&p_ab, &mc::run(&p_ab, 1500, 77));
    let s_ba = mc::Summary::new(&p_ba, &mc::run(&p_ba, 1500, 88));
    assert!((s_ab.attacker_wins - s_ba.defender_wins).abs() < 0.05);
    assert!((s_ab.defender_wins - s_ba.attacker_wins).abs() < 0.05);
}

/// Each block pins a behaviour that contradicts an invariant one might assume. None is a
/// crash; they are edges of open rule variants, of the instant-calculation guard away from its
/// default ratio, or of helpers. A failure here means a gap was closed: update the table in
/// docs/PERF.md (stage 5c) along with this test.
#[test]
fn known_counterexamples_still_hold() {
    // CE1: armour = -100% accepted (hull clamped to 1.0) when integer_stats=true, rejected when false
    let b_arm = Battle {
        attackers: vec![Fleet::new(Tech::new(0.0, 0.0, -100.0), &[(204, 1)])],
        defenders: vec![],
    };
    let ok_int = Prepared::new(
        &b_arm,
        &Rules {
            integer_stats: true,
            ..Rules::default()
        },
    )
    .unwrap();
    assert_eq!(ok_int.groups()[0].hull, 1.0);
    assert!(matches!(
        Prepared::new(
            &b_arm,
            &Rules {
                integer_stats: false,
                ..Rules::default()
            }
        ),
        Err(Error::InvalidInput(_))
    ));

    // CE2 (fixed in stage 5c): universe settings were unchecked. A NaN debris share gave NaN
    // debris, and zero debris per moon point gave the full moon chance for one light fighter.
    let b_deb = Battle {
        attackers: vec![Fleet::new(Tech::default(), &[(214, 10_000)])],
        defenders: vec![Fleet::new(Tech::default(), &[(204, 1)])],
    };
    for universe in [
        Universe {
            debris_ships: f64::NAN,
            ..Universe::default()
        },
        Universe {
            moon_debris_per_pct: 0.0,
            ..Universe::default()
        },
    ] {
        let rules = Rules {
            universe,
            ..Rules::default()
        };
        assert!(matches!(
            Prepared::new(&b_deb, &rules),
            Err(Error::InvalidInput(_))
        ));
    }

    // CE3: BounceRule::CurrentShield + shield_step=true zero-step infinite-absorption leak
    // 1 Plasma (dmg 9000 -> drops LSD 10000 shield by 90 steps to 1000) + 1000 LF (dmg 50):
    // 50 >= 1% of 1000 (10) so no bounce, yet floor(50 * 100 / 10000) == 0 steps lost!
    let b_ce3 = Battle {
        attackers: vec![
            Fleet::new(Tech::new(200.0, 0.0, 0.0), &[(406, 1)]), // dmg 9000 -> 90 steps on 10000 shield
            Fleet::new(Tech::default(), &[(204, 1000)]), // dmg 50 -> 0 steps, doesn't bounce on 1000!
        ],
        defenders: vec![Fleet::new(Tech::default(), &[(408, 1)])],
    };
    let r_ce3 = Rules {
        max_rounds: 1,
        instant_ratio: None,
        bounce: BounceRule::CurrentShield,
        shield_step: true,
        ..Rules::default()
    };
    let o_ce3 = simulate(&Prepared::new(&b_ce3, &r_ce3).unwrap(), 1);
    assert_eq!(o_ce3.round_stats[0].defender.absorbed, 9_000.0 + 50_000.0);
    assert!(o_ce3.round_stats[0].defender.absorbed > 5.0 * 10_000.0);

    // CE4: instant_winner ignores shield_step leak at small instant_ratio (10.0)
    // 55 LF with dmg=199 vs 1 stock LSD (shield=10000, hull=10000):
    // concentrated = 55*199 = 10945 > 10000 -> instant says Attacker wins!
    // Under shield_step=true, each hit loses only floor(199*100/10000) = 1 step = 100 shield,
    // so 55 hits remove 55% shield -> 0 hull dmg in all 6 rounds -> 100% Draw!
    let b_ce4 = Battle {
        attackers: vec![Fleet::new(Tech::new(298.0, 0.0, 0.0), &[(204, 55)])],
        defenders: vec![Fleet::new(Tech::default(), &[(408, 1)])],
    };
    let p_inst = Prepared::new(
        &b_ce4,
        &Rules {
            instant_ratio: Some(10.0),
            ..Rules::default()
        },
    )
    .unwrap();
    let p_sim = Prepared::new(
        &b_ce4,
        &Rules {
            instant_ratio: None,
            ..Rules::default()
        },
    )
    .unwrap();
    assert_eq!(p_inst.instant(), Some(Winner::Attacker));
    assert_eq!(simulate(&p_sim, 1).winner, Winner::Draw);
    assert_eq!(simulate(&p_sim, 1).killed, vec![0, 0]);

    // CE5: instant_winner checks concentrated fire against 1 unit, not w.count units
    // 100 shooters (dmg 120, total 12000) vs 10 LSD (shield 10000, hull 10000):
    // At instant_ratio=2.0, instant_winner fires, yet 10 LSDs regenerate 100,000 shield/round vs 12,000 dmg!
    let b_ce5 = Battle {
        attackers: vec![Fleet::new(Tech::new(140.0, 0.0, 0.0), &[(204, 100)])],
        defenders: vec![Fleet::new(Tech::default(), &[(408, 10)])],
    };
    let p5_inst = Prepared::new(
        &b_ce5,
        &Rules {
            instant_ratio: Some(2.0),
            ..Rules::default()
        },
    )
    .unwrap();
    let p5_sim = Prepared::new(
        &b_ce5,
        &Rules {
            instant_ratio: None,
            ..Rules::default()
        },
    )
    .unwrap();
    assert_eq!(p5_inst.instant(), Some(Winner::Attacker));
    assert_eq!(simulate(&p5_sim, 1).winner, Winner::Draw);

    // CE6: instant_winner harmless check uses mean RF n, not upper bound (geometric tail > 0)
    // 100,000 Cruisers (hull 2700, 30% = 810) vs 1 LF (dmg 50) with RF=2 -> mean 6-round dmg 50*2*6=600 < 810
    let b_ce6 = Battle {
        attackers: vec![Fleet::new(Tech::default(), &[(206, 100_000)])],
        defenders: vec![Fleet::new(Tech::default(), &[(204, 1)])],
    };
    let r_ce6 = Rules {
        rapidfire_overrides: vec![(204, 206, 2)],
        ..Rules::default()
    };
    assert_eq!(
        Prepared::new(&b_ce6, &r_ce6).unwrap().instant(),
        Some(Winner::Attacker)
    );

    // CE7: chance_threshold(1.0) == u64::MAX, so u64::MAX < chance_threshold(1.0) is false (prob 1 - 2^-64)
    let thr1 = chance_threshold(1.0);
    let max_draw = std::hint::black_box(u64::MAX);
    assert_eq!(thr1, u64::MAX);
    assert!(max_draw >= thr1);

    // CE8: Dist::below_and_equal broken by -NaN because total_cmp puts -NaN before finite values,
    // making the predicate `v < x` non-monotonic for binary search (`partition_point`).
    assert_eq!(
        Dist::new(vec![-f64::NAN, -f64::NAN, 1.0])
            .below_and_equal(1.5)
            .0,
        0.0
    );
    assert_eq!(
        Dist::new(vec![-f64::NAN, 1.0, 2.0]).below_and_equal(1.5).0,
        2.0 / 3.0
    );

    // CE9: the order of ACS fleets matters, because fleets fire in order (RULES 3.3). Plasma
    // turrets firing first break the domes' shields, so the cruisers behind them reach the
    // hull; with the cruisers first, their shots are absorbed.
    let r_1 = Rules {
        max_rounds: 1,
        instant_ratio: None,
        ..Rules::default()
    };
    let f_cr = Fleet::new(Tech::default(), &[(206, 200)]);
    let f_pl = Fleet::new(Tech::default(), &[(406, 50)]);
    let p_pfirst = Prepared::new(
        &Battle {
            attackers: vec![f_pl.clone(), f_cr.clone()],
            defenders: vec![Fleet::new(Tech::default(), &[(408, 10)])],
        },
        &r_1,
    )
    .unwrap();
    let p_cfirst = Prepared::new(
        &Battle {
            attackers: vec![f_cr, f_pl],
            defenders: vec![Fleet::new(Tech::default(), &[(408, 10)])],
        },
        &r_1,
    )
    .unwrap();
    let m_pf = mc::Summary::new(&p_pfirst, &mc::run(&p_pfirst, 500, 9)).killed[2].mean();
    let m_cf = mc::Summary::new(&p_cfirst, &mc::run(&p_cfirst, 500, 9)).killed[2].mean();
    assert!(
        (m_pf - m_cf).abs() > 0.3,
        "expected fleet-order difference: pf={m_pf} cf={m_cf}"
    );

    // CE10: max_rounds == 0 with non-empty sides produces rounds == 0, Draw
    let b_0 = Battle {
        attackers: vec![Fleet::new(Tech::default(), &[(204, 10)])],
        defenders: vec![Fleet::new(Tech::default(), &[(204, 10)])],
    };
    let o_0 = simulate(
        &Prepared::new(
            &b_0,
            &Rules {
                max_rounds: 0,
                instant_ratio: None,
                ..Rules::default()
            },
        )
        .unwrap(),
        1,
    );
    assert_eq!((o_0.winner, o_0.rounds), (Winner::Draw, 0));
}
