# Performance log

"Performance" means two things here: **accuracy** (how well the simulated outcome distribution covers real battle reports) and **speed** (time per simulation). Every stage measures both, the same way, and appends one section below: the stage name, the commit, the accuracy table, the benchmark table, what changed, what was tried and rejected, and the next ideas.

This file holds aggregates only: no fixture contents, no unit counts from real battles, no account data.

## How accuracy is measured

```sh
cargo run --release --bin validate -- fixtures/battles --runs 1000          # seed 1 by default
cargo run --release --bin validate -- fixtures/battles --runs 1000 --detail <id-prefix>   # one battle, round by round
```

The corpus is `fixtures/battles/*.json` (99 anonymized real battles, gitignored). Each battle runs 1000 times with seed `mix(seed, hash(id))`, so the output is identical from run to run. Open rules can be switched from the command line (`--bounce`, `--explosion`, `--rf-living`, `--integer-stats`, `--instant`, `--rf S:T=N`) to compare variants, and `--only` restricts the corpus.

**Strata.** They are set from the input alone, so a rule switch can't move a battle between them:

- `empty`: one side has no units. These are 0-round, trivially right, and kept apart so they don't inflate the headline.
- `lopsided`: one side's weapon strength is at least 10⁴ times the other's. All of these in the corpus are instant-calculation reports with synthetic round logs.
- `fight`: everything else. **This is the headline.**

**Metrics** (columns of the headline table):

| Column | Meaning |
|---|---|
| winner | share of battles where the most frequent simulated winner is the real one |
| P(win) | mean simulated probability of the real winner |
| rnd-in | share of battles whose real round count lies within the simulated min–max |
| P(rnd) | mean simulated probability of the exact real round count |
| loss-n | number of contested (battle, side, unit type) loss entries, where something died in reality or in at least one run |
| loss-p | mean two-sided p of the real units lost within the simulated distribution: min(1, 2·min(P(X≤x), P(X≥x))). It is 1 when the real value is the only simulated value, and near 0 when the runs never get close. A calibrated model scores about 0.5 on random quantities and 1 on certain ones |
| cov90 | share of loss entries inside the simulated 5–95% band |
| pct | mean mid-rank percentile of the real losses. 0.5 means unbiased; below 0.5, the simulation kills too much |
| loss-err | value-weighted loss error: Σ\|sim mean − real\|·unit cost / Σ real·unit cost |
| rnd-err | mean relative error \|sim mean − real\| / max(real, 1) of every per-round number (strength, hits, absorbed per side), using the runs that reached that round |
| rnd-p | mean two-sided p of those per-round numbers |
| score | per battle, the mean of: P(real winner), P(real rounds), mean loss p, and mean per-round p (a real round that no run reached scores 0). Then averaged over battles |

The per-round table splits the per-round numbers by round. Each cell gives the mean relative error | the value-weighted error | the share in the 5–95% band | the mean p. The relative error is dominated by end-of-battle rounds with a handful of survivors, where small numbers make it huge; the weighted error and the band are the better reads there. Round 1 is the sharpest mechanical test, because every run starts it from the same state as reality.

**Post-battle checks.** The fixtures carry no debris, so moon chance is the debris proxy. Defense rebuild is compared with the real counts. Lost resources per side are compared with the report's `lost` field. Loot can't be predicted without the target's resources, so the only check is that loot never comes without an attacker win.

## How speed is measured

```sh
cargo bench                                                  # criterion, benches/sim.rs
cargo run --release --bin obs -- --scenario huge --runs 500 --serial   # also prints shots per run and ns per shot
cargo build --profile profiling && sample <pid> 8            # macOS sampling profiler, release code with symbols
```

The scenarios in `src/scenarios.rs` are synthetic, shaped like the corpus, and need no fixtures. All use +200% on every tech:

| Scenario | Units | Shape | Shots per run |
|---|---|---|---|
| small | 460 vs 212 | cargo and bomber raid on light defenses, 1–2 rounds | ~2,000 |
| mid | 5,700 vs 10,252 | mixed fleet vs fleet plus defenses, 5 rounds | ~48,600 |
| huge | 100,000 vs 100,000 | cruisers, battleships, battlecruisers and destroyers vs fighters, battleships and defenses, 3–4 rounds | ~574,000 |

- `single/<name>`: one simulation on one thread, scratch buffers reused. This is the Monte Carlo inner loop.
- `parallel/<name>`: `mc::run` over a batch (20,000 / 2,000 / 1,000 runs) with Rayon on every core. Throughput is in simulations per second.
- `prepare/huge`: building the per-battle tables, paid once per battle.

**Machine:** Apple M4 Pro, 8 performance and 4 efficiency cores (16 MB L2 per performance cluster), macOS 27.0.1, rustc 1.100.1. **Caveat for stage 1:** the machine was shared with heavy unrelated work (load average 16 to 127 during the measurements), so single-thread times vary about ±15% and parallel ones more. Each number below is the best of several runs, with the contended value beside it. Re-measure on a quiet machine before comparing small differences, and interleave A/B runs when you do.

---

## Stage 1: baseline

**Commit:** `50e601d` (engine, harness, benchmarks). `53c99c8` changes only how `obs` prints. Measured 2026-12-02.

**What exists:** the library (`src/engine.rs` hot loop, `src/mc.rs` Monte Carlo, `src/rng.rs` wyrand, data embedded from `data/*.toml` by `build.rs`), `obs`, `validate`, `cargo bench`, and the rule tests (`tests/engine.rs`). `tests/corpus.rs` runs only where the fixtures exist. The library builds for `wasm32-unknown-unknown` with `--no-default-features`, and CI checks that.

### Accuracy

`validate fixtures/battles --runs 1000` (seed 1, 99 battles, 3.7 s on a quiet machine, ~10 s contended).
Rules: `bounce=max explosion=every rf-living=on integer-stats=on instant=1e4`; corpus universe: debris 60% of ships, moon cap 22%.

```
stratum     n  winner  P(win)   rnd-in   P(rnd) loss-n   loss-p    cov90      pct loss-err  rnd-err  rnd-p   score
all        99   99.0%   99.0%   100.0%    98.3%    120    0.938    98.3%    0.499     0.2%    16.4%  0.520   0.977
empty      69  100.0%  100.0%   100.0%   100.0%      0        -        -        -        -        -      -   1.000
lopsided   16  100.0%  100.0%   100.0%   100.0%     16    1.000   100.0%    0.500     0.0%        -      -   1.000
fight      14   92.9%   92.9%   100.0%    88.3%    104    0.928    98.1%    0.498     0.2%    16.4%  0.520   0.837
```

Per round, fight stratum (relative error | weighted error | in 5–95% band | mean p):

```
round   n            strength                         hits                             absorbed
1      28    3.4% | 0.3% | 85.7% | 0.614    1.3% | 0.1% | 100.0% | 0.751    2.7% | 0.3% | 64.3% | 0.477
2      24   33.6% | 0.5% | 83.3% | 0.481    5.8% | 0.4% |  91.7% | 0.490   18.1% | 0.3% | 91.7% | 0.670
3      12    8.8% | 0.4% | 66.7% | 0.412   16.5% | 0.4% |  83.3% | 0.465   98.2% | 0.6% | 83.3% | 0.437
4       6    2.1% | 0.2% | 83.3% | 0.477    2.8% | 0.5% |  66.7% | 0.351   10.0% | 1.2% | 66.7% | 0.396
5       6    9.9% | 0.3% | 50.0% | 0.344   12.3% | 0.6% |  50.0% | 0.413   49.7% |15.1% | 66.7% | 0.521
6       2   31.7% |20.1% |  0.0% | 0.001   36.5% | 6.3% |   0.0% | 0.004   62.1% |53.5% |  0.0% | 0.000
all    78   14.7% | 0.4% | 76.9% | 0.495    6.9% | 0.3% |  85.9% | 0.551   27.8% | 0.4% | 74.4% | 0.515
```

Post-battle:
- moon chance matches in 16/16 reports.
- defenses rebuilt: n=53, value-weighted error 7.7%, 94.3% in band, mean p 0.598.
- lost resources per side (fight stratum): n=25, mean relative error 9.3%, 92.0% in band.
- loot without an attacker win: 0.

**Headline:** on battles with real fighting, the modal winner is right in 13/14, the real round count is always within the simulated range (P(exact) 0.88), 98% of per-type losses fall in the simulated 5–95% band with no bias (mean percentile 0.498), and round-1 shot counts and strength are off by 1.3% and 3.4% on average (0.1% and 0.3% value-weighted).

**Worst battles** (`validate` lists them with ids):
1. Score 0.50: the corpus's only draw. The simulation gives the attacker a 99.9% win. Its round-1 numbers that involve no randomness show the defender's units are stronger than their `techPct` says (strength +5.6%, absorbed +16%), so per-ship bonuses are missing from the fixture. The real defender keeps more units alive through round 6; the simulated one doesn't. This is a data gap, not a mechanics bug (RULES §2, *Known gaps*).
2. 0.78: a tiny skirmish whose real outcome took one more round than usual. The simulation gives that a 13% chance, which is plausible luck.
3. 0.78: a defender with per-ship bonuses (+2.6% deterministic round-1 strength). Late rounds are small-number noise.
4. 0.82: an attacker with one ship type firing about 0.8% harder than its percentage allows (a per-ship bonus). Round-1 strength sits just above the simulated 95th percentile.

**Rules the corpus verified, overturned or added** (details and evidence in `docs/RULES.md`):
- **Overturned:** "techPct 210 = +110%". It is added to 100%: 210 = ×3.1.
- **Overturned:** instant calculation "reports 0 rounds". It reports 1 synthetic round.
- **Overturned for this universe:** the moon cap of 20%. Here it is 22%.
- **Verified:** per-shot damage floored. Rapid fire as (n−1)/n chains, continuing even off already-destroyed targets. Units destroyed in a round still fire. Shields regenerate and hull doesn't. 6 rounds then a draw. Loot only on attacker wins.
- **New, verified:** rapid fire stops once the enemy side has no living unit. Off, the per-round weighted strength error goes from 0.4% to 10.4%, and round-2 strength error from 34% to 227%.
- **New, from one battle:** crawler → probe rapid fire 5. Round-hits error went from 33.5% to 6.9%.
- **New, corpus-consistent:** shields and hull are floored to integers. Firing order within a side is unit id ascending. Defense rebuild is round(lost × p) with p a whole percent in 60–80% for 10+ losses.
- **Still open, corpus inconclusive:** bounce on current vs max shield (rnd-p 0.521 vs 0.520), and an explosion roll on every hit vs only on hull damage (loss-p 0.928 vs 0.919, rnd-p 0.520 vs 0.531).

### Speed

`cargo bench` (criterion medians) and `obs --serial`. The best of 3–4 runs is followed, in brackets, by the most contended run.

| Benchmark | Time per simulation | Simulations/s | ns per shot |
|---|---|---|---|
| single/small | 6.1 µs [8.3 µs] | 164k [120k] | 3.0 |
| single/mid | 504 µs [568 µs] | 1,980 [1,760] | 10.4 |
| single/huge (100k vs 100k) | 5.14 ms [5.86 ms] | 195 [171] | 9.0 |
| parallel/small (12 threads) | 0.73 µs | 1.36M [1.07M] | |
| parallel/mid | 60 µs | 16,600 [13,100] | |
| parallel/huge | 0.71 ms | 1,411 [685] | |
| prepare/huge | 0.91 µs once per battle | | |

Parallel speedup (best runs): 7.3× (huge), 8.4× (mid), 8.3× (small) on 8 performance and 4 efficiency cores. The whole-corpus `validate --runs 1000` takes 3.7 s (quiet) to 10.6 s (contended). Instant-calculation battles cost nothing. Without the rule, the "all enemies dead" shortcut still makes those probe battles cheap, even against the corpus's largest defenses: 0.6 s for 16 battles × 20 runs.

### Profile (huge, single thread)

macOS `sample` on `target/profiling/obs --scenario huge --serial`: 6,737 samples over 8 s.

| Where | Share | What |
|---|---|---|
| `fire()`, attacker phase | 67% | |
| `fire()`, defender phase | 22% | |
| `SideState::compact` (end of round: drop the dead, regenerate shields) | 9% | |
| `SideState::reset` (build the unit array per run) | 1.5% | |

Within `fire()`, by source line (samples skid to the instruction after a stalled load):

1. **Random target access, ~43%.** The load of the random target (`units[t]`: hull, shield, group) and the branches that depend on it. Samples pile up on the next uses: the post-shot `targets.alive` check (20%), the target-group lookup (11%), unattributed (11%). Each shot is a dependent chain: RNG → index → 24-byte load from a 2.4 MB array (an L1 miss) → an unpredictable "already dead?" branch. In this battle **41% of shots land on units already destroyed this round**.
2. **The explosion check, ~21%.** The `hull < 70%` compare, the RNG draw and the `1 − hull/max` compare, and their mispredicted branches. 13% of shots roll.
3. **Rapid-fire continuation, ~7%,** plus the shield/hull update (~9%). 21% of shots roll for rapid fire.

Per-shot event rates (huge; from a throwaway counter build, not committed): dead target 0.41, hull hit 0.46, explosion roll 0.13, kill 0.21, rapid-fire roll 0.21, bounce 0.00. The loop is bound by latency and branch mispredictions, not arithmetic or memory bandwidth. The RNG costs about 1.3 wyrand draws per shot (1 target, plus 0.21 rapid-fire and 0.13 explosion rolls).

### Tried and rejected

| Change | Result | Why rejected |
|---|---|---|
| 12-byte units (f32 hull and shield, exact here because stats are integers) instead of 24-byte f64 | huge, best of 5 interleaved: 0.801 s vs 0.795 s per 150 runs | No gain: 100k units fit in L2 either way. Might pay off past ~1M units or combined with integer math |
| Explosion roll only after hull damage | loss-p 0.928 → 0.919, cov90 98.1% → 95.2%, rnd-p 0.520 → 0.531 | Mixed and within noise; the documented every-hit rule stays |
| Bounce on 1% of *current* shield | rnd-p 0.520 → 0.521, P(rnd) 88.3% → 86.7% | Indistinguishable; the max-shield rule stays |
| Rapid fire continues when the enemy side is wiped out | rnd-err 16.4% → 47.6%, weighted strength error 0.4% → 10.4% | Contradicted by the corpus |
| Crawler → probe rapid fire 4 or 6 | round 1: 4.0 or 5.7 shots per crawler vs real 4.8 | Only 5 fits both rounds |
| Float shields (`--integer-stats off`) | absorbed rnd-err 27.8% → 32.9% (probe shields absorb 4, real 0) | Kept integers |
| `parallel/huge` with 100 runs per iteration | 132–313 ms spread | Too few tasks per batch for 12 threads, and each Rayon split allocates a fresh 4.8 MB simulator. Benchmarked with 1,000 runs instead |

### Next ideas

Accuracy, roughly by expected value:
1. **Put per-unit effective stats in the fixtures.** `tools/anonymize.py` would keep each unit type's weapon, shield and armour from the report (not personal data), and `Fleet` would take per-unit overrides. This should fix the worst battle and the 2.6–7% round-1 strength gaps. It needs the raw records to carry those stats.
2. **Per-round, per-type kill comparison.** Compare against `killedA`/`killedD` per round, not just totals. It is the most direct test of the explosion rule, which is still open.
3. **Multi-seed mode for `validate`.** Report the mean ± sd of each headline number across seeds. With only 14 real fights, rule A/B differences of ±0.01 are within Monte Carlo noise, so this is needed to separate signal from noise.
4. **The absorbed excess.** One defender's shields absorb 0.3–2.8 points per unit per round more than their maximum, which no rounding explains (RULES §3.9). Test a per-planet shield bonus against the shield-percentage-step model.
5. **More of the battles that decide open rules:** small guns against big shields (bounce rule), damaged big ships under fire from swarms (explosion rule), strength ratios between 10³ and 10⁵ (instant-calculation conditions), fewer than 10 defenses lost (rebuild rule), crawlers against probes under other classes.
6. **Loot.** Fill order and cargo limits, once fixtures carry the target's resources and cargo tech.

Speed, roughly by expected value:
1. **Pre-generate target indices and prefetch.** Targets are uniform and independent of the shooter, so a batch of indices can be drawn ahead and their units prefetched. That breaks the RNG → load → branch chain that dominates (item 1 of the profile). This is probably the biggest single-thread win.
2. **Split the unit type into its own `u8` array.** Shots at dead units (41%) only need the target's type for the rapid-fire roll, and a 100 KB type array stays in L1. Keep hull and shield in a separate hot array, or integers (see 3).
3. **An integer engine.** Shields and hull are integers now (`integer_stats`): use `u32` hull and shield, and a branch-light explosion test that compares a random draw against a threshold computed in integers. It combines with 2. The f32 trial shows that size alone won't do it, so the win has to come from instructions and branches.
4. **Make dead-target and rapid-fire decisions branch-light.** Use selects instead of branches where the work is small, and measure mispredictions with Instruments' CPU Counters template.
5. **Materialize untouched units lazily.** Full-health units of a type are identical until first hit. That saves the `reset` and `compact` passes (10% combined) and memory for million-unit fleets.
6. **Rayon scratch reuse.** `map_init` builds a `Simulator` per split. Use `with_min_len`, or thread-local scratch, so huge battles don't allocate megabytes per task. It matters most for small run counts.
7. **Benchmark hygiene.** Measure on a quiet machine, and add a million-unit scenario to catch cache effects that 100k units don't show.
