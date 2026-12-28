"""Offline checks for retained-session diagnostics."""
import unittest
import struct
import subprocess
import sys
from pathlib import Path
import tempfile
from unittest.mock import patch

import check_write_inputs as check


class RetainedReads(unittest.TestCase):
    def setUp(self):
        self.history = {"newest": 1214, "oldest": 1, "retained": 1214, "db_num": 8000, "db_type": "DESI",
                        "sessions": [{"sesno": n} for n in range(1214, 0, -1)]}
        self.element = {"selected_session_number": 1198, "refno": {"display": "24384/24873"},
                        "noun_name": "EQUI", "attributes": [{"name": "NAME", "value": "/1-CAM-043-BC"},
                                                           {"name": "POS", "value": [-1588, 20698, 1200]}]}
        tally = {"inserted": 0, "modified": 1, "deleted": 0}
        self.steps = {"steps": [{"from": {"sesno": n}, "to": {"sesno": n+1}, "tally": tally.copy(), "changes_total": 1}
                                for n in range(1193, 1198)]}
        self.s03 = {"old_snapshot_pos": [-1588, 20698, 1200], "receipt_sessions": [1198, 1199]}
        self.s04 = {"session_numbers": list(range(1, 1199)), "change_counts": tally,
                    "step_counts": [{"from": n, "to": n+1, **tally} for n in range(1193, 1198)]}

    def audit(self):
        return check.check_reads(self.history, self.element, self.steps["steps"][-1], self.steps,
                                 self.s03, self.s04)

    def test_retained_reads_never_claim_a_write_or_binding_run(self):
        result = self.audit()
        self.assertEqual(result["sessions"], 1198)
        self.assertEqual(result["s03_write"], "NOT_RUN")
        self.assertEqual(result["sdk_and_bindings"], "NOT_RUN")

    def test_mismatched_head_or_db(self):
        for field, value in (("db_num", 7997), ("newest", 1198), ("retained", 1213)):
            with self.subTest(field=field):
                original = self.history[field]
                self.history[field] = value
                with self.assertRaises(ValueError):
                    self.audit()
                self.history[field] = original

    def test_duplicate_session_and_wrong_target(self):
        self.history["sessions"][21]["sesno"] -= 1
        with self.assertRaisesRegex(ValueError, "retained session"):
            self.audit()
        self.history["sessions"][21]["sesno"] += 1
        self.element["selected_session_number"] = 1214
        with self.assertRaisesRegex(ValueError, "wrong S03"):
            self.audit()

    def test_false_total(self):
        self.steps["steps"][1]["changes_total"] = 2
        with self.assertRaisesRegex(ValueError, "inconsistent S04 total"):
            self.audit()

    def test_mismatched_values_and_short_history(self):
        self.element["attributes"].append(self.element["attributes"][1])
        with self.assertRaisesRegex(ValueError, "S03 POS"):
            self.audit()
        self.element["attributes"].pop()
        self.steps["steps"][0]["tally"]["modified"] = True
        with self.assertRaisesRegex(ValueError, "S04"):
            self.audit()
        self.steps["steps"].pop(0)
        with self.assertRaisesRegex(ValueError, "interval"):
            self.audit()


class LocalDiagnostic(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.home = Path(self.dir.name).resolve()
        self.db = self.home / "ams7997_0001"
        self.payload = bytearray(18 * 2048)
        struct.pack_into(">14I", self.payload, 0, 0, 2, 7997, 1, 1, 0, 0, 0, 0, 0, 15, 1, 4, 512)
        self.history = {"db_num": 7997, "db_type": "DESI", "newest": 525, "oldest": 1, "retained": 525}
        self.history["sessions"] = [{"sesno": n} for n in range(525, 0, -1)]
        for n, loc, prev in [(525, 15, 10), (524, 10, 5), (523, 5, 2)]:
            struct.pack_into(">9I", self.payload, loc * 2048, 3, prev, 1, n, 0, loc + 1, 1, loc - 1, 1)
            tail = {"base_sesno": n-1, "reason": 0}
            struct.pack_into(">2I", self.payload, loc * 2048 + 0x7f0, n-1, 0)
            self.history["sessions"][525-n].update(page=loc, previous_page=prev, index_root=loc-1,
                                                   end_page=loc+1, tail=tail)
        self.db.write_bytes(self.payload)

    def test_physical_history_is_independent_of_the_reader(self):
        before = self.db.read_bytes()
        rows = check.retained_window(self.db, self.history, 7997, 523, 525)
        self.assertEqual([r["sesno"] for r in rows], [523, 524, 525])
        self.assertEqual(rows[-1]["previous_page"], 10)
        self.assertEqual(rows[-1]["previous_end_page"], 11)
        self.assertEqual(rows[1]["appended"], {"other": 3})
        self.assertEqual(before, self.db.read_bytes())

    def test_wrong_physical_predecessor_and_forged_reader_reports_are_rejected(self):
        for field, value in [("page", 8), ("end_page", 9), ("previous_page", 4), ("index_root", 3),
                             ("sesno", 888)]:
            row = self.history["sessions"][1]
            with self.subTest(field=field), patch.dict(row, {field: value}), self.assertRaises(ValueError):
                check.retained_window(self.db, self.history, 7997, 523, 525)
        for name, value in [("reason", 15), ("base_sesno", True)]:
            with patch.dict(row["tail"], {name: value}), self.assertRaises(ValueError):
                check.retained_window(self.db, self.history, 7997, 523, 525)
        for off, value in [(15*2048+4, 2), (10*2048+20, 17), (40, 10)]:
            raw = self.payload.copy()
            struct.pack_into(">I", raw, off, value)
            self.db.write_bytes(raw)
            with self.subTest(offset=off), self.assertRaises(ValueError):
                check.retained_window(self.db, self.history, 7997, 523, 525)

    def test_pending_database_cannot_be_used_as_a_diagnostic(self):
        self.db.with_name("." + self.db.name + ".e3dio-pending").touch()
        with self.assertRaises(ValueError):
            check.retained_window(self.db, self.history, 7997, 523, 525)

    def test_isolated_cli_imports_its_own_modules_and_refuses_unpinned_input(self):
        for args in ([], ["--local-7997", str(self.db)]):
            run = subprocess.run([sys.executable, "-I", "-B", check.__file__,
                                  "--reader", str(self.db), "--reader-sha256", "0"*64,
                                  "--db", str(self.db), "--golden", str(self.home), *args],
                                 cwd=self.home, capture_output=True, timeout=30)
            self.assertEqual(run.returncode, 2, run.stderr)
            self.assertIn(b"BLOCKED", run.stderr)
            self.assertFalse(run.stdout)

    def test_no_implicit_fallback_to_a_newer_fixture(self):
        with self.assertRaises(ValueError), patch("subprocess.check_output", side_effect=AssertionError):
            check.audit(self.db, "0" * 64, self.db, self.home)

    def test_intervening_edits_must_be_checked_in_every_step(self):
        rows = [{"sesno": n, "page": n+10} for n in (523, 524, 525)]
        edits = {"steps": [dict(changes=[{"refno": "24381/1", "kind": "modified"}],
                                changes_total=1, changes_listed=1, tally=dict(modified=1, inserted=0, deleted=0),
                                **{"from": a, "to": b}) for a, b in zip(rows, rows[1:])]}
        self.assertEqual(check.intervening_edits(edits, rows), [["24381/1"], ["24381/1"]])
        for change in ({"changes": []}, {"changes_total": True}, {"changes_listed": 2},
                       {"changes": [{"refno": "24381/57710", "kind": "modified"}]},
                       {"changes": [{"refno": "24381/57737", "kind": "modified"}]},
                       {"from": {"sesno": 523, "page": 533}}):
            with self.subTest(change=change), patch.dict(edits["steps"][1], change), self.assertRaises(ValueError):
                check.intervening_edits(edits, rows)


if __name__ == "__main__":
    unittest.main()
