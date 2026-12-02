"""Tests for tools/anonymize.py. Synthetic records only; run with `python3 tools/test_anonymize.py`."""

import json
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


if __name__ == "__main__":
    unittest.main()
