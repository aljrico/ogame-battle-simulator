# Performance log

"Performance" means two things here: **accuracy** (how well the simulated outcome distribution covers real battle reports) and **speed** (time per simulation). Every stage measures both, the same way, and appends one section below: the stage name, the commit, the accuracy table, the benchmark table, what changed, what was tried and rejected, and the next ideas.

This file holds aggregates only: no fixture contents, no unit counts from real battles, no account data.

## How accuracy is measured

```sh
cargo run --release --bin validate -- fixtures/battles --runs 1000          # seed 1 by default
cargo run --release --bin validate -- fixtures/battles --runs 1000 --detail <id-prefix>   # one battle, round by round
cargo run --release --bin validate -- fixtures/battles --runs 1000 --seeds 5   # adds mean ± sd across seeds 1..5
cargo run --release --bin validate -- fixtures/battles --runs 1000 --teacher   # adds teacher-forced rounds (stage 4)
```

The corpus is `fixtures/battles/*.json` (99 anonymized real battles, gitignored). Each battle runs 1000 times with seed `mix(seed, hash(id))`, so the output is identical from run to run. Open rules can be switched from the command line (`--bounce`, `--explosion`, `--shield-step`, `--rf-living`, `--integer-stats`, `--instant`, `--rf S:T=N`, `--repair-below N`) to compare variants, and `--only` restricts the corpus. `--seeds K` replays the corpus with K consecutive seeds and prints the headline as mean ± sd: the sd is Monte Carlo noise only (the 14 fights stay 14 independent reports). `validate` exits 1 if no battle is selected or any selected battle fails to evaluate.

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
| rnd-p | mean two-sided p of those per-round numbers. Since stage 3, a real round no run reached counts as 6 numbers with p 0, as in the score |
| score | per battle, the mean of: P(real winner), P(real rounds), mean loss p, and mean per-round p (a real round that no run reached scores 0). Then averaged over battles |
| rk-n, rk-p, rk-cov | (stage 2, multi-seed table and the per-round losses table) units lost per round, side and type against the runs that reached that round: count, mean two-sided p, share in the 5–95% band. It catches a type dying in the wrong round, which the total-loss columns can't see. Since stage 3, real losses in a round no run reached count as misses (p 0, out of band). Not part of the score |

**Synthetic round logs** (stage 2). Instant-calculation reports carry a placeholder round log. `validate` recognises one from the report alone (exactly 1 round, one side lost everything and the other nothing, the survivor's strength a nonzero multiple of 10⁴; all 16 in the corpus, no real fight) and never compares it, whatever `--instant` says. Every other real round is compared with the runs that simulated it; if none did, instant-calculated runs included, it scores 0 and is counted under "real rounds never reached".

The per-round table splits the per-round numbers by round. Each cell gives the mean relative error | the value-weighted error | the share in the 5–95% band | the mean p. The relative error is dominated by end-of-battle rounds with a handful of survivors, where small numbers make it huge; the weighted error and the band are the better reads there. Round 1 is the sharpest mechanical test, because every run starts it from the same state as reality.

**Post-battle checks.** The fixtures carry no debris, so moon chance is the debris proxy. Defense rebuild is compared with the real counts, weighted by unit cost (stage 3; before, by unit count), and, separately, the rebuild rule alone is applied to each type's real losses. Lost resources per side are compared with the report's `lost` field. Loot can't be predicted without the target's resources, so the only check is that loot never comes without an attacker win.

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
| fodder (stage 4) | 53,020 vs 360,000 | heavy ships and a few deathstars vs solar satellites, crawlers, rocket launchers and light lasers, 5 rounds. Shaped like the corpus fights that dominate its run time: 1.8% of shots roll for an explosion (13% in `huge`), 36% for rapid fire | ~1,420,000 |

- `single/<name>`: one simulation on one thread, scratch buffers reused. This is the Monte Carlo inner loop.
- `parallel/<name>`: `mc::run` over a batch (20,000 / 2,000 / 1,000 / 240 runs) with Rayon on every core. Throughput is in simulations per second.
- **Parallel efficiency** (stage 4): total cycles of a batch on every core over its cycles on one thread (`/usr/bin/time -l`, `obs --scenario fodder --runs 96` with and without `--serial`). 1.0 means no cost for running in parallel; above 1, the cores slow each other down (memory bandwidth, shared caches).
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

---

## Stage 2 — GPT-6.2-astra review

**Commits:** `decd9c5` (anonymizer), `1d0a96c` (engine correctness), `053f0dc` (validate), `d258b22` (skip the last compaction, short-batch bench), `0cfca3a` (rapid-fire fast path), plus this log. Measured 2026-12-02 on the same machine, which was again shared: load average 6–29 during the runs.

An external review made 12 suggestions. Each one was checked against the code and reproduced where possible before it was accepted. **No accepted change alters a simulated outcome.** The corpus output is byte-identical to stage 1 for seeds 1–5, so accuracy is unchanged by construction. What changed is what the harness can see, and which inputs the engine gets right.

### Verdicts

| # | Suggestion | Verdict | Evidence |
|---|---|---|---|
| 1 | Anonymizer passes unfiltered fields through | **Accepted** (privacy) | Reproduced: a synthetic record with a player name and coordinates under `target`, `roundLog`, `left`, `lost` and `loot` leaked them; the old code fails 4 of 5 new tests. Every field is now rebuilt from an allowlist. Re-anonymizing the 99 fixtures reproduces them exactly, so no needed number is lost. The current fixtures were clean: `target` only ever held `planet`, `moon` or `anomaly`. The tests run in CI |
| 2 | Float rounding drops a point from whole stats | **Accepted** | Reproduced: `50 × (1 + 130/100)` = 114.99999999999999, so a light fighter at +130% fired 114. Now stat × (100 + pct) / 100, which is exact for every whole percent 0–1000 on every base stat (tested). No group in the corpus sits on such a boundary: validate output unchanged |
| 3 | Instant calculation can award an impossible win | **Accepted** (guard), RF-bound part **deferred** | Reproduced: 10 stock battleships against a stock large shield dome was an instant attacker win, but 10 × 1000 never exceeds the dome's 10,000 shield, so it is a 6-round draw. Guard added: one round of concentrated, non-bouncing fire must exceed each weak type's shield. The guard now also honours `--rf` overrides. Deferred: treating the rapid-fire factor as an upper bound. Chains are geometric, so there is no upper bound, and any quantile would be an invented rule. Both are recorded as *assumed* in RULES §3.8 and *Known gaps* |
| 4 | Instant prediction drops the evidence used to score it | **Accepted** | Reproduced: with `--instant 1` the old harness silently dropped 4 real rounds from the fight stratum (score 0.811; it is 0.787 when they count as misses). With `--instant off` it scored the 16 lopsided battles against synthetic numbers (rnd-err 33.1%, score 0.875). Synthetic logs are now recognised from the report alone. The test is: 1 round, all-or-nothing losses, and the survivor's strength a multiple of 10⁴. That matches all 16 lopsided logs and none of the 14 fights. Synthetic logs are never compared, and an unreached real round always scores 0. Default numbers are unchanged |
| 5 | Counts can wrap or truncate | **Accepted** | Reproduced: duplicate `u64::MAX` counts overflowed. Group and side totals now use checked addition, a side that doesn't fit a `usize` array is rejected, and both return `Error::TooManyUnits` (tested). On 64-bit hosts the `usize` check can't fail. On wasm32 it rejects more than 4.29 billion units even for instant battles, which is an acceptable edge |
| 6 | A missile invalidates a battle | **Accepted** | Reproduced: `is_combatant()` ran after a table lookup that never contains missiles, so ID 502 failed as an unknown unit. 502 and 503 are now skipped by ID before the lookup, and other unknown IDs (504, 999) still fail (tested) |
| 7 | `validate` succeeds on zero battles | **Accepted** | Reproduced: an empty directory exited with status 0. It now exits 1 when nothing is selected or any selected battle fails, and prints the selected, evaluated and failed counts |
| 8 | Carry reported per-unit effective stats | **Deferred** | Right idea, and already next idea #1. It needs the raw records to carry those stats, and they live in a project this repo must not read. Nothing in this repo can test it, and there's no corpus evidence for the change yet |
| 9 | Compare when each unit type dies | **Accepted** | Added an opt-in kill trace (`Simulator::traced`, `mc::run_traced`; tested to leave the RNG stream unchanged), a per-round losses table, `rk-*` columns, and `--seeds K` for mean ± sd. It isn't part of the score, so stage 1 and stage 2 scores stay comparable. First use: the explosion A/B below |
| 10 | Skip rapid-fire work for groups that can't chain | **Accepted** | Outcomes identical (obs output on all three scenarios, plus corpus). Interleaved, best of 4: single/small 5.98 → 5.52 µs, mid 525 → 508 µs, huge 5.43 → 5.21 ms. The reviewer estimated 2–4% on huge; measured best-of is about 4% |
| 11 | Skip compaction after the last round | **Accepted** | Outcomes identical; tested that a reused simulator matches a fresh one. Interleaved, best of 3: single/small 6.12 → 5.85 µs (every round), mid 516 → 511 µs, huge 5.35 → 5.29 ms |
| 12 | Bound Rayon scratch creation; benchmark short batches | **Bench accepted, chunking rejected** | The claim holds and is worse than stated. An instrumented `map_init` built 96–98 simulators for 100 huge runs, about 600 for 1,000, and about 800 for 2,000 mid runs: close to one per run for short batches. But static contiguous chunks were slower where load balance matters. Interleaved, best of 3: parallel/small 1.26M (map_init) vs 1.08M (2 chunks per thread) vs 1.17M (8 per thread) sims/s, and parallel/mid 15.7k vs 11.2k vs 14.7k. Huge was 1.06k vs 1.06k vs 1.17k, and huge/100 1.02k vs 0.99k vs 1.18k, both inside the noise at load 12–29. With 4 efficiency cores, work stealing beats saving allocations. Kept `map_init`, and added `parallel/huge/100` to the benchmarks |

### Accuracy

`validate fixtures/battles --runs 1000` (seed 1; the default rules, as in stage 1). The headline is identical to stage 1:

```
stratum     n   winner   P(win)   rnd-in   P(rnd)   loss-n   loss-p    cov90      pct loss-err  rnd-err    rnd-p    score
all        99    99.0%    99.0%   100.0%    98.3%      120    0.938    98.3%    0.499     0.2%    16.4%    0.520    0.977
fight      14    92.9%    92.9%   100.0%    88.3%      104    0.928    98.1%    0.498     0.2%    16.4%    0.520    0.837
```

New, `--seeds 5` (seeds 1–5). The ± is Monte Carlo noise only, and is the same for stage 1 seed by seed:

| stratum | winner | P(win) | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| all (99) | 99.0% | 99.0% | 98.3±0.0% | 0.938±0.001 | 98.3% | 0.2% | 16.5±0.3% | 0.521±0.001 | 0.977±0.000 | 0.679±0.002 | 90.6±0.4% |
| fight (14) | 92.9% | 92.9% | 88.3±0.2% | 0.928±0.001 | 98.1% | 0.2% | 16.5±0.3% | 0.521±0.001 | 0.837±0.001 | 0.679±0.002 | 90.6±0.4% |

New, per-round losses by type (fight stratum, seed 1). `reach` is the share of runs that got to the round:

```
round     n        p    cov90      pct     w-err   reach
1        99    0.693    92.9%    0.511      1.3%  100.0%
2        93    0.686    92.5%    0.450      1.5%   91.9%
3        66    0.721    97.0%    0.495      2.3%   91.7%
4        36    0.600    83.3%    0.502      2.9%  100.0%
5        34    0.689    91.2%    0.519     14.7%   97.7%
6        15    0.449    46.7%    0.680     58.9%  100.0%
all     343    0.676    90.4%    0.499      1.8%   96.1%
```

Round 2 kills slightly too much (mean percentile 0.450). Round 6 is the corpus draw alone, whose defender is tougher than its `techPct` says.

**Explosion rule, revisited with the new metrics** (5 seeds × 1000 runs, paired seeds, every-hit vs hull-only):

| fights | loss-p | cov90 | loss-err | rnd-p | rk-p | rk-cov | score |
|---|---|---|---|---|---|---|---|---|
| all 14 | 0.928 vs 0.918 | 98.1% vs 95.2% | 0.2% vs 0.6% | 0.521 vs 0.533 | 0.679 vs 0.691 | 90.6% vs 91.2% | 0.837 vs 0.841 |
| 13, without the draw | 0.946 vs 0.923 | 98.8% vs 94.2% | 0.2% vs 0.6% | 0.586 vs 0.584 | 0.700 vs 0.686 | 94.3% vs 91.9% | 0.863 vs 0.858 |

Seed noise is ±0.002, so the differences are real for this corpus. Hull-only's edge on all 14 comes entirely from the draw, which is confounded by missing per-ship bonuses. Without that battle, every-hit leads on every number except rnd-p, which is a tie. Every-hit stays the default. The rule is still open with 13 reports, and RULES §3.5 now says it leans every-hit.

Post-battle checks are unchanged: moon 16/16; rebuild n=53, error 7.7%, 94.3% in band; lost resources n=25, error 9.3%, 92.0% in band; loot without a win 0.

### Speed

`cargo bench`, stage 1 code (`4b88c7b` with the new benchmark list) against stage 2 (`0cfca3a`), interleaved A/B/A/B over 3 rounds on the same contended machine. The table gives the best criterion median of the 3, with the worst in brackets.

| Benchmark | Stage 1 code | Stage 2 | Change |
|---|---|---|---|
| single/small | 6.36 µs [7.21] · 157k sims/s | 5.57 µs [6.16] · 180k sims/s | −12% |
| single/mid | 540 µs [554] · 1,850 sims/s | 507 µs [564] · 1,970 sims/s | −6% (see below) |
| single/huge (100k vs 100k) | 5.60 ms [5.73] · 179 sims/s | 5.35 ms [5.64] · 187 sims/s | −4.5% |
| parallel/small (12 threads) | 0.92 µs · 1.09M sims/s [1.00M] | 0.77 µs · 1.29M sims/s [1.09M] | not resolvable |
| parallel/mid | 72 µs · 13.8k sims/s [11.9k] | 62 µs · 16.1k sims/s [11.9k] | not resolvable |
| parallel/huge (1,000 runs) | 0.99 ms · 1,012 sims/s [597] | 0.67 ms · 1,495 sims/s [967] | not resolvable |
| parallel/huge/100 (new) | 1.01 ms · 988 sims/s [688] | 0.67 ms · 1,491 sims/s [949] | not resolvable |
| prepare/huge | 822 ns [907] | 865 ns [1,095] | +5%, once per battle |

- **Single-thread gains are real:** each row wins in most paired rounds. The parts are skip-compaction plus the rapid-fire fast path. Mid was noisy at load 33–40 (stage 2 lost 2 of 3 rounds there), so it was re-run alone at load about 9 over 6 interleaved rounds. Best medians: 497 µs (stage 1), 496 µs (skip-compaction only) and 482 µs (stage 2, −3%). Stage 2 won 5 of the 6 rounds.
- **Parallel rows can't be compared.** Load ran from 9 to 40 during the runs, and stage 2's best parallel numbers all come from round 3, when load fell mid-run. Only the single-thread gains (4–12%) should carry over to them. The parallel code path is the same as in stage 1.
- `prepare/huge` grew by the checked additions and the per-group rapid-fire flags. That is about 40 ns per battle, while a single huge run is 5 ms.
- Stage 1's published best numbers (6.1 µs, 504 µs, 5.14 ms) came from a quieter session. Compare stages through the interleaved columns above, not across sessions.

### Tried and rejected

| Change | Result | Why rejected |
|---|---|---|
| Static Rayon chunks (2 or 8 per thread, one simulator each) instead of `map_init` | parallel/small 1.26M → 1.08M / 1.17M sims/s; mid 15.7k → 11.2k / 14.7k; huge and huge/100 within noise | Loses load balance on a P+E-core machine; saving allocations doesn't pay it back |
| Rapid fire as an upper bound in the instant-calculation "harmless" check | not implemented | Geometric chains have no upper bound; any cutoff would be an invented rule |

### Next ideas

Unchanged from stage 1, except that items 2 (per-round kill comparison) and 3 (multi-seed `validate`) are done, and the Rayon item now reads: **bound simulator creation without losing balance.** Try `map_init` with `with_min_len(runs / (threads × 8))`, or thread-local scratch, measured on a quiet machine. The short-batch build count (about one simulator per run) is real, but at load 12–29 its cost is below the noise.

---

## Stage 3 — Gemini 4 Neon review

**Commits:** `982ff9f` (instant guard, exact debris, input validation), `5d35001` (validate: misses, rebuild checks), `c61e472` (shield steps), `1f93ca8` (branch-free compaction), plus this log. Measured 2026-12-02 on the same machine, again shared (load average 8–23; iOS simulators running).

An external review made 12 suggestions. It couldn't run code, so each claim was checked against the code and reproduced before anything was accepted. Two of its examples didn't reproduce as written (#2, and #3's "instant win against a stronger defender"), but the bugs behind them were real. Its speed estimates were mostly far too optimistic.

**New speed method.** Criterion medians swung ±10–40% under this load, so small differences were settled with `/usr/bin/time -l`'s per-process **cycles elapsed** on `obs --serial` (small 20,000 runs, mid 400, huge 60; 5 interleaved trials). It counts only this process's cycles, so time-slicing doesn't move it: min and median agree within 0.5%. It includes `obs`'s summary work, so it understates gains in the inner loop slightly.

### Verdicts

| # | Suggestion | Verdict | Evidence |
|---|---|---|---|
| 1 | Instant calculation still awards impossible wins | **Accepted** | Reproduced both counterexamples: 10 battleships plus a heavy fighter against a stock large shield dome (150 a round reaches the hull, 900 in 6 rounds, never below 70%), and 10 deathstars plus 1000 colony ships against 100 domes (colony ships bounce, 60 deathstar shots for 100 domes). Both were instant attacker wins; both are draws. Now every weak type must be destroyable in 6 rounds (hull damage past the shield reaches explosion range or zero), and the shooter count only includes units that don't bounce off it. I used the explosion-range threshold, not the reviewer's stricter `≥ hull`: the guard only excludes impossible wins, and 11 battleships against a dome can win. Corpus output unchanged (all 16 lopsided battles still instant) |
| 2 | Debris and moon chance lose a point to float rounding | **Accepted** (rounding); DiDF **deferred** | The reviewer's example (700 probes and 75 small cargos at 70%) actually rounds back to 7%. The bug class is real, though: a search over real unit costs found 268 cases, for example 235 light fighters and a battleship: exactly 700,000 at 70%, summed as 699,999.9999999999, so 6% instead of 7%. Costs are now summed first and a whole-percent share applied as sum × pct / 100, snapped to the whole percent (0.57 × 100 is 56.99999999999999). Tested for every share from 1% to 100%. The idea that rebuilt defenses leave no debris has no source and nothing in the corpus can test it, since this universe has no defense debris |
| 3 | Invalid inputs panic or invert rules | **Accepted** | Reproduced: armour −100% with float stats starts units alive at hull 0. That trips a debug assert, and in release a target index goes out of bounds in round 2. `repair_pct` 120 overflows in debug and rebuilds everything in release. `instant_ratio` 0 didn't invert anything here, because the other guards blocked it, but it's meaningless. `Prepared::new` now returns `Error::InvalidInput` for non-finite tech or tech below −100%, armour that leaves no hull, an instant ratio below 1, `explode_below` outside 0–1, and repair percentages above 100. `Fleet::unit_count` saturates, and `validate --instant` rejects values below 1. No cost in the hot loop |
| 4 | Headline rnd-p and rk-* drop unreached rounds | **Accepted** | Reproduced: with `--instant 1`, 4 real fight rounds are never reached, and rnd-p was computed without them (0.483). It now counts them as misses, like the score: 0.433. Real losses in those rounds count as misses in rk-n, rk-p and rk-cov. The multi-seed table reports unreached rounds per seed. Default numbers unchanged (no unreached rounds) |
| 5 | The rebuild error isn't value-weighted; combat noise hides the rebuild rule | **Accepted** | It was weighted by unit count. Now it's weighted by unit cost: 7.7% → 6.8% (6.6% with shield steps). Added the rebuild rule applied to each type's *real* losses, plus `--repair-below N`. First use: for under 10 losses, the per-unit rule puts 14/14 types in band (p 0.80). The whole-percent rule puts 9/14 in band (p 0.64): it can't rebuild 0 of 2, which the corpus shows twice. RULES §4 now calls this corpus-consistent. The 3 types rebuilt above 80% are the suspected Engineer account |
| 6 | Shields lose whole 1% steps | **Accepted, on by default** | See below. It was the most valuable item: it explains the stage 1 absorbed gap |
| 7 | Split the target RNG stream and batch-load 16 targets | **Rejected** | Implemented and measured, cycles vs stage 3 compaction. Split stream alone: huge +6.8%, mid +3.4%, small +5.6%. Split plus 16-wide batch loads: huge −3.4%, mid +0.9%, small +26%. With batching only above 8,192 targets: huge −2.6%, mid +2.1%, small +5.8%. 32- and 64-wide were worse (huge −0.4% and +2.3%). The reviewer expected −25–35% on huge. It also changes every seed's outcome. A 2.4 MB unit array is in L2 on this machine, and the stage 1 f32 trial already showed that footprint isn't the limit |
| 8 | Integer SoA engine with alive bits | **Deferred** | A second full execution path. Its premise (cache residency) is what #7 and the stage 1 f32 trial both failed to show. Not worth building until a profile with hardware counters says misses dominate |
| 9 | Branch-free, group-ordered compaction | **Accepted** | Outcomes identical (corpus, 5 seeds; `obs` on every scenario). Cycles: mid −13.7%, huge −5.0%, small −2.0%. Criterion, best of 3: mid 487 → 433 µs, huge 5.17 → 4.89 ms |
| 10 | Thread-local simulator instead of `map_init` | **Rejected** | Implemented. The premise is wrong: page reclaims for huge are the same either way (5,300–6,200 for huge/100 and huge/1000), because malloc reuses freed buffers, so there were no "460 MB of page faults". Total cycles: huge/100 −1.6%, huge/1000 −1.5%, mid −0.8%, small −5.6%. Wall time was unchanged in every case (0.09 s, 0.84 s, 0.11 s, 0.02 s). Not worth pinning a multi-MB simulator to every worker thread for the life of the process |
| 11 | Hoist per-group invariants | (1)+(2) **rejected**, (3) **rejected**, (4) **not tried** | (1) dynamic rapid-fire check from start-of-round counts and (2) strength once per group: outcomes identical, but cycles were +1.2% on huge, +0.6% on mid and +1.8% on small. (3) skipping zero-damage shots changes the RNG stream for under 1% of shots. (4) is const-generic specialisation of branches that are already perfectly predicted (per-battle constants) |
| 12 | Fewer per-run allocations; debris once in `Summary` | **Rejected** | Pre-sizing the round vectors: −0.3% to +0.2% cycles, which is noise. The `Summary` change is off the benchmarked path. The streaming summary API is a feature, not a fix |

### Shield steps (#6)

When a hit doesn't break the shield, the shield now loses floor(dmg × 100 / max) steps of 1% of its maximum, while the report counts the full damage as absorbed (RULES §3.4; `Rules::shield_step`, `validate --shield-step on|off`). Round 1 is the sharpest test, because every run starts it from the report's own state.

- **Before:** the simulated absorbed sat low in almost every large battle: by 0.2% where thousands of hits average out, and by up to 3% in others.
- **After:** the residuals center on zero. In four battles they went from −0.20%, −0.21%, −0.20% and −0.48% to −0.04%, −0.00%, +0.08% and +0.04%.
- **Band:** five battle sides moved into the simulated 5–95% band and none moved out.
- **The RULES §3.9 mystery:** the defender whose shields absorbed more than their maximum went from −3.1% to +0.8%. A step leaks up to 1% of the maximum per hit, so no per-planet bonus is needed.

The reviewer's warning was the right one to check: if the excess had also appeared on one-shot kills, a shield bonus would be the better story. Instead it appears across accounts, and exactly where small guns hit big shields.

| fight stratum, 5 seeds × 1000 | off (stage 2 rules) | on |
|---|---|---|
| round-1 absorbed: in band, mean p, weighted error | 64.3%, 0.477, 0.3% | 82.1%, 0.571, 0.1% |
| rnd-p | 0.521±0.001 | 0.527±0.001 |
| rnd-err | 16.5±0.3% | 17.0±0.3% |
| loss-p, cov90 | 0.928±0.001, 98.1±0.0% | 0.927±0.002, 97.7±0.5% |
| rk-p, rk-cov | 0.679, 90.6% | 0.679, 90.7% |
| score | 0.837±0.001 | 0.838±0.000 |

The total-loss columns move by one loss entry, which flips in and out of the band from seed to seed. rnd-err is dominated by small-number end rounds (round 3 absorbed). Under steps, the explosion and bounce A/Bs keep the stage 2 conclusions. Explosion hull-only: loss-p 0.919, cov90 95.2%, rnd-p 0.539, score 0.843, still the stage 2 pattern, with the gain coming from the draw. Bounce on current shield: rnd-p 0.528, P(rnd) 86.8%, score 0.835 vs 0.838, still indistinguishable. Cost: cycles +3.8% on small, +1.0% on mid, +0.7% on huge (a divide on every hit the shield absorbs).

### Accuracy

`validate fixtures/battles --runs 1000 --seeds 5`, default rules (now with shield steps). Seed 1:

```
stratum     n   winner   P(win)   rnd-in   P(rnd)   loss-n   loss-p    cov90      pct loss-err  rnd-err    rnd-p    score
all        99    99.0%    99.0%   100.0%    98.3%      120    0.936    97.5%    0.499     0.2%    17.0%    0.527    0.977
fight      14    92.9%    92.9%   100.0%    88.3%      104    0.926    97.1%    0.499     0.2%    17.0%    0.527    0.839
```

| stratum (5 seeds) | winner | P(win) | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| all (99), stage 2 | 99.0% | 99.0% | 98.3% | 0.938±0.001 | 98.3% | 0.2% | 16.5±0.3% | 0.521±0.001 | 0.977 | 0.679 | 90.6% |
| all (99), stage 3 | 99.0% | 99.0% | 98.4% | 0.936±0.001 | 98.0±0.5% | 0.2% | 17.0±0.3% | 0.527±0.001 | 0.977 | 0.679 | 90.7% |
| fight (14), stage 2 | 92.9% | 92.9% | 88.3±0.2% | 0.928±0.001 | 98.1% | 0.2% | 16.5±0.3% | 0.521±0.001 | 0.837±0.001 | 0.679±0.002 | 90.6±0.4% |
| fight (14), stage 3 | 92.9% | 92.9% | 88.4±0.2% | 0.927±0.002 | 97.7±0.5% | 0.2% | 17.0±0.3% | 0.527±0.001 | 0.838±0.000 | 0.679±0.002 | 90.7±0.4% |

Per round, fight stratum, seed 1 (relative error | weighted error | in band | mean p):

```
round   n            strength                         hits                             absorbed
1      28    3.4% | 0.3% | 85.7% | 0.615    1.3% | 0.1% | 100.0% | 0.751    2.5% | 0.1% | 82.1% | 0.571
2      24   33.6% | 0.5% | 83.3% | 0.481    5.8% | 0.4% |  91.7% | 0.490   21.3% | 0.3% | 91.7% | 0.620
all    78   14.6% | 0.4% | 76.9% | 0.495    6.9% | 0.3% |  85.9% | 0.551   29.5% | 0.3% | 80.8% | 0.533
```

Post-battle: moon 16/16. Rebuild: n=53, cost-weighted error 6.6% (7.7% count-weighted in stage 2), 94.3% in band. Given the real losses, under 10 lost: 14/14 in band, p 0.80; 10 or more lost: 92.3% in band, p 0.55, 3 above 80%. Lost resources: n=25, error 9.4%, 92.0% in band. Loot without a win: 0. The worst battles are the same as in stage 2, led by the draw (0.501, missing per-ship bonuses).

### Speed

`cargo bench`, stage 2 (`dba4177`) against stage 3 (`1f93ca8`), interleaved A/B over 3 rounds at load 8–16. Best criterion median of 3, worst in brackets. Simulations per second are for the best run.

| Benchmark | Stage 2 | Stage 3 | Change |
|---|---|---|---|
| single/small | 5.50 µs [5.59] · 182k sims/s | 5.60 µs [5.70] · 179k sims/s | +1.8% (shield steps) |
| single/mid | 505 µs [508] · 1,982 sims/s | 438 µs [439] · 2,284 sims/s | **−13%** |
| single/huge (100k vs 100k) | 5.17 ms [5.22] · 193 sims/s | 4.96 ms [4.99] · 201 sims/s | **−4%** |
| parallel/small (20,000 runs) | 0.78 µs · 1.28M sims/s [1.24M] | 0.80 µs · 1.26M sims/s [1.18M] | not resolvable |
| parallel/mid (2,000) | 64 µs · 15.5k sims/s [15.4k] | 56 µs · 17.7k sims/s [11.5k] | −13% best-to-best |
| parallel/huge (1,000) | 0.87 ms · 1,154 sims/s [1,120] | 0.86 ms · 1,168 sims/s [789] | not resolvable |
| parallel/huge/100 | 0.90 ms · 1,107 sims/s [1,033] | 0.88 ms · 1,140 sims/s [1,012] | not resolvable |
| prepare/huge | 899 ns [907] | 895 ns [945] | same (input checks cost nothing measurable) |

Cycles per process (`obs --serial`, min of 5): small 4.45 → 4.53 ×10⁸ (+1.7%), mid 7.87 → 6.85 ×10⁸ (−12.9%), huge 1.215 → 1.162 ×10⁹ (−4.4%). That is compaction (−2.0%, −13.7%, −5.0%) offset by shield steps (+3.8%, +1.0%, +0.7%). The single-thread criterion rows agree. The worst parallel stage 3 numbers come from one round when load spiked. Its best numbers follow the single-thread change.

### Tried and rejected

| Change | Result | Why rejected |
|---|---|---|
| Split target RNG stream (#7) | cycles huge +6.8%, mid +3.4%, small +5.6% | Slower: a second generator in the loop costs more than the dependency it breaks |
| Split stream + 16/32/64-wide batched target loads (#7) | best (16-wide): huge −3.4%, mid +0.9%, small +26%; above 8,192 targets only: huge −2.6%, mid +2.1%, small +5.8% | A few percent on huge, losses elsewhere, and every seed's outcome changes |
| Thread-local simulators (#10) | cycles −0.8% to −5.6%, wall time unchanged, same page reclaims on huge | No real gain; pins memory per worker thread |
| Dynamic rapid-fire check per round + per-group strength (#11) | cycles +0.6% to +1.8%, outcomes identical | Slower |
| Pre-sized per-run vectors (#12) | −0.3% to +0.2% cycles | Noise |
| Instant guard requiring ≥ full hull (#1, reviewer's conservative option) | not adopted | Would decline 11 battleships against a dome, which can win; the guard should only exclude impossible wins |

### Next ideas

- **Profile with hardware counters** (Instruments' CPU Counters: L1/L2 misses and branch mispredictions per shot) before any more memory-layout work. #7's batched loads bought only 3% on huge, so the cost is more likely mispredictions (dead-target, explosion and rapid-fire branches) than misses.
- **Shield steps.** Settle whether reports floor the absorbed total per round, per hit or not at all. That decides whether fractional leftovers matter. Stage 1's probe-fleet evidence for integer shields predates this rule, and should be re-checked with `--integer-stats off --shield-step on`.
- **Rebuild cutoff.** The per-unit rule fits fewer than 10 losses; the cutoff of 10 itself needs reports with 5–15 losses of one type.
- The stage 1 and 2 accuracy ideas still stand, led by per-unit effective stats in the fixtures.

---

## Stage 4 — Fable 5.2 review

**Commits:** `006522b` (instant shot margin, strict JSON, `--seed`), `e99453f` (outcome-hash test, README), `9844b07` (fodder scenario and benchmarks), `5d63441` (unit array allocated once), `f7fe5ff` (16-byte units), `d476a37` (`validate --teacher`), `d7163de` (RULES: classic-engine variants, fast draw), plus this log. Measured 2026-12-02 on the same machine, shared again (load average 4–17).

An external review made 11 suggestions and shipped prototypes for most of them. Each claim was re-run here before anything was accepted: both instant-calculation counterexamples, the three input typos, the page-reclaim and layout numbers, the select kernel on the new layout, the teacher-forced numbers and the classic-engine variants all reproduced. Where the review measured on the stage 3 layout, the numbers below are re-measured on the stage 4 one. **No accepted change alters a corpus outcome:** the `validate --seeds 5 --per-battle` output is byte-identical to stage 3, and so is the output under `--shield-step off`, `--integer-stats off`, `--bounce current` and `--explosion hull`.

**Speed method.** As in stage 3: per-process cycles from `/usr/bin/time -l`, min of 3 interleaved trials. The serial workloads are those of stage 3 (`obs --serial`: small 20,000 runs, mid 400, huge 60) plus fodder 24. The parallel ones run on all 12 cores: `validate --runs 500` over the corpus, fodder ×96 and huge ×240. Cycles stay stable under load for serial runs; for parallel runs they also include the cores slowing each other down, which is the effect being measured.

### Verdicts

| # | Suggestion | Verdict | Evidence |
|---|---|---|---|
| 1 | Instant calculation awards impossible wipes | **Accepted** | Reproduced: 600 probes against 100 plasma turrets at +100% and 60 probes against 10 gauss cannons were instant defender wins; with the rule off, 2,000 runs are 100% draws (514.8 of 600 and 52.0 of 60 lost on average). The guard asked for one shot per weak unit; maximalcode's `instant.rs` (read at the cited commit) asks for 10⁴, the same constant as the strength ratio. Restored, per weak type and for the whole side. The tightest instant battle in the corpus has 23,671 shots per weak unit, so all 16 stay instant and the corpus output is unchanged. Side effect: small "obvious" wipes such as 1,000 battleships against one probe are now simulated instead (same answer, a little slower). The margin was never there since stage 1, not lost in stage 3 |
| 2 | Typos give confident wrong answers | **Accepted** | Reproduced all three. `"unit"` for `"units"` gave an empty fleet, an unknown `techPct` key gave 0% tech, and `--seed banana` ran seed 1. Fleets now reject unknown fields, need `units` (`{}` for an empty side), and take `techPct` with exactly 109/110/111 or not at all (then 0%). `obs` exits 2 on a bad `--seed`. All 198 corpus fleets have all three keys and `units`; 69 have an empty map |
| 3 | Shrink `Unit` for memory-bound parallel runs | **Accepted, exact variant** | See *16-byte units* below. Corpus at 12 threads −15.6% cycles against the 24-byte layout, single thread −0.2% to −3.8% |
| 4 | Allocate the unit array at its final size | **Accepted** | Reproduced: at 12 threads, `validate --runs 500` page reclaims 848k → 15k and cycles −5.3%; fodder ×96 −6.0%; huge ×240 −2.6%; serial within ±0.3%. Stage 3 rejected thread-local simulators because `huge` showed no reclaim change; the corpus does |
| 5 | Select-based shot kernel | **Rejected** (re-measured) | Ported to the 16-byte layout, bit-identical outcomes. Cycles against the branchy kernel: mid −17.8%, huge −1.8%, but small +33%, fodder +24% and the corpus at 12 threads +45%. Keeping the dead-target test as a branch: mid −5.9%, huge +6.5%, fodder +35%, corpus +48%. The reviewer saw the corpus regress too (+7–11% on the old layout); on the new one it is worse. It wins only where explosion rolls are common, which is not where the corpus spends its time |
| 6 | Benchmarks don't look like the corpus | **Accepted** | New `fodder` scenario (table above): 413,020 units, twice `huge`, 1.8% explosion rolls against 0.4–1.5% in the four heaviest corpus fights and 13% in `huge`. Added as `single/fodder`, `parallel/fodder` and to the outcome-hash test. It ranks #3 and #5 the way the corpus does, which `huge` didn't |
| 7 | Teacher-forced rounds | **Accepted** (opt-in `--teacher`) | Reproduced the reviewer's numbers exactly (table below). Off by default, so the headline stays comparable across stages |
| 8 | Locate missing per-type bonuses from exact rounds | **Diagnostic accepted, overrides deferred** | `--teacher` lists the side-rounds where no rapid fire is possible: from round 2 on, 20 of 20 match the hit count and 15 of 20 the strength, and the 5 misses (+0.9% to +5.4%) are the per-ship bonuses of RULES §2. Per-type weapon, shield and armour overrides on `Fleet` are deferred: fitting them to the corpus and then scoring on it is circular, and the fix that matters (per-unit stats in the fixtures) still needs the raw reports |
| 9 | Classic-engine details against the corpus | **Accepted as documentation; no switch** | Re-ran the reviewer's variant build (outputs identical to its files) and read ogame-opensource `battle.cpp` @70b0adb, which confirms the classic rules it describes. Fight stratum, 5 seeds: current rules loss-p 0.927, cov90 97.7%, rnd-p 0.527, score 0.838. Whole-percent explosion probability 0.929, 98.7%, 0.527, 0.838. Classic explosion (shield 0, ≤ 70%, whole percent) 0.915, 95.2%, 0.532, 0.839. Truncated step loss: rnd-p 0.521, round-1 absorbed in band 82.1% → 75.0%. Absorbed floored per hit: rnd-p 0.528, a tie. Full classic shot: 0.913, 95.2%, 0.523, 0.831. RULES now records these, says fractional step leftovers fit better, and lists the classic fast draw under Known gaps. The whole-percent switch wasn't added: its gain is one loss entry |
| 10 | Rebuild percentage 61–79 instead of 60–80 | **Deferred** | 30 of 31 single-percent types lie in 61–79, which uniform 60–80 gives about a 5% chance. But the reviewer's own check of spread 9 given the real losses is worse (in band 92.3% → 84.6%, p 0.547 → 0.505). Weak evidence both ways; 60–80 stays until more reports arrive |
| 11 | No gate for "outcomes identical" | **Accepted** | `tests/outcome_hash.rs` hashes every outcome (winner, rounds, kills, rebuilds, per-round numbers and per-round kills) of the four scenarios plus a fractional-shield probe battle, a mixed-tech ACS battle and an instant battle, under the default rules and three open-rule variants: 28 pinned hashes, 0.6 s in a debug build, in CI. A mutation test confirmed it fires: rounding the step count instead of flooring it changed 6 of the 20 hashes pinned at the time. The mixed-tech battle was added because at a uniform +200% every shield step equals the damage, so the scenarios alone couldn't see a step bug. README no longer calls the corpus public |

### 16-byte units (#3)

The stage 1 f32 trial rejected compact units on single-thread evidence at 100k units. The review showed that on all cores the corpus is memory-bound. A unit is now an `f64` hull and one `u32`: group × 128 + shield steps lost (0–100). The shield is read from a per-group table of max × (100 − k) / 100. Without shield steps the shield goes to a parallel `f64` array instead; `fire`, `shot`, `reset` and `compact` are monomorphized on the rule.

This is the exact option: the rule in RULES §3.4 is stated in whole steps, and the table holds the correctly rounded value. The old running subtraction drifted by an ulp (16196.999999999998 for 16197). In the mixed-tech pinned battle that changes absorbed totals in the last bit and nothing else: winners, kills and hits are identical over 20 runs in both float modes. Two of the 28 hashes were bumped for it. Corpus output: byte-identical.

Cycles, min of 3 interleaved, against the 24-byte layout (with #4 in both):

| Layout | small | mid | huge | fodder | corpus ×500, 12 threads | fodder ×96, 12 threads | huge ×240, 12 threads |
|---|---|---|---|---|---|---|---|---|
| 24 B (`f64` shield, `u32` group) | 457 M | 690 M | 1,164 M | 790 M | 70.8 G | 4.88 G | 5.61 G |
| **16 B, group and steps in one index (kept)** | −0.2% | −1.8% | −3.1% | −3.8% | **−15.6%** | −16.6% | −7.5% |
| 16 B, `f32` shield (the review's, inexact) | +2.5% | −1.0% | −2.0% | −3.6% | −16.8% | −17.1% | −7.0% |
| 16 B, separate group and `u8` steps, table index group × 101 | +5.3% | +6.5% | +3.4% | +3.6% | −13.7% | −12.3% | −0.3% |
| same, index group × 128 (a shift) and an integer step update | +3.2% | +3.6% | +1.9% | +1.5% | −14.7% | −13.1% | −2.8% |
| same, `steps == 0` read without the table (a branch) | +30% | +18% | +8% | +8% | – | – | – |
| 16 B, `f64` shield, group derived from the index | +9.8% | +7.8% | +7.6% | +3.8% | – | – | – |
| 12 B, packed (16 B kept + `repr(packed(4))`) | +4.2% | +2.8% | +2.5% | +2.4% | −4.5% more | −5.6% more | −1.1% more |

(Rows from different sessions are each against their own interleaved 24 B or 16 B baseline; the 12 B row is against the kept 16 B layout.) The f32 shield was within about 1% of the kept layout on all cores and slower on one thread, so the exact layout wins. Splitting group and steps into two fields costs an extra add and multiply on the path to every shield read, which is what the single-index encoding removes. Deriving the group from the index (a branch-free count over group starts) keeps the stage 3 outcomes bit for bit, but costs more than the memory it saves. The 12-byte packed unit is another 4.5% on the corpus at 12 threads, but 2.4–4.2% slower on one thread, which is what WASM uses; deferred until there is a WASM benchmark.

### Accuracy

`validate fixtures/battles --runs 1000 --seeds 5`, default rules. Identical to stage 3, byte for byte:

| stratum (5 seeds) | winner | P(win) | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| all (99) | 99.0% | 99.0% | 98.4% | 0.936±0.001 | 98.0±0.5% | 0.2% | 17.0±0.3% | 0.527±0.001 | 0.977 | 0.679 | 90.7% |
| fight (14) | 92.9% | 92.9% | 88.4±0.2% | 0.927±0.002 | 97.7±0.5% | 0.2% | 17.0±0.3% | 0.527±0.001 | 0.838±0.000 | 0.679±0.002 | 90.7±0.4% |

New, `--teacher` (fight stratum, seed 1; rounds 2 and later, n = 50 side-rounds per stat). Each cell: mean relative error | value-weighted error | in 5–95% band | mean p:

| rounds 2+ | strength | hits |
|---|---|---|
| free-running (the per-round table) | 72% in band, p 0.43 | 78% in band, p 0.44 |
| teacher-forced | 3.5% \| 0.2% \| 74.0% \| 0.589 | 1.4% \| 0.1% \| 94.0% \| 0.754 |

Hits, which depend on composition and rapid fire only, are well calibrated once the drift is removed: 94% in a 90% band. Strength stays at 74% because of the per-ship bonuses: every certain side-round that misses its strength (5 of 20) misses upward by 0.9–5.4%, and none misses its hit count. This is the cleanest evidence yet that the remaining round-log error is missing data, not mechanics.

### Speed

Stage 3 engine (`9844b07`, which only adds the fodder scenario and the instant margin, neither in the hot loop) against stage 4 (`d476a37`), interleaved, load 10–17.

Cycles per process, min of 3:

| Workload | Stage 3 | Stage 4 | Change |
|---|---|---|---|
| small ×20,000, 1 thread | 459 M | 455 M | −0.7% |
| mid ×400, 1 thread | 689 M | 677 M | −1.8% |
| huge ×60, 1 thread | 1,166 M | 1,130 M | −3.2% |
| fodder ×24, 1 thread | 788 M | 759 M | −3.6% |
| fodder ×96, 12 threads | 5.11 G, 0.18 s | 4.07 G, 0.13 s | **−20.4%** |
| huge ×240, 12 threads | 5.74 G, 0.19 s | 5.19 G, 0.17 s | −9.7% |
| corpus `validate --runs 500`, 12 threads | 74.7 G, 2.57 s | 58.1 G, 1.96 s | **−22.3%** |

**Parallel efficiency** (cycles on 12 threads over cycles on 1 for the same runs; 1.0 is free): fodder ×96 1.65 → 1.34, huge ×240 1.24 → 1.15. Wall-clock speedup on 12 cores: fodder 4.4× → 6.0×, huge 6.2× → 6.8×.

**Full corpus at 12 threads:** `validate --runs 1000` takes 5.12 s and 147 G cycles at stage 3, 3.92 s and 118 G at stage 4 (min of 3 interleaved, −23% wall, −20% cycles). With `--seeds 5`: 26.4 s → 21.0 s.

`cargo bench`, criterion medians, 2 interleaved rounds (best, worst in brackets):

| Benchmark | Stage 3 engine | Stage 4 | Change |
|---|---|---|---|
| single/small | 5.64 µs [5.64] · 177k sims/s | 5.65 µs [5.67] · 177k sims/s | same (cycles −0.7%) |
| single/mid | 438 µs [443] · 2,283 sims/s | 432 µs [437] · 2,317 sims/s | −1.5% |
| single/huge (100k vs 100k) | 4.96 ms [4.98] · 202 sims/s | 4.81 ms [4.81] · 208 sims/s | −3.0% |
| single/fodder (new) | 8.35 ms [8.39] · 120 sims/s | 8.12 ms [8.12] · 123 sims/s | −2.8% |
| parallel/small (20,000 runs) | 16.0 ms [16.0] · 1.25M sims/s | 16.0 ms [16.1] · 1.25M sims/s | same |
| parallel/mid (2,000) | 112 ms [116] · 17.8k sims/s | 110 ms [112] · 18.2k sims/s | −2.3% |
| parallel/huge (1,000) | 801 ms [820] · 1,248 sims/s | 715 ms [719] · 1,399 sims/s | **−10.8%** |
| parallel/huge/100 | 83.5 ms [84.4] · 1,198 sims/s | 73.8 ms [74.2] · 1,355 sims/s | **−11.6%** |
| parallel/fodder (240, new) | 454 ms [458] · 529 sims/s | 357 ms [357] · 673 sims/s | **−21.4%** |
| prepare/huge | 898 ns [901] | 1,178 ns [1,189] | +280 ns once per battle (the shield tables) |

The two rounds agree within 1–2% on every row despite load 13–15. Single-thread criterion and per-process cycles agree. The parallel rows now show what stages 2 and 3 couldn't resolve: on all cores, huge runs 11% faster and fodder 21% faster.

### Tried and rejected

| Change | Result | Why rejected |
|---|---|---|
| Select-based shot kernel (#5), on the 16-byte layout | mid −17.8%, huge −1.8%, small +33%, fodder +24%, corpus at 12 threads +45% | Loses where the corpus spends its time |
| Same, dead-target test kept as a branch | mid −5.9%, huge +6.5%, fodder +35%, corpus +48% | Same |
| f32 shield, 16 bytes (#3, reviewer's) | within 1% of the kept layout on all cores, up to 2.7% slower on one thread | Inexact, and not faster |
| Separate group and `u8` steps fields | +1.5% to +3.6% on one thread | Extra arithmetic before every shield read |
| Group derived from the unit index (16 bytes, outcomes bit-identical to stage 3) | +3.8% to +9.8% on one thread | Counting group starts costs more than the memory saved |
| Reading the full shield without the table when no step is lost | +8% to +30% | A mispredicted branch per hit |
| 12-byte packed units | −4.5% more on the corpus at 12 threads, +2.4% to +4.2% on one thread | Deferred until a WASM benchmark decides the trade |
| Whole-percent explosion probability switch (#9) | one loss entry | Not worth a switch |
| Rebuild spread 9 (#10) | reviewer: in band 92.3% → 84.6% given real losses | Worse on the reviewer's own check |

### Next ideas

- **A WASM benchmark.** The browser runs one thread, so single-thread cycles are the number that matters there. It decides the 12-byte layout.
- **Per-unit effective stats in the fixtures**, still the top accuracy item. `--teacher` now shows it is what's left in the round logs: hits calibrate at 94%, strength misses only upward on accounts with per-ship bonuses.
- **Integer hull.** With integer stats and shield steps every hull is a multiple of 1/100; a fixed-point `u32` or `i64` hull would make the explosion test integer and the unit smaller still. It needs a separate path for float stats.
- **Fodder memory traffic.** Parallel efficiency on fodder is still 1.34: a dead-unit bitmap or per-type compaction during the round would cut the bytes each shot touches.

---

## Summary across stages

Accuracy is the fight stratum (14 real fights), `validate --runs 1000`, seed 1 for stage 1, mean of 5 seeds after. Speed rows come from different sessions on a shared machine, so compare within a row with care; the interleaved comparisons in each stage are the reliable ones.

| | Stage 1 (baseline) | Stage 2 (GPT-6.2-astra) | Stage 3 (Gemini 4 Neon) | Stage 4 (Fable 5.2) | Stage 5b (Opus 5.5) | Stage 5c (Fable 5.2, integrated) |
|---|---|---|---|---|---|---|
| score | 0.837 | 0.837±0.001 | 0.838±0.000 | 0.838±0.000 | 0.838±0.001 | 0.838±0.001 |
| loss-p, cov90 | 0.928, 98.1% | 0.928, 98.1% | 0.927, 97.7% | 0.927, 97.7% | 0.927, 98.1% | 0.927, 98.1% |
| rnd-p | 0.520 | 0.521 | 0.527 | 0.527 | 0.526 | 0.526 |
| round-1 absorbed in band, p | 64.3%, 0.477 | 64.3%, 0.477 | 82.1%, 0.571 | 82.1%, 0.571 | 85.7%, 0.559 (seed noise: stage 4 gives 85.7% at seeds 2 and 4) | 85.7%, 0.559 |
| rounds 2+ hits in band (teacher-forced) | – | – | – | 94.0% (new metric) | 94.0% | 94.0% |
| single/huge, criterion | 5.14 ms | 5.35 ms (5.60 for stage 1 code, same session) | 4.96 ms | 4.81 ms (4.96 for the stage 3 engine, same session) | 2.40 ms (8.95 for the stage 4 engine, same session, under load) | 2.45 ms (5.97 for the stage 4 engine, same session, under load) |
| huge ×60, 1 thread, cycles | – | 1.215 G (measured in stage 3) | 1.162 G | 1.130 G | 0.485 G (1.175 G for stage 4, same session) | 0.489 G (1.184 G for stage 4, same session) |
| corpus `validate --runs 1000`, 12 threads | 3.7 s quiet, 10.6 s contended | – | 5.12 s, 147 G cycles (re-measured in stage 4) | 3.92 s, 118 G cycles | 1.75 s, 41.3 G cycles (5.96 s, 124 G for stage 4, same session) | 1.87 s, 40.3 G cycles (6.26 s, 119 G for stage 4, same session) |
| what changed | engine, harness, benchmarks | correctness, per-round kills, multi-seed | shield steps, instant guard, compaction | instant margin, strict input, outcome-hash gate, 16-byte units | counted unit states, exact volley sampling, reference-engine distribution tests, property tests | review of both stage 5 branches: Opus's engine kept with a sampler fix, Gemini's rejected (inexact at `explode_below = 0`), its input checks and invariant tests ported |

## Stage 5b — Opus 5.5 mission

**Mission:** make it 100× faster, delete half the codebase, turn every fixed bug into a property test, and find the implicit invariants and prove them or find counterexamples. Branch `opus-xhigh`, measured 2026-12-03 on the shared machine (load average 10–20 during the runs). Baseline: stage 4, commit `4eb1b9a`.

**Short version:** the engine is now 1.3–4.8× faster on the scenarios and 3.0× on the corpus at 12 threads (`validate --seeds 5`: 39.2 s → 9.7 s), with the same outcome distribution, shown three ways below. Small battles got 7% slower. 100× is out of reach for an exact engine, and the reason is below. The codebase grew 15% instead of halving. 13 of the 16 fixed bugs are now property tests. Of 23 invariants, 21 are proved, 1 is tested without a counterexample, and 1 has a counterexample (in the stage 4 engine; the new one doesn't have it).

### Before numbers

Recorded first, with the stage 4 binaries. `validate fixtures/battles --runs 1000 --seeds 5` matches stage 4 exactly (fight stratum: score 0.838±0.000, loss-p 0.927±0.002, cov90 97.7±0.5%, rnd-p 0.527±0.001, P(rnd) 88.4±0.2%, rk-p 0.679±0.002, rk-cov 90.7±0.4%). That run took 39.2 s and 620 G cycles. The speed baseline is in the table below.

### Goal 1: speed

**What changed.** The engine no longer stores one entry per unit, and it no longer simulates a volley shot by shot.

1. **Counted state.** Each shot picks a uniformly random unit among those alive at the start of the round (RULES §3.3). So the outcome law depends only on the *multiset* of unit states in each group, not on which unit is which. A group's target slots are three runs. First come the `hit` units, which are in a non-fresh state and are the only ones stored. Then come the `dead` units, destroyed this round and only counted. Last come the fresh units (full hull and shield), which are all alike and also only counted. A hit moves a unit between runs. That relabels units but never changes what a uniform shot can hit. At the end of the round a unit whose hull was never touched goes back to the fresh count. Fodder that dies to its first hit never touches memory.
2. **Volleys drawn whole.** Each shot lands on a uniform slot and chains with a probability set only by the type it hit (RULES §3.6), whatever that unit's state. So the cells of a volley (target group × chains or not) are i.i.d. draws, and the volley ends at its `count`-th stop. Their counts are drawn exactly. A volley without rapid fire is a multinomial over groups. A volley with rapid fire uses one of two methods, picked by cost. Per unit: one geometric per unit for the chained shots, then two multinomials. By generation: a multinomial and a binomial per group, repeated until the chains die out. Target groups don't interact, so each group then takes its shots in one tight loop. Shots that always bounce off a group (or do no damage) are one binomial for what the living units absorb.
3. **The stop rule, exactly.** Rapid fire stops once the enemy side is wiped out. That only changes the shot count: the volley fired `count + (chained shots before the wiping shot)`. Given the cell counts, firing order is a uniformly random arrangement that ends with a stop. Each group lost its last unit at a known position in its own subsequence, so the wiping shot is the latest of those. `hits_until_wipe` draws the arrangement one position at a time, from whichever end is likely closer, until it finds that shot.
4. **Exact samplers** (`src/sample.rs`): BTPE and inversion binomials (Kachitvichyanukul and Schmeiser), inversion geometrics, and multinomials built from binomials. None of them uses a normal or Poisson approximation. Logarithms come from `libm`, a pure-Rust implementation, so a seed gives the same stream on every platform, WASM included. `libm` is the only new runtime dependency; `proptest` is a new dev-dependency.

**Speed.** Per-process cycles (`/usr/bin/time -l`), min of 5 interleaved trials, with the stage 4 binaries against the new ones. The workloads are the stage 4 set: `obs --serial` small ×20,000, mid ×400, huge ×60, fodder ×24; 12 threads fodder ×96, huge ×240; and the corpus `validate --runs 500`.

| workload | stage 4 | stage 5b | speedup | wall, min |
|---|---|---|---|---|
| small, 1 thread | 0.465 G | 0.499 G | **0.93×** (7% slower) | 0.13 → 0.13 s |
| mid, 1 thread | 0.687 G | 0.541 G | 1.27× | 0.18 → 0.15 s |
| huge, 1 thread | 1.175 G | 0.485 G | 2.42× | 0.35 → 0.13 s |
| fodder, 1 thread | 0.792 G | 0.193 G | 4.10× | 0.21 → 0.05 s |
| fodder, 12 threads | 4.134 G | 0.864 G | 4.78× | 0.21 → 0.04 s |
| huge, 12 threads | 5.294 G | 2.062 G | 2.57× | 0.22 → 0.09 s |
| corpus, 12 threads | 60.40 G | 20.27 G | **2.98×** | 3.05 → 0.94 s |
| corpus, 5 seeds × 1000 runs | 620 G | 205 G | 3.02× | 39.2 → 9.7 s |

Criterion (`cargo bench`, the stage 4 source built from `git archive` next to the new one, run alternately, second round): single/small 7.07 → 7.20 µs, single/mid 527 → 404 µs, single/huge 8.95 → 2.40 ms, single/fodder 14.0 → 2.31 ms; parallel/small 22.2 → 23.1 ms, parallel/mid 155 → 128 ms, parallel/huge 1.03 s → 418 ms, parallel/huge/100 106 → 39.9 ms, parallel/fodder 514 → 110 ms; prepare/huge 1.42 → 1.86 µs (the volley table now precomputes each pair's hit on a fresh unit). The baseline's single/huge and single/fodder ran under heavy load: stage 4 measured 4.81 ms for huge on a quieter machine. The first round was worse still (parallel/small read 22 ms for the old engine and 48 ms for the new one in back-to-back runs, 23 ms in the second round), so the cycle counts above are the numbers to trust.

**Why not 100×.** The profile of the corpus run puts 85% of the time in `take_shots`, the loop that applies one group's share of a volley shot by shot. That work can't be batched exactly. A hit on a unit that survives changes its hull and shield, and the next hit's effect depends on that state. Explosions roll on the exact hull. A shot at a slot destroyed earlier in the round is wasted, but which slots are dead depends on the shots before it. Every exact method I found is at least linear in the hits on living units, or in kills. The counted state already skips memory traffic for fodder and dead slots, and volley sampling already skips the per-shot target lookup and rapid-fire draw. What's left is about 6 cycles per shot on fodder and 15 on ships that take several hits. 100× would need an approximate mode (for example, fluid hull damage per group). Approximate modes are allowed only behind a flag and wouldn't count toward the goal, so I didn't build one.

**Small battles are 7% slower.** The fixed cost of sampling a volley (setting up the binomials, one logarithm per rapid-fire unit, the wipe walk) is a larger share of a 2,000-shot battle. The corpus doesn't spend its time there.

**Outcome hashes changed, distributions didn't.** 25 of the 28 pinned hashes changed (the three instant-battle hashes are identical) because the RNG is drawn in a different order. That this changes nothing else is shown three ways:

1. *An oracle.* `tests/common/reference.rs` is the stage 1–4 per-unit engine, written plainly from the public API. `tests/outcome_hash.rs` pins it to the stage 4 hashes, so it reproduces all 28 of them bit for bit.
2. *Distribution tests.* `tests/distribution.rs` runs the production engine and the reference with independent seeds on 37 battles: 13 aimed at each part of the sampler (fodder, chains, wipes mid-chain and at the end of a volley, bounces, zero-damage shooters, every open-rule variant, draws) and 24 random ones. It runs a two-sample chi-square on each of 1,510 outcome fields (winner, rounds, kills and rebuilds per type, per-round kills, and each side's hits, strength and absorbed in rounds 1–3). In CI (3,000 or 1,000 runs per battle) the smallest p-value is 1.0e-3. At 25× the runs (`-- --ignored`) it is 5.8e-5; with 1,510 fields, a value that small or smaller happens about 8% of the time by chance alone. Mutation checks: an off-by-one in the forward wipe walk, stop probability +2%, fresh-unit explosion chance −3% and bounce absorption +1% each fail the test (p < 1e-6). An off-by-one in the backward wipe walk didn't, so the wipe walk also has a brute-force unit test (below).
3. *The corpus.* `validate --runs 1000 --seeds 5` stays within Monte Carlo noise of the stage 4 numbers on every headline column (table below). So do the six open-rule variants (`--bounce current`, `--explosion hull`, `--shield-step off`, `--rf-living off`, `--integer-stats off`, `--instant off`), at 3 seeds each.

The unit tests in `src/engine.rs` compare the two sampling methods for rapid-fire volleys with a shot-by-shot simulation, cell by cell, and the wipe walk with a brute-force shuffle. They catch every mutation tried: either method's weights taken from living units instead of slots, a 3% error in the stop probability, a 1% error in the continuation chance, an off-by-one in either walk direction, and a last shot not forced to be a stop. `src/sample.rs` tests each sampler against its exact PMF.

**Exactness caveats.** Probabilities are `f64`, so a rapid-fire continuation is (n − 1)/n to 2⁻⁵³ (stage 4 used a `u64` threshold, an equally fine grid). Under float stats, absorbed totals are summed in a different order, so they differ in the last bits. BTPE's acceptance test is computed in floating point. None of this is measurable at any run count used here.

Fight stratum, mean ± sd over seeds 1–5:

| | score | loss-p | cov90 | rnd-p | P(rnd) | rk-p | rk-cov |
|---|---|---|---|---|---|---|---|
| stage 4 | 0.838±0.000 | 0.927±0.002 | 97.7±0.5% | 0.527±0.001 | 88.4±0.2% | 0.679±0.002 | 90.7±0.4% |
| stage 5b | 0.838±0.001 | 0.927±0.001 | 98.1±1.0% | 0.526±0.003 | 88.3±0.2% | 0.679±0.003 | 90.3±0.2% |

Winner and rounds-in-range are identical (92.9%, 100%). Seed 1's round-1 absorbed in-band share moved from 82.1% to 85.7%, which is one battle-round. The stage 4 engine itself gives 85.7% at seeds 2 and 4 and 82.1% at seeds 3 and 5.

**Tried and rejected:**

| Idea | Result |
|---|---|
| Counted state with per-shot dispatch, no volley sampling (two versions) | Corpus at 12 threads −13% cycles, −26% wall, from not touching dead and fresh units. But on one thread small was +53%, mid +14%, huge −6%, fodder −2%: the per-shot work stayed, plus a slot lookup. Superseded by volley sampling |
| Wipe walk from the end only | Corpus at 12 threads 27.7 G cycles against 20.4 G for the walk from the likelier end: a wipe early in a long volley walked back over most of it |
| Geometric skipping on mostly dead fodder (kill to kill below 1/8 fresh) | Fodder +5%, corpus +3.4%. The logarithm per kill costs more than the wasted shots it skips |
| GPT's partial diff: split the per-unit array into a `u32` slot and an `f64` hull with a dead marker | Not applied. It optimises the per-unit engine this stage replaces, and it keeps the `(group × 128) as u32` packing that wraps (counterexample I21) |
| A negative-binomial sampler (gamma–Poisson) instead of one geometric per rapid-fire unit | Not tried. It would recover part of the small-battle regression (about 6% of small's time is those logarithms), but it adds two more samplers that would each need exactness tests |

### Goal 2: delete half the codebase

Not achieved. The production code (`src/`, `build.rs`, `benches/`, not counting in-file unit tests) went from 3,561 lines to 4,105 (+15%): the engine grew from 939 to 1,273 lines, plus 214 lines of samplers. A dead-code scan of every public function and field found one function nobody calls (`UnitStats::total_cost`, deleted) and three unit fields nothing reads (`cargo`, `speed`, `fuel`). I kept those three: they are public data API documenting `data/units.toml`, and deleting them saves 10 lines. The rest of the old engine (per-unit array, rapid-fire threshold table, compaction, shot kernel) was replaced, not deleted. `validate.rs` is 1,381 lines, 38% of the code, and it is the protected harness; its functions are distinct reports, not duplicates. Halving the code would mean deleting the harness, the tests or features the spec requires. That is outside the mission's "truly dead, duplicated or over-engineered".

### Goal 3: every fixed bug as a property test

`tests/properties.rs` (proptest, fixed seed, no persistence files), `src/engine.rs` unit tests, and `tools/test_anonymize.py`. "Catches" means the property fails when the bug is put back.

Sixteen bugs were fixed in stages 2–4 and the git log. Thirteen are now property tests, one has an example-based test (it is an exit code), and two aren't converted (below).

| Bug | Property | Catches the bug? |
|---|---|---|
| Stage 2 #1: anonymizer passes fields through | `PlantedSecretsTest`: 2,000 random records, with a name or coordinates planted anywhere (as a key, a value, or in place of a number); none reaches the fixture | Yes: the pre-fix anonymizer leaks on case 0 |
| Stage 2 #2: tech rounding (114 instead of 115) | `tech_scaling_is_exact`: every unit, whole percents −100–1000 per stat, against integer arithmetic | Yes: the old formula fails (light fighter at +394%) |
| Stage 2 #3, stage 3 #1, stage 4 #1: instant calculation awards impossible wins (3 bugs) | `instant_winners_win_when_simulated`: 256 random battles at the guard's edges (a few tough or many harmless units against up to 3,000); whenever instant calculation names a winner, 8 full simulations all agree. `the_instant_property_holds_on_the_old_counterexamples` adds the five historical counterexamples | Yes: both fail with the guards removed (stage 1) and with the 10⁴ shot margin reverted (stage 3). The destroyability check and the bouncing-shooter filter, reverted *alone*, aren't caught, because the shot margin masks them: the guards overlap |
| Stage 2 #4: synthetic round logs followed `--instant` | `synthetic_round_logs_are_recognised_from_the_report`: random reports of four kinds through the `validate` binary; the "not compared" count matches the placeholders under `--instant` default, `off` and `1` | Yes: recognition tied to the simulated instant fails |
| Stage 2 #5: counts wrap | `counts_never_wrap`: counts near `u64::MAX`, duplicated types | Yes: a side total that wraps fails |
| Stage 2 #6: a missile fails the battle | `missiles_are_skipped_and_unknown_ids_fail`: every id 0–999 | Yes: without the missile skip, id 502 fails |
| Stage 2 #7: `validate` succeeds on zero battles | `validate_fails_when_no_battle_is_selected` (an empty directory, and `--only` matching nothing): example-based | — |
| Stage 3 #2: debris loses a point | `debris_and_moon_chance_are_exact`: random losses, every whole share, against `u128` arithmetic | Yes: the unsnapped share fails |
| Stage 3 #3: invalid inputs panic or invert rules | `invalid_inputs_are_errors`: tech, `explode_below`, instant ratio and repair from valid and invalid sets; errors exactly when invalid, and valid inputs simulate with the invariants intact | Yes: dropping the `explode_below` check or the `repair_pct` check fails |
| Stage 4 #2: typos give confident answers | `misspelled_keys_are_rejected` (any one-letter insertion into any key), `obs_rejects_seeds_that_are_not_numbers` | Yes: without `deny_unknown_fields`, a misspelled key gets through (the seed check wasn't mutated) |
| Stage 4 #3: the shield drifts by an ulp | `shield_steps_are_exact`: table entries exact when whole, monotone, 0 at 100 steps | Yes: the running subtraction fails |
| `53c99c8`: `obs` panics on a closed pipe | `obs_ends_quietly_on_a_closed_pipe`: random scenario, runs and seed, with the reader gone before the output | Yes: `print!` in place of the checked write panics |

The same files guard changes that weren't bugs. Tracing and reuse leave outcomes alone (stage 2 #9, #11): `reused_and_traced_simulators_match_fresh_ones`. Shield steps are floored, not rounded (stage 4's mutation test): `shield_steps_are_exact`, which catches it. Without rapid fire, every unit fires once (stage 2 #10): I6. Determinism: `a_seed_gives_one_outcome`. Stage 5b's own risks are covered by `chain_counts_match_shot_by_shot_volleys`, `wipe_fix_up_matches_brute_force` and `production_engine_has_the_reference_distribution` (goal 1).

Not converted: stage 3 #4 (unreached rounds count as misses in the headline) and #5 (cost-weighted rebuild error). They define metrics inside `validate`'s report. A property would need a second implementation of the same metric to compare with, so it would be circular.

### Goal 4: invariants

Proved means a complete argument here, or exhaustive checking over the stated domain. Tested means a property test with no counterexample found. I9 and I10 are also `debug_assert`s, so every debug test run checks them.

| # | Invariant | Status |
|---|---|---|
| I1 | `killed[g] ≤ count[g]` | **Proved**: `alive` starts at `count` and only drops on the death of a living unit, and `take_shots` stops at 0. Tested |
| I2 | `repaired ≤ killed`, and only for the defender's defenses | **Proved**: the per-unit path counts at most `lost` successes; the percentage path is `.min(lost)`; `repairs` skips other groups. Tested |
| I3 | The winner is the side with survivors (draw if both or neither) | **Proved** by the `match` on the live counters in `fight`, and the empty and instant branches. Tested |
| I4 | `rounds ≤ max_rounds`, one stats entry per round, and an early end only on a wipe-out | **Proved** from the loop's exits. Tested |
| I5 | Per-round kills sum to the kills | **Proved**: round r records `start_r − alive_r`, and `start_{r+1} = alive_r`, so the sum telescopes. Tested |
| I6 | Every living unit fires at least once a round; exactly once with no rapid fire | **Proved**: every unit fires its first shot (counted even after a wipe), and only chains add shots. Tested |
| I7 | Strength is shots × whole damage, exact below 2⁵³ | **Proved**: damage is floored, and products and sums of integers below 2⁵³ are exact |
| I8 | Absorbed ≤ the other side's strength, bit for bit | **Proved**: each term absorbed is at most its shot's damage (a bounce or a full absorb is the damage; a hull hit is the shield, which is less). The batched terms (fresh hits × fresh absorbed, living-hits binomial × damage) are bounded the same way, and post-wipe shots absorb nothing. Rounding is monotone and the bound is an integer sum below 2⁵³, so the float sum can't exceed it. Tested with exact `<=` |
| I9 | Within a round: `hit + dead ≤ start`, `alive + dead = start`, `hit ≤ alive`, so `units[i]` never goes out of bounds | **Proved** by induction over shots: a fresh unit joining the hit run needs a fresh slot (`slot ≥ hit + dead`); a death moves one unit to the dead run. `debug_assert` |
| I10 | Shield steps stay in 0–100 (the table mask is a no-op) | **Proved**: steps start at 0, become 100 on a hull hit, and grow by `min(lost, 100 − steps)`. `debug_assert` |
| I11 | `below(n) < n`; bias at most n/2⁶⁴ per value | **Proved**: ⌊x n / 2⁶⁴⌋ ≤ (2⁶⁴ − 1) n / 2⁶⁴ < n, and each value has ⌊2⁶⁴/n⌋ or ⌈2⁶⁴/n⌉ preimages |
| I12 | The geometric sampler never takes log 0 | **Proved**: `1 − next_f64()` lies in [2⁻⁵³, 1] |
| I13 | Binomial ∈ [0, n]; multinomial conserves n | **Proved**: BTPE rejects y < 0 and y > n; the inversion walk can't return x > n, because the PMF recurrence hits 0 at n + 1, and it restarts past 110; the flip returns n − k with k ≤ n; the multinomial's last positive cell takes the remainder. Tested against the PMFs |
| I14 | Debris is a whole number for whole-percent shares, so debris and moon chance are exact | **Proved**: every unit cost is a multiple of 100 (`every_cost_is_a_multiple_of_100`), so killed × cost × pct / 100 is an integer below 2⁵³. Tested against `u128`. Shares that aren't whole percents are applied as `x × share`, which is inexact by design |
| I15 | Tech scaling is exact for whole percentages | **Proved** by exhaustion over 0–1000% on four units (`tests/engine.rs`), and tested on every unit from −100% to 1000% |
| I16 | Shield table: exact maximum at 0 steps, 0 at 100, monotone, and exact whenever the value is whole | **Proved**: one correctly rounded division of an exact product for whole shields, and monotone rounding for fractional ones. Tested |
| I17 | Step loss is ⌊damage × 100 / shield⌋ exactly, for whole stats up to 7·10¹³ | **Proved**: a non-integer quotient is at least 1/shield from an integer, which is more than its ulp in that range. Tested |
| I18 | Determinism: a seed gives one outcome on any thread count; tracing and reuse change nothing | **Proved**: run i always uses `Rng::for_run(seed, i)`; the trace only reads counters; `reset` re-initialises every counter, and stored units are written before they are read. Tested |
| I19 | The counted-state engine with volley sampling has the per-unit engine's outcome law | **Proved** by the argument in goal 1 (exchangeability; i.i.d. cells; independent groups given the counts; the exact arrangement walk), up to the float caveats. Tested three ways |
| I20 | A winner named by instant calculation wins the simulated battle | **Tested** (256 random battles plus 5 historical ones), no counterexample. Not a theorem: random targeting can in principle spare a unit for six rounds. The 10⁴ shot margin makes that very unlikely, but it is not impossible |
| I21 | Stage 4's unit slot `(group × 128) as u32` names the right group | **Counterexample**: it wraps from 2²⁵ groups on one side (for example 1.35 million ACS fleets of 25 types), so units land in the wrong group. Not run, since it needs more than 3 GB; the truncating cast is the proof. The new engine packs nothing |
| I22 | Multinomial cell probabilities are in [0, 1] | **Proved** for whole weights (slot counts: the suffix sums are exact). Rapid-fire weights aren't whole, so suffix sums can round by about 1e-16; `.min(1.0)` keeps them probabilities |
| I23 | The wipe walk always finds the wiping shot | **Proved**: it runs only when a side that was alive before the volley is dead after it, so some group has `wiped_at > 0`; every draw lands in a cell because the pool is the cells' sum |

---

## Stage 5c — Fable 5.2 review and integration

**Branch** `stage5-integrate`, from stage 4 (`4eb1b9a`). **Commits:** the four of stage 5b (`1514e6a`, `431fb7f`, `4acc183`, `f815d75`, cherry-picked unchanged), then `f0581a0` (sampler fix), `dff0ce9` (input checks), `22cd297` (invariant tests), `52b5a3c` (distribution test), plus this log. Measured 2026-12-03 on the same machine, shared again (load average 15–27).

Two models did the stage 5 mission independently, each on its own branch from stage 4: Gemini 4 Neon on `gemini-xhigh` (its report is that branch's `docs/PERF.md`, "Stage 5 — Gemini 4 mission") and Opus 5.5 on `opus-xhigh` (stage 5b above). Both replaced the per-unit engine with a batched one and called it exact. This stage checks both claims, picks what to keep and integrates it.

**Short version.** This branch carries Opus's engine with one sampler bug fixed, Opus's tests, and from Gemini's branch two input checks, its invariant tests and its list of counterexamples. Against stage 4 it is 2.4–4.9× faster on big fights and 2.9× on the corpus, 8% slower on small battles, with the same accuracy. Gemini's engine is 6–36× faster and its speed claims reproduce, but it is not exact as shipped: with `explode_below = 0`, a setting the engine accepts, it keeps destroyed units alive and can panic. Its engine is also three times the code with almost no comments, and its random streams depend on the platform's math library. It is the design to port next, not the code to merge now.

### Verdicts on the claims

| Claim | Verdict | Evidence |
|---|---|---|
| Gemini: the engine is exact ("zero approximation") | **False as shipped.** Holds on every battle tested under the default rules and the six open-rule variants | With `explode_below = 0`: 3 of 24 edge battles panic (index out of bounds) and 2 give wrong outcomes at z up to 101 (*The two bugs*, below). Elsewhere: 0 of 12,253 two-sample tests on 69 battles fall below the Bonferroni level |
| Gemini: 6–35× on big fights, 20× on the corpus | **Reproduced** | Cycles, min of 5 interleaved: huge 6.2×, fodder 29–36×, corpus 19.6–20.0×, mid 1.65×, small 0.99× (*Speed*). The corpus figure includes its harness changes (battles evaluated side by side, no thread hand-off for trivial battles), which matter only because its engine is that fast |
| Gemini: exact samplers | **Holds** | Its samplers, lifted out and tested alone: binomial (19 parameter sets), Poisson (8), negative binomial (7), beta-binomial (5) and hypergeometric (5) by chi-square against the exact PMF at 1–4 × 10⁷ draws; occupancy (17 sizes), occupied-bin count (15) and uniform multinomial (7) against brute force. No failure |
| Gemini: equivalence "proved" by a property test | **Weak** | The test compares means only (a wrong variance passes), on 6 battles, 1,000–1,200 runs, at 4.5 sd. It didn't see the bug above. The integrated distribution test does (p = 2.5e-34) |
| Gemini: nothing broken | **Not quite** | fmt, clippy, tests, WASM and the anonymizer tests pass. But the lib.rs doctest was deleted, `version_matches_cargo` now compares a constant with itself, and nearly every doc comment is gone (the 2,212-line engine has 7 comment lines; stage 4's 939 lines had 122). The samplers call `ln`, `exp`, `ln_1p`, `powf` or `powi` on 23 lines; std documents their precision as varying by platform and Rust version, so a seed can give different outcomes on macOS, Linux and WASM, and the outcome hashes were pinned on macOS |
| Gemini: 16% of the non-engine code deleted | **Mostly comments** | 416 lines less, 198 of them code. The rest is doc comments on public types, which this repo relies on to point at `docs/RULES.md` |
| Opus: the engine is exact | **False as shipped, by one sampler bug; exact after a one-line fix** | BTPE's left tail doubled P(X = 0) where n p is just above 10 (*The two bugs*). Everything else held: the argument was re-derived line by line, and 0 of 12,257 two-sample tests plus 0 of 1,504 edge-rule tests are flagged |
| Opus: 2.4–4.8×, 3.0× on the corpus, small 7% slower | **Reproduced** | huge 2.42×, fodder 4.2–4.8×, corpus 2.95–2.99×, mid 1.29×, small 0.92× |
| Opus: distribution tests catch mistakes | **Holds, with one gap closed here** | Its test fails Gemini's engine, a real mutant, but only once a battle with exact-zero hulls and `explode_below = 0` was added. It also only ran battles of up to 60 units a type, so volleys counted by generation never ran end to end; four larger battles do that now |
| Both: accuracy unchanged on the corpus | **True, and weak evidence** | Every headline column matches within seed noise for both engines. But only 14 battles fight, and the corpus can't see either bug above. One printed number does move: see *Accuracy* |

### How exactness was checked

1. **Reading the samplers and the engine code.** Opus's argument holds as written: a volley's cells (target group × chains or not) are i.i.d. draws that end at the `count`-th stop, so the chained shots are negative binomial and each kind splits multinomially; given the counts, firing order is a uniform arrangement ending in a stop, independent of which slots were hit, so the wipe walk may be drawn after the groups took their shots; the hits fired are `count` plus the chained shots strictly before the wiping one. Gemini's design holds too where it was read (about three quarters of the engine): the alive-shots bound, the beta-binomial and hypergeometric split of a batch that might wipe the enemy, the endgame's geometric skipping over dead targets, and Poissonized occupancy are all correct in distribution. The bug is in a shortcut, not in the statistics.
2. **Samplers against exact laws**, in the table above. This is what found Opus's bug: battle-level tests can't see an error of 4e-5.
3. **A battle-level battery against the stage 4 engine.** 69 battles: 27 aimed at rapid-fire chains, the wipe-out stop from 3 shooters to 3,000, a deathstar's 1,250-shot chains, partial shield steps, bounces, dozens of hits a unit, explosion thresholds, ACS with mixed tech, fodder at three shots-per-target ratios, zero-damage shooters, sizes around each engine's internal thresholds, and the four scenarios; plus 42 open-rule variants (no steps, float stats, both, hull-only explosions, current-shield bounce, rapid fire on dead targets). 12,000 to 1,600,000 runs per engine per battle, independent seeds. Every outcome field (winner, rounds, kills and rebuilds per type, and per round each side's hits, strength and absorbed and the kills per type) gets a mean z-test, a variance z-test and a chi-square on its shape; six random projections of all fields and six products of field pairs get a KS test, to catch a wrong joint law behind right marginals. About 12,250 tests per pair of engines, so the Bonferroni level is 4.1e-6.

   | Compared with stage 4 | Tests | Smallest p | Below 4.1e-6 |
   |---|---|---|---|
   | stage 4 again, other seed (the null) | 12,271 | 1.1e-4 | 0 |
   | Opus as shipped | 12,257 | 5.5e-6 | 0 |
   | Gemini as shipped | 12,253 | 8.8e-5 | 0 |
   | this branch (against the second stage 4 sample) | 12,277 | 3.8e-4 | 0 |

   Opus's 5.5e-6 is one field's variance, and the stage 4 sample is the outlier there: its sd is 3.821, against 3.862 in the second stage 4 sample, 3.877 for Opus and 3.860 for Gemini; against the second sample the same battle's smallest p is 0.015. A first pass flagged absorbed totals in both engines at p = 0. That was an artefact: with shield steps a broken shield leaves a fractional remainder, so absorbed is a float sum whose last bits depend on the order of the shots, and exact ties fell on both sides of a bin edge. Rounding to 1e-6, as the repo's own test does, removed all of them.
4. **Edge rules.** 24 battles at 0% tech, where exact coincidences are common (damage equal to a shield, damage exactly 1% of a shield, hulls landing exactly on 0 or on the explosion threshold), under `explode_below` 0, 0.5 and 1, one round only, rapid-fire overrides, and the open-rule variants: 1,504 mean and variance tests per engine. Stage 4 against itself, Opus and this branch: none beyond 4.5 sd. Gemini: five battles fail, all with `explode_below = 0`.
5. **The repo's own tests at 25× the runs** (`cargo test --release --test distribution -- --ignored`): 41 battles, 1,675 fields, smallest p 5.8e-5, which a correct engine gives about one time in ten.
6. **The corpus, for rare events.** For every group of the 14 fights, the share of runs in which any unit dies and in which all die, 4,000 runs per engine: no difference between stage 4, this branch and Gemini's engine. Seven groups lose a unit in 0.02–0.8% of runs, in every engine alike.

### The two bugs

**Gemini: a hull that lands exactly on zero.** `resolve_multi_hits` skips over the hits that can't trigger an explosion roll: `jump = min(hits, floor((hull − threshold) / damage))`, and if no hit is left after the jump it returns the unit alive. With `explode_below = 0` the threshold is 0, so the jump can leave a hull of exactly 0, which the per-unit engine destroys (`hull <= 0`). The unit stays "alive"; the tail compaction then drops it from the array without lowering the group's live count, so the group keeps a unit that nothing can hit. 1,300 light fighters against 30 probes and 170 large shield domes at 0% tech, six rounds: 29.50 probes destroyed on average, where the per-unit engine and this branch destroy all 30 in every run (z = 101). In a mixed battle with float stats the attacker should always win and draws 5.2% of the time. In three others the stale count indexes an empty bucket list and the run panics (`index out of bounds: the len is 0 but the index is 18446744073709551615`). `check_rules` accepts `explode_below` anywhere in 0..=1, and 0 means "no explosions", a variant someone will try. The default 0.7 is safe: there the jump stops at a hull at or above the threshold, which is alive in both engines.

**Opus: BTPE's left tail.** The binomial sampler's left exponential tail proposes x below 0 and must reject it. The code cast x to `i64`, which rounds toward zero, so every x in (−1, 0) became a proposal for 0 and was accepted like one. P(X = 0) doubled: at n = 1000, p = 0.0101, 31,226 zeros in 4 × 10⁸ draws against 15,609 expected (z = +125); at n = 200, p = 0.051, 22,500 against 11,358. The error is at most e⁻¹⁰ = 4.5e-5 per draw and only where n p is just above 10; at n p = 20 it is below 1e-8. Fixed by flooring (`f0581a0`), with a test that counts the zeros; the fixed sampler passes 21 parameter sets at 4 × 10⁷ draws each. No pinned outcome hash moved.

### Kept and rejected

| From | What | Decision | Why |
|---|---|---|---|
| Opus | Engine: counted unit states, volleys drawn whole, the wipe walk (`src/engine.rs`, `src/sample.rs`) | **Kept**, with the BTPE fix | The only engine whose exactness could be checked end to end: the hot path is short enough to read whole, and every test above passes. 2,000 lines with its samplers and unit tests, against 3,101 for Gemini's |
| Opus | The stage 4 engine as an oracle (`tests/common/reference.rs`, pinned to the stage 4 hashes), `tests/distribution.rs`, `tests/properties.rs`, the anonymizer property test | **Kept** | The oracle is the per-unit engine, bit for bit. The distribution test compares laws, not means |
| Opus | `libm` for logarithms | **Kept** | One stream on every platform (AGENTS.md, determinism) |
| Opus | `UnitStats::total_cost` deleted | **Kept** | Nothing calls it |
| Gemini | Engine: buckets of identical units, Poissonized occupancy, batched rapid fire (`src/engine.rs`, `src/rng.rs`) | **Rejected as shipped** | Not exact in the valid rule space, and it can panic; about a quarter of it is still unread, and the one function read most closely held the bug. Uncommented, and platform-dependent. Its speed is real: see *Next ideas* |
| Gemini | Reject tech that overflows a stat (its I15) | **Kept** (`dff0ce9`) | `Tech::new(1e308, …)` passed the range check and put NaN in the shield table |
| Gemini | Its counterexample CE2: unchecked `Universe` settings | **Fixed here** (`dff0ce9`) | A NaN debris share gave NaN debris; zero debris per moon point gave the full moon chance for one light fighter. Now `InvalidInput`. Gemini documented it and left it |
| Gemini | Invariant tests and the counterexample test | **Kept, ported** (`22cd297`, `tests/invariants.rs`) | They cover what `tests/properties.rs` doesn't: up to 700 units a type, ACS, `max_rounds` 1–6, symmetry between the sides, both rebuild regimes, the data tables. `explode_below` now includes 0 and 1 |
| Gemini | The rest of its `tests/properties.rs` (the bug-by-bug tests, a second oracle) | **Not taken** | They overlap Opus's, which are proptest-based and were each checked by putting the bug back |
| Gemini | Battles evaluated side by side in `validate` | **Rejected** (re-measured) | Output byte-identical, but with this engine the corpus goes from 40.7 to 39.8 G cycles and 1.99 to 1.91 s (min of 4): the big fights dominate and already use every core |
| Gemini | No thread hand-off for trivial battles in `mc::run` | **Rejected** (re-measured) | 40.8 → 40.4 G cycles, wall time unchanged |
| Gemini | Comments stripped from eight files; `LeftJson` and four unused `BattleJson` fields deleted; `validate.rs` deduplicated (−165 lines) | **Rejected** | The comments are the link from code to `docs/RULES.md`. The JSON fields are public API that documents the fixture format, like the `cargo`, `speed` and `fuel` stats Opus kept. The `validate` refactor is tangled with the comment removal, and 94 lines of code aren't worth re-verifying the protected harness |
| New | `tests/distribution.rs`: four larger battles, `explode_below` 0 and 1 among the rule variants | **Added** (`52b5a3c`) | Closes the two gaps in the verdict table. Checked against a real mutant: Gemini's engine fails it |

Goal 2 of the mission (delete half the codebase) stays unmet on every branch. Production code (`src/`, `build.rs`, `benches/`) is 3,676 lines at stage 4 and 4,627 here; tests went from 837 lines and 38 test functions to 3,037 and 73.

### Accuracy

`validate fixtures/battles --runs 1000 --seeds 5`, default rules, stage 4 against this branch (identical to Opus's as shipped: the sampler fix changes no corpus stream at these seeds):

| stratum (seeds 1–5) | winner | P(win) | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---|---|---|---|---|---|---|---|---|---|---|
| all (99), stage 4 | 99.0% | 99.0% | 98.4±0.0% | 0.936±0.001 | 98.0±0.5% | 0.2% | 17.0±0.3% | 0.527±0.001 | 0.977±0.000 | 0.679±0.002 | 90.7±0.4% |
| all (99), stage 5c | 99.0% | 99.0% | 98.3±0.0% | 0.936±0.000 | 98.3±0.8% | 0.2% | 17.0±0.3% | 0.526±0.003 | 0.977±0.000 | 0.679±0.003 | 90.3±0.2% |
| fight (14), stage 4 | 92.9% | 92.9% | 88.4±0.2% | 0.927±0.002 | 97.7±0.5% | 0.2% | 17.0±0.3% | 0.527±0.001 | 0.838±0.000 | 0.679±0.002 | 90.7±0.4% |
| fight (14), stage 5c | 92.9% | 92.9% | 88.3±0.2% | 0.927±0.001 | 98.1±1.0% | 0.2% | 17.0±0.3% | 0.526±0.003 | 0.838±0.001 | 0.679±0.003 | 90.3±0.2% |

rnd-in is 100% and pct 0.499 in every row. The outcomes are no longer byte-identical to stage 4 (the RNG is drawn in another order), so "the same" means within seed noise. To check that the 0.4-point gap in rk-cov is noise, both engines also ran seeds 6–15: fight stratum, stage 4 against stage 5c, loss-p 0.926±0.001 and 0.927±0.001, cov90 98.3±0.6% and 98.3±0.6%, rnd-p 0.527±0.002 and 0.526±0.003, score 0.838±0.001 and 0.838±0.001, rk-p 0.679±0.002 and 0.679±0.003, rk-cov 90.4±0.2% and 90.4±0.3%. Stage 4's own rk-cov moves from 90.7 to 90.4 between the two sets of seeds.

Post-battle, seed 1: moon chance 16/16; rebuild n=53, cost-weighted error 6.7% (6.6%), 94.3% in band, p 0.596 (0.600); the rebuild rule given the real losses is unchanged, as it must be (it doesn't use the engine).

**One printed number is fragile, in every engine.** "Lost resources per side" reads n=25, error 9.4% at stage 4, seed 1, and n=26, error 55.4% here. It is not a regression. A side that lost nothing in the report loses one unit in about 0.1% of simulated runs; when that happens in any of the 1,000 runs the side enters the list with a relative error of its mean loss over 1. Stage 4 itself prints n=26 at 7 of seeds 1–12, with errors of 55% to 194%, and this branch prints n=25 and 9.4% at seed 5. The same event moves the headline's loss-n between 102 and 106. Neither branch's report mentions it. The line needs a value-weighted error, like the rebuild line got in stage 3.

### Speed

Cycles per process (`/usr/bin/time -l`), min of 5 interleaved trials, the stage 4 workloads, load 20–27. The last two columns are the branches as shipped, for the verdicts above.

| Workload | Stage 4 | Stage 5c | Speedup | Wall, min | Opus as shipped | Gemini as shipped |
|---|---|---|---|---|---|---|
| small ×20,000, 1 thread | 462 M | 502 M | **0.92×** (8% slower) | 0.12 → 0.14 s | 504 M, 0.92× | 469 M, 0.99× |
| mid ×400, 1 thread | 692 M | 544 M | 1.27× | 0.19 → 0.16 s | 535 M, 1.29× | 420 M, 1.65× |
| huge ×60, 1 thread | 1,184 M | 489 M | 2.42× | 0.36 → 0.14 s | 489 M, 2.42× | 191 M, 6.20× |
| fodder ×24, 1 thread | 804 M | 195 M | 4.13× | 0.23 → 0.05 s | 192 M, 4.18× | 27.7 M, 29.0× |
| fodder ×96, 12 threads | 4,167 M | 854 M | 4.88× | 0.22 → 0.03 s | 863 M, 4.83× | 116 M, 35.9× |
| huge ×240, 12 threads | 4,971 M | 2,107 M | 2.36× | 0.26 → 0.09 s | 2,101 M, 2.37× | 806 M, 6.16× |
| corpus `validate --runs 500`, 12 threads | 61.2 G | 20.4 G | 2.99× | 3.66 → 0.93 s | 20.4 G, 2.99× | 3.06 G, 20.0× |
| corpus `validate --runs 1000`, 12 threads | 118.7 G | 40.3 G | **2.94×** | 6.26 → 1.87 s | 40.3 G, 2.95× | 6.07 G, 19.6× |
| corpus `--runs 1000 --seeds 5` (min of 2) | 606 G | 202 G | 2.99× | 37.8 → 11.8 s | – | – |

Instructions retired tell the same story without the load: huge 1,865 → 1,332 M, fodder 1,903 → 756 M, corpus 243 → 148 G.

`cargo bench`, criterion medians, stage 4 against this branch, run alternately. Two rounds were run; the first overlapped other work on the machine (it read 13.2 ms for stage 4's single/huge), so this is the second:

| Benchmark | Stage 4 | Stage 5c | Change |
|---|---|---|---|
| single/small | 6.91 µs · 145k sims/s | 7.50 µs · 133k sims/s | +8% |
| single/mid | 518 µs · 1,931 sims/s | 405 µs · 2,468 sims/s | −22% |
| single/huge (100k vs 100k) | 5.97 ms · 167 sims/s | 2.45 ms · 408 sims/s | **−59%** (2.44×) |
| single/fodder | 10.23 ms · 98 sims/s | 2.34 ms · 427 sims/s | **−77%** (4.37×) |
| parallel/small (20,000 runs) | 23.6 ms · 847k sims/s | 25.1 ms · 798k sims/s | +6% |
| parallel/mid (2,000) | 165 ms · 12.1k sims/s | 135 ms · 14.8k sims/s | −18% |
| parallel/huge (1,000) | 1.13 s · 884 sims/s | 444 ms · 2,252 sims/s | **−61%** (2.55×) |
| parallel/huge/100 | 118 ms · 849 sims/s | 44.0 ms · 2,275 sims/s | **−63%** (2.68×) |
| parallel/fodder (240) | 560 ms · 428 sims/s | 110 ms · 2,182 sims/s | **−80%** (5.09×) |
| prepare/huge | 1.41 µs | 1.87 µs | +0.46 µs once per battle (the volley table) |

Stage 4's own numbers are 20–35% above its quiet-machine ones (4.81 ms for single/huge), so read the ratios, not the times; they agree with the cycle counts.

**Where the time goes now** (shots by engine path over the corpus, 50 runs, from a throwaway counter build): 52% of shots land in the fodder loop (every unit of the group is fresh or destroyed and one hit destroys it), 23,600 shots per call; 47% in the general loop, 2,700 per call, on groups where on average 45% of the slots hold a damaged unit; 1% always bounce. Gemini's engine replaces the first with one occupied-bins draw and the second with one occupancy histogram per bucket of identical units, which is where its 20× comes from.

### Invariants and counterexamples from Gemini's branch

Gemini's list (I1–I21) agrees with stage 5b's on determinism, conservation, the winner, round and shot bounds, absorption, rebuild bounds and the data tables; those are tested in `tests/invariants.rs` as well now. Its counterexamples, all reproduced on this branch, and what became of each:

| # | Counterexample | Status here |
|---|---|---|
| CE1 | Armour −100% is accepted under integer stats (the hull is floored, then raised to 1) and rejected under float stats | Pinned. By design: a unit has at least 1 hull |
| CE2 | `Universe` settings unchecked: NaN debris share, zero debris per moon point | **Fixed**, tested |
| CE3 | Current-shield bounce with shield steps: a hit under one step doesn't bounce off a depleted shield and removes no step, so the shield absorbs without limit (59,000 from a 10,000 shield) | Pinned. An interaction of two open-rule variants; neither is the default pair |
| CE4, CE5 | The instant guard at small ratios: at `instant_ratio = 10`, 55 fighters "instantly" beat a large dome they can never hurt (each hit takes one shield step); at ratio 2, 100 shooters beat 10 domes | Pinned. At the default 10⁴ the shot margin hides both, but the guard's "concentrated fire" test ignores shield steps and counts one weak unit, not all of them |
| CE6 | The guard's "harmless" test uses the mean rapid-fire chain | Pinned; already a known gap (RULES §6) |
| CE7 | `chance_threshold(1.0)` fires with probability 1 − 2⁻⁶⁴ | Pinned. Rapid fire no longer goes through thresholds; the rebuild roll and binomials of up to 8 trials do |
| CE8 | `Dist::below_and_equal` is wrong when the values contain −NaN | Pinned. No simulated quantity is NaN |
| CE9 | Swapping two ACS fleets changes the outcome law | Pinned. By design: fleets fire in order (RULES §3.3) |
| CE10 | `max_rounds = 0` gives 0 rounds and a draw with both sides alive | Pinned |
| I15 | A finite tech percentage overflows a stat to infinity | **Fixed** (Gemini's fix), tested |
| new | Gemini's engine with `explode_below = 0` | Counterexample to its I13. In the distribution test |
| new | BTPE's left tail in Opus's sampler | Counterexample to stage 5b's I13 ("tested against the PMFs"). **Fixed**, tested |

### Guardrails

On the final commit: `cargo fmt --check`; `cargo clippy --all-targets -- -D warnings`; `cargo clippy --lib --no-default-features -- -D warnings`; `cargo test` (73 tests: 16 unit, 1 corpus, 3 distribution, 28 engine, 6 invariants, 2 outcome hash, 16 properties, 1 doctest; 15 s); `cargo build --target wasm32-unknown-unknown --no-default-features --lib`; `python3 tools/test_anonymize.py` (6 tests). The outcome hashes are the ones stage 5b pinned: 25 of 28 differ from stage 4 because the RNG is drawn in another order (the three instant-battle hashes are identical), and the reference engine in the tests still reproduces all 28 stage 4 hashes.

### Open risks

- **Exactness rests on argument plus statistics, not on a proof checker.** The tests would catch an error of about 0.1% in a mean or a few percent in a variance on the battles they run. The BTPE bug shows what gets through: a 4e-5 error in one sampler was invisible at battle level. The samplers are now tested directly, but only at the parameter sets listed.
- **Probabilities are `f64`.** A rapid-fire continuation is (n − 1)/n to 2⁻⁵³, multinomial weights carry rounding of about 1e-16, and the geometric sampler's tail is cut at probability 2⁻⁵³. Under float stats, absorbed totals differ from the per-unit engine in the last bits.
- **`libm` is now part of the stream.** A `libm` release that changes a result in the last bit would change outcomes for some seeds and trip the pinned hashes. `Cargo.lock` pins it for the binaries; library users resolve their own.
- **Small battles are 8% slower**, and that is the browser's common case.
- **The corpus still can't arbitrate.** 14 fights; every engine here, including one with a known bug, scores the same on it.
- **Known rule gaps are unchanged** (RULES §6), and CE3–CE5 above add detail to the instant-calculation one.

### Next ideas

- **Port Gemini's occupancy sampling onto the counted-state engine.** The numbers say it is worth 5–7× more on big fights. Do it in two steps, each behind `tests/distribution.rs` at 25× and a direct test of each sampler: first the occupied-bins draw for the fodder loop (about half the corpus's shots; the wipe index it loses is needed only when the volley can wipe the side, which a shot count can rule out beforehand); then identical-state buckets with an occupancy histogram for the general loop. Take the samplers with `libm` in place of `f64::ln` and `exp`, keep the comments, and carry the two fixes: the jump must not land a hull on 0, and no shortcut may assume `explode_below > 0`.
- **Sampler tests in CI at more parameter sets**, sized to see a 1e-5 cell: the binomial around every switch between methods (n = 8, n p = 10, p = 0.5), not just inside each.
- **Make "lost resources per side" value-weighted**, so one rare loss can't swing it.
- **A negative-binomial sampler** in place of one geometric per rapid-fire unit, for the small-battle regression (stage 5b's idea; Gemini's gamma–Poisson one passed its test here).
- The stage 4 ideas still stand, led by per-unit effective stats in the fixtures and a WASM benchmark.

## Stage 6 — halve every fight class

Branch `sim-iter`, baseline `07951b0`. The corpus grew to 193 battles, including 15 fights. The baseline binaries were built with stable Rust before editing and saved in `target/stage6/`.

The sandbox denied `kern.clockrate` to `/usr/bin/time -l`. Darwin's `proc_pid_rusage(RUSAGE_INFO_V4)` returned per-process hardware cycles and retired instructions after each child exited and before it was reaped. The serial workloads use `obs --serial` and the corpus uses 12 Rayon threads. Each final comparison uses five alternating runs of each binary and reports the minimum independently.

### Baseline accuracy

`validate fixtures/battles --runs 1000 --seeds 5`, mean ± standard deviation over seeds 1–5.

| Stratum | Winner | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| All (193) | 99.5% | 99.1±0.0% | 0.935±0.000 | 98.4±0.8% | 0.2% | 18.1±0.3% | 0.520±0.003 | 0.987±0.000 | 0.673±0.003 | 90.4±0.2% |
| Fight (15) | 93.3% | 87.9±0.2% | 0.925±0.001 | 98.2±0.9% | 0.2% | 18.1±0.3% | 0.520±0.003 | 0.835±0.001 | 0.673±0.003 | 90.4±0.2% |

### Trial rounds

Dry runs used two interleaved pairs to eliminate slower variants. These are exploratory timings.

| Workload | All states bucketed, before → after | With a per-unit tail, before → after |
|---|---:|---:|
| small | 572.4 → 758.8 M | 512.5 → 554.1 M |
| mid | 576.7 → 2,042.8 M | 546.4 → 602.8 M |
| huge | 521.6 → 365.8 M | 503.9 → 222.3 M |
| fodder | 209.0 → 162.8 M | 204.9 → 55.1 M |
| corpus | 41.26 → 19.97 G | — |

The first bucket-only trial spent too much time splitting volleys across rare states and sorting their results. Moving rare states into a dense per-unit tail and using ordinary ordered shots for sparse volleys recovered that cost. Apple’s `sample` could not attach in the sandbox, so the baseline was sampled in-process with a profiling timer. Small fights spent most samples in `fire` and the allocator. The mid-size bucket build spent roughly 40% of samples in the binomial sampler or its math helpers.

The next trial sampled rapid-fire totals with the gamma–Poisson form of the negative binomial and reused outcome storage in the serial CLI summary. With the earlier bucket thresholds it measured small 529.3 → 587.4 M, mid 576.0 → 579.6 M, huge 508.3 → 226.7 M, and fodder 201.8 → 46.0 M. Sweeping the thresholds then gave about 0.87× on small with dense units, and 0.76× on mid with a larger per-unit tail. Thin buckets paid more to split a volley than to resolve its hits individually.

Compact dense slots recovered more of the small and mid workload. Dead slots keep their share of each volley. When wipe timing is irrelevant, one binomial first removes shots at slots already dead when the volley began. Sparse buckets use a per-unit tail and identical large states stay counted. An experimental shield-transition lookup helped mid slightly and slowed small. A specialized hull-hit loop with geometric skipping helped small about 1% and slowed mid. Both variants were removed.

### Final speed

Minimum of five interleaved per-process cycle measurements. The target is an after/before ratio of at most 0.50 on each row.

| Workload | 07951b0 cycles | Stage 6 cycles | After / before | Target |
|---|---:|---:|---:|---|
| small ×20,000, 1 thread | 500,982,125 | 364,267,962 | 0.7271 | Missed |
| mid ×400, 1 thread | 545,159,243 | 369,805,338 | 0.6783 | Missed |
| huge ×60, 1 thread | 490,722,569 | 191,510,747 | 0.3903 | Met |
| fodder ×24, 1 thread | 195,401,733 | 32,810,603 | 0.1679 | Met |
| corpus, 1,000 runs, 12 threads | 42,412,038,825 | 8,476,396,162 | 0.1999 | Met |

`cargo bench --bench sim` point estimates, from separate runs before and after the code changes. The cycle table above is the interleaved comparison. Criterion did not resolve a change in parallel small; the prepare estimate rose in this run.

| Criterion benchmark | 07951b0 | Stage 6 |
|---|---:|---:|
| single/small | 8.2294 µs | 6.3760 µs |
| single/mid | 452.15 µs | 392.28 µs |
| single/huge | 2.7505 ms | 1.3589 ms |
| single/fodder | 2.6500 ms | 413.31 µs |
| parallel/small | 31.308 ms | 35.895 ms |
| parallel/mid | 174.74 ms | 143.96 ms |
| parallel/huge | 567.41 ms | 208.81 ms |
| parallel/huge/100 | 54.209 ms | 21.937 ms |
| parallel/fodder | 115.92 ms | 21.448 ms |
| prepare/huge | 1.8762 µs | 2.5756 µs |

### Final accuracy

Same corpus and seeds 1–5 as the baseline above. Round inclusion remains 100% in both strata. The all-battle report winner agrees in 99.5% and the fight score remains 0.835. The mean two-sided p-values for round losses and round logs move by at most 0.001.

| Stratum | Winner | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| All (193) | 99.5% | 99.1±0.0% | 0.934±0.001 | 98.6±0.4% | 0.2% | 18.3±0.1% | 0.521±0.001 | 0.987±0.000 | 0.673±0.002 | 90.7±0.2% |
| Fight (15) | 93.3% | 88.0±0.3% | 0.924±0.001 | 98.3±0.4% | 0.2% | 18.3±0.1% | 0.521±0.001 | 0.835±0.001 | 0.673±0.002 | 90.7±0.2% |

On seeds 6–15, per-round kill coverage was 90.7±0.3% on both engines. The 0.3 percentage point increase on seeds 1–5 matches the baseline's own shift between the two seed sets. For the fight stratum over seeds 6–15, the weighted round error was 18.4±0.3% → 18.1±0.2%, round-log p 0.520±0.002 → 0.522±0.003, and score 0.834±0.001 → 0.835±0.001.

### Distribution and reproducibility

Each large target state gets its multinomial share of a volley. Conditional on that shot count, independent Poisson occupancy conditioned on its total is multinomial. Uniform additions or uniform removal of existing shots preserve the multinomial law at the corrected total. The engine tracks each survivor's hit depth and uses the existing shield and hull transition, including destruction at hull exactly zero. For volleys that can interrupt rapid fire, a batch of fewer shots than living targets cannot wipe a group. The remaining shots preserve the index of the last kill for the existing wipe reconstruction.

The negative binomial draws the total number of continued shots before the volley completes. The stopped and continued counts then split independently over their respective target weights, as in stage 5b. This changes when the engine draws random numbers. Occupancy batches, dead-slot thinning and the dense layout also assign draws in a new order. The 25 simulation hashes were re-pinned, the three instant hashes match `07951b0`, and the stage 4 oracle still reproduces all 28 of its hashes. The rules are the same. As in earlier stages, reordered floating-point sums can differ in their last bits.

The sampler tests compare Poisson and negative binomial samples with their exact PMFs, including a negative-binomial zero cell near 4 × 10⁻⁵. Occupancy tests enumerate small joint histograms and compare occupied counts and maximum load with exact PMFs across the sampler switches. A new oracle case exercises bucketed groups whose hull lands exactly on zero with explosions disabled.

The 25× distribution run checked 42 battles and 1,710 fields against the per-unit oracle. Its smallest p-value was 1.24 × 10⁻⁴. Formatting, both all-target Clippy invocations, the default test suite, the anonymizer tests and the no-default-feature WASM library build passed. JSON-dependent property tests are gated with their feature so the no-default-feature all-target check can compile the engine tests.

### Next ideas

Small and mid still spend most sampled time resolving dense shots. Test a shared occupancy proposal for the distinct states in a dense target group and recover the last-kill position from the conditional shot order. That could batch more short volleys while keeping the existing stop rule.

### Round 2

Round 1 left small at 0.73× and mid at 0.68×. Round 2 works on volleys that hit groups held unit by unit (the dense tail), where small and mid spend most of their time.

**Review fix.** `take_shots` now returns a wipe index only when `track_wipe` is set and returns 0 otherwise, so `fire` never stores a stale index.

**Count, then apply.** Within one volley, a unit's fate depends only on its own sequence of hits. Each shot picks a uniform slot regardless of state, and every explosion roll and shield step comes from that unit's own hits in order. So for a volley that cannot wipe the side (`!track_wipe`), the engine can count hits per slot first and then apply each unit's hits in order (`counted_hits`, `take_hits`). The law is exact, and float sums change only in their last bits. This pays only when shots ≥ 3 × living. At lower densities the per-unit loop mispredicts at about two hits per unit, and small fell back to 0.72×.

**One-hit kills.** When a hit destroys any state of the target (`one_hit_kills`: damage beats the shield and the leftover hull is ≤ 0, which holds for damaged units too), a slot's fate is decided by its first hit. `fodder_hits` records the first shot per slot in chunks. The wiping shot is the last of those first hits, so wipe reconstruction stays exact.

**Branch-free loop.** `dense_hits` resolves a hit with `std::hint::select_unpredictable`. Plain selects were turned back into branches by LLVM. The loop always draws an explosion roll; an unused roll is an independent draw and doesn't change the law. Dead units keep hull 0, and a dummy dead unit sits past the end to absorb shots at dead slots. The loop draws slots 16 shots ahead and touches their units so the memory loads overlap. It then removes the destroyed units in O(kills), without sorting.

The branch-free loop only wins when outcomes are hard to predict. `swift` therefore picks it in two cases, and only when shots < 3 × living:
- every hit may destroy or roll (`hits_to_matter == 1` and not a sure kill);
- up to three hits matter and shots ≥ half the living.

An earlier version (`hits_to_matter ≤ 3` alone) quietly pushed huge from 0.39× to 0.48×. The cause was dense volleys on groups under 64 units, at about 33 cycles a shot, where same-slot stores chain through the load. Those volleys go back to the ordered loop.

**Binomial switch.** Inversion now covers means below 20, up from 10. That's worth about 1.5% on small. A new ignored test checks the binomial at 5 × 10⁷ draws per case on both sides of the old and new switch, including the p > 0.5 flip. The largest chi-square z is 2.95 and the largest cell |z| is 3.94.

**Debug overflow.** The shield-step update in `resolve` now uses a saturating add. `lost` saturates for huge damage, and debug builds panicked on a value that was then discarded. Release results are unchanged.

**Rejected:**
- A dead-slot cell in the non-chain multinomial. It costs an extra binomial: small 0.59×, mid 0.66×.
- The first count-then-apply. It replayed the volley on group wipes and serialized increments through a single dead-bin counter, and it ran small at 1.30×.
- A chunked fodder variant (slower).
- Drawing slots ahead in the branchy ordered loop: small 0.62×, mid 0.64×.
- Lowering the counted threshold to 1 shot per living unit.

**Tests.** `volley_paths_match_shots_one_by_one` runs every path against a one-by-one reference across 16 cases, with exact histograms for integer fields. The cases include:
- fodder wipes;
- dead slots;
- hull landing exactly on zero, with explosions on and off;
- current-shield bounces, with and without every-hit rolls;
- regenerated shields and float stats.

It catches mutants that flip the hull test, shift the wipe index, drop the bounce or skip rolls.

**Hashes.** The draw order changed: first-hit marks, counted hits, slots drawn before rolls within a batch, and the binomial switch. 24 of 28 outcome hashes were re-pinned. All four instant hashes are unchanged, along with fodder/float-classic.

#### Round 2 speed

Minimum of five interleaved per-process cycle measurements against `07951b0`.

| Workload | 07951b0 cycles | Round 2 cycles | After / before | Round 1 | Target |
|---|---:|---:|---:|---:|---|
| small ×20,000, 1 thread | 503,468,660 | 276,790,438 | 0.5498 | 0.7271 | Missed |
| mid ×400, 1 thread | 539,529,880 | 314,216,421 | 0.5824 | 0.6783 | Missed |
| huge ×60, 1 thread | 484,168,192 | 181,946,689 | 0.3758 | 0.3903 | Met |
| fodder ×24, 1 thread | 191,151,984 | 31,639,739 | 0.1655 | 0.1679 | Met |
| corpus, 1,000 runs, 12 threads | 41,017,531,074 | 7,516,175,285 | 0.1832 | 0.1999 | Met |

#### Round 2 accuracy

`validate fixtures/battles --runs 1000 --seeds 5`:

| Stratum | Winner | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| All (193) | 99.5% | 99.1±0.0% | 0.935±0.001 | 98.4±0.0% | 0.2% | 18.3±0.1% | 0.521±0.002 | 0.987±0.000 | 0.673±0.003 | 90.8±0.3% |
| Fight (15) | 93.3% | 87.8±0.3% | 0.925±0.001 | 98.2±0.0% | 0.2% | 18.3±0.1% | 0.521±0.002 | 0.835±0.001 | 0.673±0.003 | 90.8±0.3% |

Every column is within seed noise of the baseline and of round 1.

#### Round 2 next ideas

Small and mid still miss 0.50×. In mid, about a quarter of the time goes to binomial sampling: inversion at about 55 ns a call and BTPE at about 50 ns. A cheaper binomial (BTRD, or inversion from the mode with a table) could cut that, provided it passes the high-power PMF test. `hits_until_wipe` takes about 6% of small. Most of mid's shots fall at fewer than one shot per living unit, where neither count-then-apply nor the first-hit marks apply.

### Round 3

Round 2 left small at 0.55× and mid at 0.58×. Profiling the round-2 build put the binomial at about a fifth of both, and mid's branchy ordered loop at 42%. Round 3 replaces the binomial's two heavy methods and takes the hull-hit branch out of the ordered loop. Every workload now meets 0.50×.

**BTRS instead of BTPE.** From a mean of 10 the binomial uses Hörmann's transformed rejection with squeeze (BTRS, 1993, the variant TensorFlow and JAX ship). Its final test needs f(k) / f(m). Within 16 steps of the mode (and n < 2^32) it is a ratio of two products of whole terms, with no division or logarithm. Further out it uses Loader's saddle-point form (`ln_pmf`: `bd0` and `stirlerr`), which stays accurate at n = 2^40 where BTPE's Stirling form lost digits. Without the product path, BTRS was no faster than BTPE: 51 against 53 ns a call on mid's recorded mix. With it, the cost fell to 31 ns.

**Bernoulli trials for small n.** A trial costs well under a nanosecond (the wyrand stream pipelines), so counting trials beats either algorithm up to n = 48, and up to n = 128 below a mean of 10, where the alternative is the BINV walk at about 55 ns. On mid's recorded mix the mean cost per call fell from 49 ns (round 2) to about 26 ns.

**Branch-free hull hits in the ordered loop.** In mid, 64% of the ordered loop's strikes reach the hull. Whether one does flips as shields wear down, so the branch was mispredicted. `ordered_hits` now computes absorption, hull and shield with `select_unpredictable` and keeps one rare branch, for a kill or an explosion roll (13% of strikes). It draws exactly the same numbers as before: with the old loop and the new samplers, all 28 outcome hashes match the new loop's.

**Zero-damage volleys.** A shooter group without damage and without rapid fire (probes) no longer splits its shots over the targets: `take_shots` draws nothing for them and the split can't change their number.

**Exactness.** New tests:
- `btrs_hat_and_squeeze_bound_the_pmf`: on a grid of 400,000 values of u for 19 (n, p), the hat must lie above an independent f(k) / f(m), and the squeeze below it. The cases run from a mean of exactly 10 to n = 2^40, with p from 1e-11 to ½. The hat margin settles near −4.6e-3 (in ln) from a standard deviation of about 10^4 on, so large n stays exact. Mutating α by 0.7% or v_r by 0.01 fails it.
- `btrs_acceptance_ratios_match_the_pmf`: the product ratio and `ln_pmf` against the step-by-step sum, out to 30 standard deviations.
- `stirlerr_matches_its_definition`: the table and series against 60-digit values.
- `binomial_switches_match_their_pmf_at_high_power` (ignored): 5 × 10^7 draws in each of 18 cases on both sides of every switch (n = 48/49, n = 128/129 at a mean near 10, mean 9.999/10 for BINV/BTRS), with tiny p, n up to 2^33 and the p > ½ flip. Each case is checked by pooled chi-square, the largest cell |z|, and both tail cells (probabilities 4e-7 to 7e-3). The worst chi-square z is 3.27, in a Bernoulli case; four reruns on other seeds gave chi-square 18–28 on 28 df, so it was noise. The worst tail |z| is 2.89.

While it was being written, the grid test reported a 1.5e-3 hat violation at (10^5, ½). The cause was a non-integer window bound in the test, not BTRS; the test now asserts its bounds are whole.

**Hashes.** 24 of 28 were re-pinned, for the new binomial draws and the skipped zero-damage splits. All four instant hashes are unchanged.

**Rejected:**
- A per-thread cache of exact BINV CDF tables keyed by the exact (n, p bits), admitted on a key's second sighting and built from the walk's own partial sums so that a draw never depends on the cache. Once Bernoulli trials took the small-n calls it gained nothing on small, and it cost mid about 3%: almost every mid key is new, so each call paid for the lookup.
- Drawing multinomials of up to 4 or 8 items one item at a time: no gain on mid, within noise.
- Thinning dead slots from 1/16 dead instead of 1/4: small −1.5%, mid +2%.
- Copying the generator into a local in `ordered_hits`: no gain.
- Sending every group of 64 or more units to the branch-free loop: mid −1%, small +24%.
- Leaving matter-3 volleys to the (now cheaper) ordered loop: mid +2.5%, small +2.5%.

#### Round 3 speed

Minimum of five interleaved per-process cycle measurements against `07951b0` (load average 25–34 during the runs).

| Workload | 07951b0 cycles | Round 3 cycles | After / before | Round 2 | Target |
|---|---:|---:|---:|---:|---|
| small ×20,000, 1 thread | 503,576,511 | 236,231,206 | 0.4691 | 0.5498 | Met |
| mid ×400, 1 thread | 541,646,852 | 262,729,898 | 0.4851 | 0.5824 | Met |
| huge ×60, 1 thread | 489,916,202 | 166,098,135 | 0.3390 | 0.3758 | Met |
| fodder ×24, 1 thread | 192,551,392 | 30,618,914 | 0.1590 | 0.1655 | Met |
| corpus, 1,000 runs, 12 threads | 41,160,260,016 | 7,117,324,823 | 0.1729 | 0.1832 | Met |

Mid has the least headroom. On this shared machine, repeated measurements of the same binary moved its ratio by about ±0.01.

#### Round 3 accuracy

`validate fixtures/battles --runs 1000 --seeds 5`:

| Stratum | Winner | P(rnd) | loss-p | cov90 | loss-err | rnd-err | rnd-p | score | rk-p | rk-cov |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| All (193) | 99.5% | 99.1±0.0% | 0.934±0.001 | 98.4±0.6% | 0.2% | 18.4±0.2% | 0.520±0.002 | 0.987±0.000 | 0.672±0.001 | 90.6±0.3% |
| Fight (15) | 93.3% | 87.9±0.2% | 0.924±0.001 | 98.2±0.6% | 0.2% | 18.4±0.2% | 0.520±0.002 | 0.835±0.000 | 0.672±0.001 | 90.6±0.3% |

Every column is within seed noise of the baseline and of round 2.

#### Round 3 next ideas

In mid, the ordered loop is still the largest cost. Dead-slot and kill/roll branches remain, and the next step is to measure them with CPU counters. BINV is now used only for n > 128 at means below 10 (about 60 calls a run in mid). `hits_until_wipe` (about 5% of small) and the per-run `reset` are the remaining fixed costs in small.
