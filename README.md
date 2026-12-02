# ogame-battle-simulator

A fast, correctness-first combat simulator for [OGame](https://ogame.org), written in Rust.

- **Correct, and it shows the proof:** the rules are written down with sources in [`docs/RULES.md`](docs/RULES.md), and the engine is validated against a public corpus of real (anonymized) battle reports. What we don't model yet is listed, not hidden.
- **Fast:** a parallel Monte Carlo that gives you outcome distributions, not a single guess.
- **Everywhere:** a Rust library, a CLI, and WASM for the browser at **ogamesim.aljrico.com** (coming).
- **Beyond who wins:** losses, debris, moon chance, loot, and whether the attack pays after fuel.

> Status: **early**. The rules spec comes first, then the engine, then validation. Not usable yet.

## Contributing battle reports

The engine is only as good as the corpus it's checked against. Soon you'll be able to contribute combat reports, which are anonymized before they enter the repo (see [`AGENTS.md`](AGENTS.md)).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

*Not affiliated with or endorsed by Gameforge. OGame is a trademark of Gameforge Productions GmbH.*
