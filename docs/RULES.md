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
- Units with id ≥ 500 (missiles) never take part in combat. Solar satellites (212) and crawlers (217) do: they have hull and shield but no meaningful weapon, so they soak up shots. *verified: a corpus battle where fodder forced a 6-round draw.*

## 2. Technology and bonuses

- **Weapons (109), shielding (110), armour (111):** each level adds +10% of the base stat. *documented*
- **Lifeforms and classes** add further percentage bonuses. These can apply globally or to a single ship type. *documented in principle; exact values are per universe (`serverData.xml`) and drift whenever Gameforge rebalances.*
- **Combat reports expose the resolved total bonus per fleet:** `combatResearchPercentage` for 109, 110 and 111 (e.g. 210 = +110%). So for validation the engine takes **resolved percentages** as input, and computing them from research levels is a separate, optional layer. *verified: the field exists in the reports.*
- **Open:** whether bonuses for one ship type appear in the per-fleet percentage, or only in that unit's effective stats. Check against corpus battles with lifeform fleets.

## 3. A battle

1. Up to **6 rounds**. If both sides still have units after round 6, the result is a **draw**. *documented, verified (corpus draw)*
2. At the start of every round, each unit's **shield regenerates** to full. *documented*
3. Every surviving unit on each side fires at a **uniformly random** surviving enemy unit. Both sides fire simultaneously: units destroyed in a round still shoot in that round. *documented*
4. **Shot resolution:**
   - **Bounce:** if damage < 1% of the target's current shield, the shot does nothing. *documented; whether it's 1% of current or of max shield is* **open**.
   - Otherwise the shield absorbs damage first, and any excess reduces hull.
5. **Explosion:** after a hit, if hull < 70% of its starting value, the unit explodes with probability 1 − hull/start_hull. *documented*
6. **Rapid fire** RF(attacker → target) = n: after firing at that target type, the unit fires again with probability (n − 1)/n, at a new random target. *documented; the table lives in `data/rapidfire.toml`.*
7. Destroyed units are removed at the end of the round. *documented*
8. **Instant calculation (v13):** for overwhelming battles (a 10,000× strength ratio, plus extra conditions), the game skips the rounds and reports 0 rounds fought. *documented by maximalcode/ogame-combat-sim's notes; to verify.*
9. **Rounding** of damage, shield and hull: whether the game works in integers or floats, and where it floors. **Open:** the corpus `roundLog` (damage dealt, hits, damage absorbed per round) can settle this.

## 4. After the battle

- **Defense rebuild:** each destroyed defense unit has a 70% chance to be rebuilt for free (85% with an Engineer). This is a universe setting. *documented*
- **Debris:** a share of the metal and crystal cost of destroyed ships (and of defenses, if the universe enables it) goes to a debris field. The share is a universe setting; this universe uses 60% from ships only. Deuterium in debris is a universe setting too. *documented*
- **Moon chance:** 1% per 100,000 units of debris, capped at 20%. *documented; verify the cap and the step.*
- **Loot (plunder):** only the attacker takes loot, and only on a win. A draw gets none. *verified (corpus draw)*
  - The share is 50% by default, 75% from inactive players, and depends on class. The corpus reports carry `loot.percentage`. *documented*
  - Cargo is filled in the order of the player's resource priorities, each resource capped at its share. **Open:** the exact fill order and how leftover capacity is redistributed.
- **Honour points:** out of scope for v1.

## 5. Profitability (outside combat, needed for "does it pay")

- **Flight time and fuel:** standard formulas, plus the universe's fleet-speed and deuterium-consumption factors. *documented*
- **Net profit** = loot − value of ships lost − fuel, using resource weights the user configures. *by definition*

## 6. Known gaps (we publish these rather than hide them)

| Gap | Status |
|---|---|
| General's Light Fighter vs Deathstar instant kill | Sources disagree (1/1,000 vs 1/10,000). Not implemented. |
| ACS (several attackers or defenders) | Planned after v1 |
| Interplanetary missiles | Out of scope for v1 |

## 7. Data provenance

`data/units.toml` (25 units) and `data/rapidfire.toml` (84 entries) were compiled on 2026-12-02. Every value was checked against at least two of the sources below, with one exception: the recycler's upgraded fuel (600 and 900) comes from a single source. Full URLs and pinned commits are in `[meta.sources]`. Confidence is *documented*. Nothing is *verified* yet, because none of these battles is in our own corpus.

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
