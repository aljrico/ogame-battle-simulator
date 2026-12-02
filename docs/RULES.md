# Combat rules spec

The single source of truth for what the engine implements. **No rule goes into code without an entry here.** Each entry carries:

- **Source:** where the rule comes from (official changelog, official forum, or our corpus of real battle reports).
- **Confidence:**
  - `verified`: matches real reports in the corpus.
  - `documented`: an official or widely agreed source, but not yet checked against the corpus.
  - `assumed`: our best guess, which must be checked.
- **Since:** the game version, if it's known.

When the game changes, this file changes first. Then come the tests, then the code.

## 1. Units

Each unit has three base stats: **structural integrity** (SI), **shield** and **weapon**.

- **Hull points in combat** = SI / 10, where SI = metal cost + crystal cost. *documented*
- Base stats per unit live in `data/units.toml`. *documented (to be extracted with citations)*
- Units with id ≥ 500 (missiles) never take part in combat. The engine ignores anti-ballistic (502) and interplanetary (503) missiles in a battle's input; any other unknown id is still an error. Solar satellites (212) and crawlers (217) do: they have hull and shield but no meaningful weapon, so they soak up shots. *verified: a corpus battle where fodder forced a 6-round draw.*

## 2. Technology and bonuses

- **Weapons (109), shielding (110), armour (111):** each level adds +10% of the base stat. *documented*
- **Lifeforms and classes** add further percentage bonuses. These can apply globally or to a single ship type. *documented in principle; exact values are per universe (`serverData.xml`) and drift whenever Gameforge rebalances.*
- **Combat reports expose the resolved total bonus per fleet:** `combatResearchPercentage` for 109, 110 and 111. The percentage is **added to 100%**: 210 means +210%, so stats are multiplied by 3.1. So for validation the engine takes **resolved percentages** as input, and computing them from research levels is a separate, optional layer. *verified: the field exists in the reports, and with the multiplier 1 + pct/100 every deterministic round-1 strength in the corpus reproduces to the point (e.g. weapon 5 at +210% → 15.5 → fires 15). (This file used to say "210 = +110%"; the corpus overturns that.)*
  - **Arithmetic:** the engine computes stat × (100 + pct) / 100 (hull: SI × (100 + pct) / 1000), multiplying before dividing, so a whole result stays exactly whole before flooring. The naive 50 × (1 + 130/100) is 114.99999999999999 in floating point and would floor a light fighter at +130% to 114 instead of 115. *by definition; no group in the current corpus hits such a boundary (the validate output is unchanged).*
- **Bonuses for one ship type are not in the per-fleet percentage.** *verified (corpus, 2026-12-02).* Where no randomness is involved (every unit fires once and no rapid fire applies), the round-1 strength must equal the sum of floored weapons. For most accounts it does, to the point. For three fleets it doesn't: their real strength is 2.6% to 7% higher. In a fourth, a single ship type fires about 0.8% harder than its percentage allows. Per-ship and per-planet bonuses (lifeforms) appear only in each unit's effective stats, which the fixtures don't carry. See *Known gaps*.

## 3. A battle

1. Up to **6 rounds**. If both sides still have units after round 6, the result is a **draw**. *documented, verified (corpus draw)*
2. At the start of every round, each unit's **shield regenerates** to full. Hull does not. *documented, verified: in a corpus battle, a lone ship's shield absorbs exactly its full value again in round 2.*
3. Every surviving unit on each side fires at a **uniformly random** enemy unit that was alive at the start of the round. Both sides fire simultaneously: units destroyed in a round still shoot in that round. *documented, verified: in a corpus battle where over 85% of the defenders die in round 1, the defender still fires exactly once per unit plus the expected rapid fire (real and simulated shot counts agree within 0.01%).*
   - **Firing order within a side:** fleet by fleet, then unit id ascending. It matters only through rule 6's stop condition. *assumed, consistent with the corpus: in one round a large-cargo swarm (id 203) wipes out the last few defenses before the bombers (211) fire, and the report shows exactly one shot per bomber. If the bombers fired first, rapid fire would add about 5 shots.*
4. **Shot resolution:**
   - **Bounce:** if damage < 1% of the target's shield, the shot does nothing (it counts as absorbed). *documented.* **Open:** 1% of current or of max shield. The corpus can't tell them apart yet (per-round p 0.520 vs 0.521). The engine uses the max shield (`BounceRule`).
   - Otherwise the shield absorbs damage first, and any excess reduces hull. *documented, verified by the absorbed totals in the round logs.*
   - **Shield steps:** a hit the shield absorbs completely lowers the shield in whole steps of 1% of its maximum, rounded down, while the report counts the full damage as absorbed. A shield of 310 (1% = 3.1) hit for 5 loses 3.1, not 5; it keeps absorbing 5 per hit for longer, and the hit that finally breaks it meets a leftover of up to one step. So the absorbed total can exceed a unit's maximum shield. The same 1% step is the bounce rule above: a hit worth less than one step bounces. *verified (corpus, 2026-12-02, `Rules::shield_step`, `validate --shield-step`): without steps the simulated round-1 absorbed sits low in almost every large battle, 0.2–3% under the report (round 1 starts from the same state as reality, so this is mechanics, not luck). With steps the residuals center on zero (for example −0.20%, −0.21%, −0.20%, −0.48% become −0.04%, −0.00%, +0.08%, +0.04%), five battle sides move into the simulated 5–95% band and none moves out, round-1 absorbed coverage goes from 64.3% to 82.1% and its mean two-sided p from 0.48 to 0.57 (5 seeds × 1000 runs). It also explains the defender whose shields absorbed more than their maximum (section 3.9): −3.1% becomes +0.8%. Totals, per-round losses and winners are unchanged within noise. Source: our corpus; the reviewer who proposed it attributes it to the classic engine and to TrashSim and SpeedSim, which we haven't checked.*
5. **Explosion:** after a hit, if hull < 70% of its starting value, the unit explodes with probability 1 − hull/start_hull. *documented.* **Open:** whether the roll follows every hit that doesn't bounce (the engine's default) or only hits that reach the hull (`ExplosionCheck`). The corpus leans every-hit. Over all 14 fights it is mixed: every-hit fits total losses better (mean two-sided p 0.928 vs 0.918), hull-only fits the round logs and per-round losses better (0.521 vs 0.533, 0.679 vs 0.691); 5 seeds × 1000 runs put the simulation noise at ±0.002, so these gaps are real for this corpus. But hull-only's advantage comes entirely from the one draw, whose defender carries per-ship bonuses the fixtures lack (section 2). Without it, every-hit is ahead on every number except one tie: total losses p 0.946 vs 0.923, 5–95% coverage 98.8% vs 94.2%, per-round losses p 0.700 vs 0.686, round logs p 0.586 vs 0.584, score 0.863 vs 0.858 (*2026-12-02, 13 fights*). Still 13 independent reports, so it stays open.
6. **Rapid fire** RF(attacker → target) = n: after firing at that target type, the unit fires again with probability (n − 1)/n, at a new random target. *documented, verified: round-1 shot counts match within noise in every large corpus battle.* The table lives in `data/rapidfire.toml`.
   - A shot at a unit already destroyed this round is wasted, but **it still chains**: rapid fire depends only on the target's type. *verified: in a round where 97% of the targets are destroyed, the shot count still matches the full rapid-fire expectation (within 0.2%).*
   - **Rapid fire stops once the enemy side has no living unit.** From then on every remaining unit fires its one shot (it still counts in the report's shots and strength) and nothing chains. *verified (corpus, 2026-12-02): in a final round where every defender dies, standard rapid fire predicts about 31% more attacker shots than the report shows. The report matches one shot per unit, plus about 2% extra fired before the last defender died. Turning the rule off raises the per-round weighted error from 0.4% to 10.4%, and round-2 strength error from 34% to 227%.*
   - **Crawler → espionage probe: 5.** No source lists it, but the corpus needs it. *corpus, one battle: crawlers fired 4.8 shots each at a probe fleet in round 1. No rapid fire gives exactly 1, and RF 5 gives 5.0 (the real count sits at the simulated 5th percentile). In round 2 they fired 1.03 each, against a simulated 1.02, because rapid fire stops once every probe is dead. RF 4 and 6 miss both rounds. One account only, so this may be a class bonus.*
7. Destroyed units are removed at the end of the round. *documented, verified (see 3 and 6).*
8. **Instant calculation (v13):** for overwhelming battles the game skips the simulation. *Corpus (16 battles, all small probe fleets against huge defenses): the report still shows **1 round**, not 0, but its numbers are synthetic. Shots equal ceil(units × k) for one two-decimal factor k between 1.5 and 2.5, the same for every unit type (impossible under rapid fire), and strength is rounded to 10⁴. The stronger side loses nothing and the weaker side loses everything.* The engine applies it when one side's weapon strength (unfloored weapon × count) is at least **10,000×** the other's and three extra conditions hold. The conditions come from maximalcode/ogame-combat-sim's README and are checked conservatively: the stronger side's fire gets through every weak unit type's shield (*assumed reading:* every weak unit type must be destroyable at all. In the most generous case for the stronger side, all its shots that don't bounce off that type land on one unit of it every round, without rapid fire; the hull damage left after the shield, over 6 rounds, must bring that unit to zero or below the explosion threshold. Otherwise no unit of that type can die and a "weak side loses everything" result would be impossible. Examples: 10 battleships (10 × 1000) against one large shield dome (shield 10,000) never touch its hull; 10 battleships and a heavy fighter reach it with 150 a round, 900 in 6 rounds, and the dome never drops below 70%. Both are draws, not instant wins. 11 battleships put 6000 on the hull in 6 rounds and can destroy it; that battle is still simulated, because of the shot margin below. No report at this boundary yet); it has enough armed units for a wipe to be certain: over 6 rounds they fire at least **10⁴ shots per weak unit** (maximalcode's `WIPE_CERTAINTY_MARGIN`, which reuses the 10⁴ of the strength ratio; the engine uses the configured ratio), counted over the whole weak side and again for each weak type with only the shooters that don't bounce off it (10 deathstars and 1000 colony ships against 100 large shield domes: the colony ships bounce, and 60 deathstar shots can't reach 100 domes). One shot per weak unit is not enough, because targets are random and shots pile up: 100 plasma turrets at +100% fire 600 shots at 600 probes in 6 rounds, but every simulated run is a draw, with about 14% of the probes alive on average (2,000 runs; likewise 10 gauss cannons against 60 probes). Stages 1–3 read this condition as one shot per weak unit; corrected 2026-12-02. The tightest instant battle in the corpus has about 23,700 shots per weak unit, so all 16 stay instant and the corpus output is unchanged; and the weaker side can't bring any strong unit into explosion range in 6 rounds, counting rapid fire (including `--rf` overrides) at its mean chain length n. The README also lists a hitpoint margin. One reading of it (one round of firepower ≥ 10⁴ × the loser's hitpoints) would exclude a corpus battle that is clearly instant (about 5,900×), so the engine leaves it out. Outcome: 1 round, no per-round numbers. *ratio and outcome: verified by those 16 battles; extra conditions: documented (maximalcode), not corpus-tested.* With the rule off, the engine reaches the same outcomes in all 16.
9. **Rounding:** each shot's damage is **floored to an integer** after the tech bonus. *verified: every deterministic round-1 strength in the corpus reproduces to the point.* Shields and hull are floored too (`integer_stats`). *assumed, consistent with the corpus: a probe fleet's fractional shields absorb nothing over thousands of hits, where float shields would absorb a few points. Another explanation also fits: float shields, with the report flooring the absorbed amount per hit.* One defender's defenses absorb 0.3 to 2.8 points per unit per round more than the sum of their maximum shields, which no rounding explains. Shield steps (section 3.4) do: a step is up to 1% of the maximum, and a heavy laser at +210% leaks 2.6 per hit from a 15-damage shot. With steps that defender's round-1 absorbed goes from 3.1% under the report to 0.8% over. A per-planet shield bonus is no longer needed to explain it.

## 4. After the battle

- **Defense rebuild:** about 70% of destroyed defenses are rebuilt for free (85% with an Engineer). This is a universe setting. *documented.* How it's drawn, per defense type (*corpus, 53 types in 13 battles*):
  - **10 or more lost:** rebuilt = round(lost × p), with p a whole percent drawn uniformly from 60–80%. *verified: every type with 10 or more losses rebuilt exactly a whole percent of them (rounded), between 61% and 79%. One defender shows 76–95%, probably an Engineer (85 ± 10).*
  - **Fewer than 10 lost:** each unit is rebuilt independently with probability 70%. *corpus-consistent (14 types): 1 lost gave 1 rebuilt 9 times out of 13, but 2 lost gave 0 both times, which round(lost × p) with p in 60–80% can never produce. Applied to the real losses (`validate`, 5 seeds × 1000 draws), the per-unit rule puts all 14 in the 5–95% band (mean two-sided p 0.80); the whole-percent rule used for 10+ losses puts 9 of 14 in it (p 0.64). The cutoff at 10 itself is untested.*
- **Debris:** a share of the metal and crystal cost of destroyed ships (and of defenses, if the universe enables it) goes to a debris field. The share is a universe setting; this universe uses 60% from ships only. Deuterium in debris is a universe setting too. *documented*
  - **Arithmetic:** destroyed costs are summed per resource first and the share applied once, as sum × pct / 100 when the share is a whole percent. Applying 0.7 per group in floating point turns 235 light fighters and a battleship (exactly 700,000 at 70%) into 699,999.9999999999, a 6% moon chance instead of 7%. *by definition; no corpus battle sits on such a boundary (validate output unchanged).*
- **Moon chance:** 1% per 100,000 units of debris, capped. *documented.* The cap is a universe setting: **the corpus universe caps at 22%**. All four high-debris reports show exactly 22, which overturns the 20% we had for it. The step agrees with the reports below the cap (small probe losses give 0%), but no report falls between 1% and 21%. The fixtures carry no debris, so moon chance is our only debris check.
- **Loot (plunder):** only the attacker takes loot, and only on a win. A draw gets none. *verified: corpus draw, and no report shows loot without an attacker win.*
  - The share is 50% by default, 75% from inactive players, and depends on class. The corpus reports carry `loot.percentage`. *documented*
  - Cargo is filled in the order of the player's resource priorities, each resource capped at its share. **Open:** the exact fill order and how leftover capacity is redistributed.
- **Honour points:** out of scope for v1.

## 5. Profitability (outside combat, needed for "does it pay")

- **Flight time and fuel:** standard formulas, plus the universe's fleet-speed and deuterium-consumption factors. *documented*
- **Net profit** = loot − value of ships lost − fuel, using resource weights the user configures. *by definition*

## 6. Known gaps (we publish these rather than hide them)

| Gap | Status |
|---|---|
| Per-ship and per-planet bonuses (lifeforms) | Not in the fixtures, which keep only `techPct`. They shift round-1 strength by 2.6–7% for some accounts, and they decide the corpus draw: the real defender is tougher, so a unit that survived in reality dies in the simulation. Fix: have `tools/anonymize.py` keep each unit type's effective weapon, shield and armour from the report. |
| Instant-calculation conditions | Only the strength ratio and outcome are corpus-tested. The weak side's rapid fire enters the "harmless" check at its mean chain length, which is not an upper bound (chains are geometric), and the hull-damage guard is our reading. Settling either needs reports near the boundary. |
| General's Light Fighter vs Deathstar instant kill | Sources disagree (1/1,000 vs 1/10,000). Not implemented. |
| ACS (several attackers or defenders) | Planned after v1 |
| Interplanetary missiles | Out of scope for v1 |

## 7. Data provenance

`data/units.toml` (25 units) and `data/rapidfire.toml` (85 entries: the 84 sourced ones, plus crawler → probe from our corpus, see section 3.6) were compiled on 2026-12-02. Every value was checked against at least two of the sources below, with one exception: the recycler's upgraded fuel (600 and 900) comes from a single source. Full URLs and pinned commits are in `[meta.sources]`. Confidence is *documented*. Nothing is *verified* yet, because none of these battles is in our own corpus.

**Sources, most authoritative first:**

1. **Game output.** In-game pages captured by `alaingilbert/ogame` in `samples/`: the fleet dispatch `shipsData` (v11.15.8) and the combat report JSON (v7.1 and unversioned), which give per-unit armour, weapon and shield with tech %. Also a real 2026 OGame.de report on ogmem.com with all 23 defender types. Its losses, debris and per-round firepower reproduce exactly from our values.
2. **Community wiki.** ogame.fandom.com unit pages, plus `/wiki/Ships` and `/wiki/Rapid_Fire`. The live site returns HTTP 402 to automated clients, so we read Wayback snapshots from 2025-07 to 2026-05.
3. **Maintained simulators and libraries.** `maximalcode/ogame-combat-sim` (2026-08, which says it was cross-checked against TrashSim), `alaingilbert/ogame` (2025-06), and `lanedirt/OGameX` (2026-11). OGameX is tertiary because several of its values are stale. TrashSim itself didn't resolve, so we couldn't check it directly.

**Rejected:** gameforge.com/en-GB/games/ogame-rapidfire.html. It's on Gameforge's domain, but it contradicts the game. For example, it gives the deathstar 500 against probes (the real value is 1250), the destroyer 10 against light fighters (no other source has this) and the cruiser 3 against probes (the real value is 5).

**Disagreements and how we resolved them:**

| Value | Chosen | Other value(s) | Why |
|---|---|---|---|
| Probe (210) shield and weapon | 0.01 | 0 (tooltip, maximalcode, OGameX) | Real combat reports show 0.015 and 0.016 at +50% and +60%. Matters for the bounce rule. |
| Probe (210) cargo | 0 | 5 (fandom, alaingilbert, gameforge.com) | In-game `baseCargoCapacity` is 0. The 5 is its `baseFuelCapacity`, or a universe with probe cargo enabled. |
| Bomber → gauss 404 and plasma 406 | 5 and 5 | none (alaingilbert, gameforge.com) | fandom (two pages and the RF table), maximalcode and OGameX agree on 5. Not checked in game. |
| Reaper → battlecruiser 215 | none | 7 (alaingilbert) | alaingilbert contradicts itself: its battlecruiser file doesn't list the reaper. fandom and maximalcode omit it. |
| Deathstar → reaper and pathfinder | 10 and 30 | 30 and 10 (body of fandom's Deathstar page) | That page's own infobox, the unit pages, the RF table and every simulator give 10 and 30. |
| Deathstar → probe, satellite, crawler | 1250 | 250 (OGameX) | Every other source has 1250. |
| Reaper and pathfinder rapid fire, battleship → pathfinder, ion → reaper | as in the table | different or missing (OGameX) | OGameX is wrong on the 7.0 ships and has no defense rapid fire at all. |
| Ion cannon (405) cost | 5000 metal, 3000 crystal | 2000 metal, 6000 crystal (OGameX) | fandom: "since version 7". The 8000 total is confirmed by the real report. |
| Reaper (218) cargo and fuel | 10000 and 1100 | 7000 and 900 (fandom `/wiki/Ships` table) | The in-game page, fandom's Reaper page and all the simulators agree. |
| Pathfinder (219) cargo and speed | 10000 and 12000 | 12000 and 10000 (fandom `/wiki/Ships` table) | The in-game page and fandom's Pathfinder page agree. |
| Colony ship (208) fuel; satellite (212) weapon | 1000; 1 | 100; 0 (OGameX) | The in-game data and every other source agree. |

Several fandom infoboxes (large cargo, light fighter, heavy fighter, cruiser, battleship, bomber, destroyer, colony ship, recycler, probe, deathstar) swap the "Base Speed" and "Cargo Capacity" labels. The numbers are right, only the labels are wrong, and fandom's `/wiki/Ships` table has them the right way round.

**Not verified against game output:** the deathstar's structural integrity, shield and weapon, because it isn't in any captured report. Also the structural integrity and shield of 217, 218, 219 and 403–408, and the per-resource cost split of defenses. All of these agree across fandom and at least two simulators. The rapid fire table isn't checked against game output at all: it rests on fandom plus the simulators.

**A side finding for section 3.9 (rounding).** The real report's per-round firepower only reproduces exactly when each shot's damage is **floored to an integer** after the tech bonus. At +160%, a weapon of 1 does 2 damage, not 2.6, and a probe does 0. That held in two rounds, to the unit. *documented, one report*.
