"""Turn recorded combat reports into anonymized test fixtures.

Input: JSON Lines of battle records (the `battles.jsonl` format: fleets, techPct, units,
roundLog, result...). Output: one JSON file per battle in fixtures/battles/.

What's kept: units, resolved tech percentages, class id, the per-round log, survivors and
the result (winner, rounds, loot, losses, debris, repairs, moon).
What's dropped: player names and ids, alliances, statuses, coordinates, planet names,
report keys and exact times. Only the date is kept, so a battle can be matched to a game
version. Each fixture id is an unsalted SHA-256 of the report key, so the same report
always maps to the same file, but the key (which can be used to look up the original
report) is never published.

Usage:  uv run python tools/anonymize.py path/to/battles.jsonl
"""

import hashlib
import json
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "fixtures" / "battles"
KEEP_RESULT = ("winner", "rounds", "loot", "lootPct", "lost", "debris", "repaired", "moon")


def anonymize(rec: dict) -> dict | None:
    fleets = rec.get("fleets") or []
    if not fleets or not rec.get("key"):
        return None
    sides = {}
    for f in fleets:
        side = sides.setdefault(f["side"], [])
        side.append(
            {
                "class": f.get("cls"),
                "techPct": f.get("techPct") or {},
                "units": f.get("units") or {},
            }
        )
    out = {
        "id": hashlib.sha256(rec["key"].encode()).hexdigest()[:16],
        "date": (rec.get("t") or "")[:10],
        "target": rec.get("target"),
        "attackers": sides.get("attacker", []),
        "defenders": sides.get("defender", []),
    }
    out.update({k: rec[k] for k in KEEP_RESULT if rec.get(k) is not None})
    if rec.get("left"):
        out["left"] = rec["left"]
    if rec.get("roundLog"):
        out["roundLog"] = rec["roundLog"]
    return out


def main(path: str) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    written = skipped = 0
    for line in Path(path).open(encoding="utf-8"):
        fx = anonymize(json.loads(line))
        if fx is None:
            skipped += 1
            continue
        (OUT / f"{fx['id']}.json").write_text(json.dumps(fx, indent=1, sort_keys=True) + "\n")
        written += 1
    print(f"wrote {written} fixtures to {OUT}, skipped {skipped}")


if __name__ == "__main__":
    main(sys.argv[1])
