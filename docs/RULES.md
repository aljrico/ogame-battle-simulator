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
