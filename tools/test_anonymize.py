"""Tests for tools/anonymize.py. Synthetic records only; run with `python3 tools/test_anonymize.py`."""

import json
import random
import string
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import anonymize  # noqa: E402

SECRET = "Secretplayer"
COORDS = "1:234:5"


def record(**extra) -> dict:
    rec = {
        "key": "cr-test-0001",
        "t": "2026-11-30T12:34:56Z",
        "target": "planet",
        "fleets": [
            {
                "side": "attacker",
                "cls": 2,
                "name": SECRET,
                "playerId": 4242,
                "coords": COORDS,
                "techPct": {"109": 210, "110": 200, "111": 210, "lf": 7},
                "units": {"204": 10, "pilot": 3},
            },
            {"side": "defender", "cls": 1, "techPct": {"109": 100}, "units": {"401": 5}},
        ],
        "winner": "attacker",
        "rounds": 2,
        "lost": {"attacker": 4000, "defender": 10000, "who": SECRET},
        "loot": {"m": 1, "c": 2, "d": 3, "f": 0, "planet": COORDS},
        "lootPct": 50,
        "debris": {},
        "left": {"attacker": {"204": 9}, "defender": {}, "owner": {"name": SECRET}},
        "roundLog": [
            {
                "a": [500, 10, 0],
                "d": [100, 5, 20],
                "killedA": {"204": 1},
                "killedD": {"401": 3, "name": SECRET},
                "attackerName": SECRET,
            },
            {"a": [450, 9, 0], "d": [40, 2, 0], "killedA": {}, "killedD": {"401": 2}},
        ],
        "alliance": "TAG",
    }
    rec.update(extra)
    return rec


class AnonymizeTest(unittest.TestCase):
    def test_keeps_the_numbers_the_reader_needs(self):
        fx = anonymize.anonymize(record())
        self.assertEqual(fx["attackers"][0], {"class": 2, "techPct": {"109": 210, "110": 200, "111": 210}, "units": {"204": 10}})
        self.assertEqual(fx["roundLog"][0]["killedD"], {"401": 3})
        self.assertEqual(fx["roundLog"][1]["a"], [450, 9, 0])
        self.assertEqual(fx["lost"], {"attacker": 4000, "defender": 10000})
        self.assertEqual(fx["loot"], {"m": 1, "c": 2, "d": 3, "f": 0})
        self.assertEqual(fx["left"], {"attacker": {"204": 9}, "defender": {}})
        self.assertEqual((fx["winner"], fx["rounds"], fx["date"]), ("attacker", 2, "2026-11-30"))
        self.assertEqual(fx["target"], "planet")

    def test_drops_identity_fields_wherever_they_hide(self):
        text = json.dumps(anonymize.anonymize(record()))
        for leak in (SECRET, COORDS, "4242", "TAG", "cr-test-0001", "12:34"):
            self.assertNotIn(leak, text)

    def test_target_is_kept_only_as_a_known_word(self):
        for target in (COORDS, {"galaxy": 1, "system": 234, "position": 5, "name": SECRET}, "Homeworld"):
            fx = anonymize.anonymize(record(target=target))
            self.assertNotIn("target", fx)
            self.assertNotIn(SECRET, json.dumps(fx))

    def test_unexpected_top_level_fields_never_pass(self):
        fx = anonymize.anonymize(record(newField={"name": SECRET}, moon={"chance": 5, "owner": SECRET}))
        self.assertEqual(fx["moon"], {"chance": 5})
        self.assertNotIn("newField", fx)
        self.assertNotIn(SECRET, json.dumps(fx))

    def test_records_without_a_key_are_skipped(self):
        self.assertIsNone(anonymize.anonymize(record(key="")))


def containers(node, out):
    """Every dict and list inside `node`, `node` included."""
    if isinstance(node, (dict, list)):
        out.append(node)
        for child in node.values() if isinstance(node, dict) else node:
            containers(child, out)
    return out


def plant(rec: dict, secret: str, rng: random.Random) -> None:
    """Hide `secret` somewhere in `rec`: as a new key, a new value, or in place of a value."""
    box = rng.choice(containers(rec, []))
    if isinstance(box, list):
        if box and rng.random() < 0.5:
            box[rng.randrange(len(box))] = secret
        else:
            box.append(rng.choice([secret, {"name": secret}, [secret]]))
        return
    how = rng.randrange(3)
    if how == 0 or not box:
        box[secret] = rng.choice([1, secret, {"x": 1}])
    elif how == 1:
        box[rng.choice(["name", "owner", "coords", "note", "x" + secret[:3]])] = secret
    else:
        box[rng.choice(list(box))] = rng.choice([secret, {"name": secret}, [secret, 1]])


class PlantedSecretsTest(unittest.TestCase):
    """Stage 2 #1 as a property: whatever field a raw record grows, and wherever a name or a
    coordinate turns up (as a key, a value, or in place of a number), it never reaches a
    fixture. 2,000 random records, fixed seed."""

    def test_planted_secrets_never_leak(self):
        rng = random.Random(20261203)
        for case in range(2000):
            rec = record()
            secret = "Q" + "".join(rng.choice(string.ascii_letters) for _ in range(9))
            if rng.random() < 0.3:
                secret = f"{rng.randint(1, 9)}:{rng.randint(100, 499)}:{rng.randint(1, 15)}"
            for _ in range(rng.randint(1, 4)):
                plant(rec, secret, rng)
            try:
                fx = anonymize.anonymize(rec)
            except (TypeError, ValueError, AttributeError, KeyError):
                continue  # Malformed records may be rejected; rejecting leaks nothing.
            self.assertNotIn(secret, json.dumps(fx), f"case {case}")


if __name__ == "__main__":
    unittest.main()
