"""Turn recorded combat reports into anonymized test fixtures.

Input: JSON Lines of battle records (the `battles.jsonl` format: fleets, techPct, units,
roundLog, result...). Output: one JSON file per battle in fixtures/battles/.

Every output field is rebuilt from an allowlist; nothing is copied through as a whole
object, so a field added to the raw records later (a name, an id, coordinates) can't
reach a fixture by accident.

What's kept: units, resolved tech percentages, class id, the per-round log (numbers and
unit ids only), survivors and the result (winner, rounds, loot, losses, debris, repairs,
moon), and the target type when it is one of a few known words (planet, moon, anomaly).
What's dropped: everything else, including player names and ids, alliances, statuses,
coordinates, planet names, report keys and exact times. Only the date is kept, so a battle
can be matched to a game version. Each fixture id is an unsalted SHA-256 of the report key,
so the same report always maps to the same file, but the key (which can be used to look up
the original report) is never published.

Usage:  uv run python tools/anonymize.py path/to/battles.jsonl
Tests:  python3 tools/test_anonymize.py
"""

import hashlib
import json
import math
import re
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "fixtures" / "battles"

SIDES = ("attacker", "defender")
TECH_IDS = ("109", "110", "111")
RESOURCES = ("m", "c", "d", "f", "metal", "crystal", "deuterium", "food")
WINNERS = ("attacker", "defender", "draw", "none")
TARGETS = ("planet", "moon", "anomaly")
UNIT_ID = re.compile(r"[0-9]{3}")
DATE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")


def number(v):
    """A finite int or float, or None. Booleans are not numbers here."""
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        return None
    if isinstance(v, float) and not math.isfinite(v):
        return None
    return v


def count(v):
    """A non-negative integer, or None."""
    n = number(v)
    if n is None or n < 0 or n != int(n):
        return None
    return int(n)


def unit_map(m) -> dict:
    """`{unit id: count}` with three-digit ids and non-negative integer counts only."""
    if not isinstance(m, dict):
        return {}
    out = {}
    for k, v in m.items():
        n = count(v)
        if isinstance(k, str) and UNIT_ID.fullmatch(k) and n is not None:
            out[k] = n
    return out


def keyed_numbers(m, keys) -> dict:
    if not isinstance(m, dict):
        return {}
    return {k: m[k] for k in keys if k in m and number(m[k]) is not None}


def round_entry(r) -> dict | None:
    if not isinstance(r, dict):
        return None
    out = {}
    for side in ("a", "d"):
        vals = r.get(side)
        if not isinstance(vals, list) or len(vals) != 3 or any(number(x) is None for x in vals):
            return None
        out[side] = list(vals)
    out["killedA"] = unit_map(r.get("killedA"))
    out["killedD"] = unit_map(r.get("killedD"))
    return out


def fleet(f: dict) -> dict:
    cls = count(f.get("cls"))
    return {
        "class": cls,
        "techPct": keyed_numbers(f.get("techPct"), TECH_IDS),
        "units": unit_map(f.get("units")),
    }


def anonymize(rec: dict) -> dict | None:
    fleets = rec.get("fleets") or []
    if not fleets or not isinstance(rec.get("key"), str) or not rec["key"]:
        return None
    sides = {s: [] for s in SIDES}
    for f in fleets:
        if isinstance(f, dict) and f.get("side") in sides:
            sides[f["side"]].append(fleet(f))
    date = rec.get("t")
    date = date[:10] if isinstance(date, str) and DATE.fullmatch(date[:10]) else ""
    out = {
        "id": hashlib.sha256(rec["key"].encode()).hexdigest()[:16],
        "date": date,
        "attackers": sides["attacker"],
        "defenders": sides["defender"],
    }
    if rec.get("target") in TARGETS:
        out["target"] = rec["target"]
    if rec.get("winner") in WINNERS:
        out["winner"] = rec["winner"]
    for k in ("rounds", "lootPct"):
        if number(rec.get(k)) is not None:
            out[k] = rec[k]
    for k in ("loot", "debris"):
        if isinstance(rec.get(k), dict):
            out[k] = keyed_numbers(rec[k], RESOURCES)
    if isinstance(rec.get("lost"), dict):
        out["lost"] = keyed_numbers(rec["lost"], SIDES)
    if isinstance(rec.get("repaired"), dict):
        out["repaired"] = unit_map(rec["repaired"])
    if isinstance(rec.get("moon"), dict):
        out["moon"] = keyed_numbers(rec["moon"], ("chance",))
    if isinstance(rec.get("left"), dict) and rec["left"]:
        out["left"] = {s: unit_map(rec["left"].get(s)) for s in SIDES}
    log = rec.get("roundLog")
    if isinstance(log, list) and log:
        rounds = [round_entry(r) for r in log]
        if all(r is not None for r in rounds):
            out["roundLog"] = rounds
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
