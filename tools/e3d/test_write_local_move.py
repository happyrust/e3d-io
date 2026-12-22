"""Controls for the local move matrix. No native evidence is generated."""
import json
from pathlib import Path
import tempfile
import unittest

import test_equipment_move as matrix


class LocalMove(unittest.TestCase):
    @staticmethod
    def staged(n):
        return {"phase": "move_staged", "data": {"expected": [
            {"session": n}, {"session": 1216},
        ]}}

    def test_dynamic_wrong_head_targets_the_primary_session_only(self):
        for n in (525, 533, 999):
            with self.subTest(n=n):
                before, after = matrix.wrong_head(self.staged(n))
                self.assertEqual(before, f'"session":{n}'.encode())
                self.assertEqual(after, f'"session":{n+1}'.encode())

    def test_ambiguous_or_unrelated_head_is_rejected(self):
        for bad in (self.staged(True), self.staged(1216), self.staged(0),
                    {"phase": "move_staged", "data": {"expected": []}},
                    dict(self.staged(533), phase="move_prepared")):
            with self.assertRaises(ValueError):
                matrix.wrong_head(bad)

    def test_historical_session_is_still_the_default(self):
        matrix.check_local_base(523, None, {}, {})
        with self.assertRaises(ValueError):
            matrix.check_local_base(531, None, {}, {})

    def test_ambiguous_baseline_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            pins = Path(tmp).resolve() / "pins.json"
            for data in ('"initial_session":523,"initial_session":531,"prepared":{"x":"a"}',
                         '"initial_session":531,"prepared":{"x":"b","x":"a"}'):
                pins.write_text('{"format":"e3d-local-move/1",' + data + ',"raw":{"y":"b"}}')
                with self.assertRaisesRegex(ValueError, "duplicate JSON field"):
                    matrix.check_local_base(531, pins, {"x": "a"}, {"y": "b"})
        with self.assertRaises(ValueError):
            matrix.check_local_base(523.0, None, {}, {})

    def test_local_replay_requires_exact_pinned_inputs_and_session(self):
        with tempfile.TemporaryDirectory() as tmp:
            pins = Path(tmp).resolve() / "pins.json"
            p, raw = {"prepared": "a"}, {"raw": "b"}
            pins.write_text(json.dumps({"format": "e3d-local-move/1", "initial_session": 531,
                                        "prepared": p, "raw": raw}), encoding="utf8")
            matrix.check_local_base(531, pins, p, raw)
            for n, source, frozen in [(523, p, raw), (531, {}, raw), (531, p, {})]:
                with self.assertRaisesRegex(ValueError, "local move inputs"):
                    matrix.check_local_base(n, pins, source, frozen)
