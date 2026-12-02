# AGENTS.md

Instructions for any agent (Claude, Codex, Gemini…) working on this repo.

## What this is

A fast, correctness-first OGame combat simulator in Rust. It runs as a library, a CLI and WASM in the browser. Correctness is the product; speed is the moat.

## Non-negotiables

1. **Spec first.** No combat rule goes into code without an entry in `docs/RULES.md` carrying a source and a confidence level. If code and spec disagree, that's a bug in one of them: fix it, never paper over it.
2. **Validated against reality.** The test suite replays real battle reports from `fixtures/` and checks that the simulated outcome distribution covers the real one. A rule moves to `verified` only when the corpus backs it.
3. **Publish what's wrong.** Known gaps go in `docs/RULES.md` → *Known gaps* and in the README. Never claim accuracy we haven't measured.
4. **No personal data in fixtures.** Fixtures are anonymized combat reports: no player names, player IDs, alliance tags or coordinates. Keep only units, resolved tech percentages, the rounds and the result. `tools/anonymize` is the only way fixtures enter the repo.
5. **Determinism.** Every simulation takes an explicit RNG seed, so a run can be reproduced bit for bit.
6. **No game automation.** This repo simulates; it never talks to game servers on a player's behalf. Bots and scripts don't belong here.

## Upkeep (recurring agent tasks)

- **Rule drift:** read the official changelogs (forum.origin.ogame.gameforge.com, board.*.ogame.gameforge.com) for changes to combat, lifeforms, classes or universe settings. Open an issue for each change that touches `docs/RULES.md`, quoting and linking the source.
- **Accuracy drift:** re-run the corpus validation against newly contributed reports, and open an issue with the numbers if any metric regresses.
- **Competitors:** check maintained simulators (OGame-Tools, maximalcode/ogame-combat-sim, the in-game simulator) for rules they model that we don't.

## Performance

Measure, don't guess: `cargo bench` before and after any change to the hot loop, with the numbers in the PR description.

## Style

- Rust stable, edition 2021, no `unsafe` without a benchmark that justifies it and a comment explaining it.
- `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test` must pass.
