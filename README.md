# ogame-battle-simulator

A fast, correctness-first combat simulator for [OGame](https://ogame.org), written in Rust.

- **Correct, and it shows the proof:** the rules are written down with sources in [`docs/RULES.md`](docs/RULES.md), and the engine is validated against a corpus of real, anonymized battle reports. The corpus is private for now (it isn't in the repo, and CI can't replay it), so the accuracy numbers in [`docs/PERF.md`](docs/PERF.md) are ours to reproduce, not yours yet. CI does pin every outcome of the built-in scenarios, so an engine change can't alter results unnoticed. What we don't model yet is listed, not hidden.
- **Fast:** a parallel Monte Carlo that gives you outcome distributions, not a single guess.
- **Everywhere:** a Rust library, a CLI, and WASM for the browser at **ogamesim.aljrico.com** (coming).
- **Beyond who wins:** losses, debris, moon chance, loot, and whether the attack pays after fuel.

> Status: **early**. The engine, CLI and accuracy harness work. Measured accuracy and speed are in [`docs/PERF.md`](docs/PERF.md); what we don't model yet is in [`docs/RULES.md`](docs/RULES.md) → *Known gaps*.

## Usage

```sh
# Simulate a battle 1000 times and print the outcome distribution
cargo run --release --bin obs -- battle.json --runs 1000 --seed 1

# Built-in benchmark battles: small, mid, huge, fodder
cargo run --release --bin obs -- --scenario huge --runs 1000

# Replay a corpus of real battle reports and measure accuracy
cargo run --release --bin validate -- fixtures/battles --runs 1000

# Benchmarks
cargo bench
```

A battle file needs `attackers` and `defenders`, each a list of fleets:

```json
{
  "attackers": [{"techPct": {"109": 210, "110": 200, "111": 210}, "units": {"206": 500, "207": 200}}],
  "defenders": [{"techPct": {"109": 200, "110": 200, "111": 200}, "units": {"401": 3000, "402": 1000}}]
}
```

`techPct` is the resolved bonus a combat report shows. It is added to 100%: 210 means ×3.1. If you give it, give all three keys; leave it out for 0%. Unit ids are those in [`data/units.toml`](data/units.toml). Fleets are read strictly: an unknown field, a missing `units` (use `{}` for an empty side) or a partial `techPct` is an error, not a guess.

The library builds for WASM without Rayon (`--no-default-features`). Every simulation takes an explicit seed, and Monte Carlo run *i* always uses the same random stream, whatever the thread count.

## Contributing battle reports

The engine is only as good as the corpus it's checked against. Soon you'll be able to contribute combat reports, which are anonymized before they enter the repo (see [`AGENTS.md`](AGENTS.md)).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

*Not affiliated with or endorsed by Gameforge. OGame is a trademark of Gameforge Productions GmbH.*
