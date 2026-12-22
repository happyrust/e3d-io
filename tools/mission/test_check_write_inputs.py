"""Offline checks for retained-session diagnostics."""
import unittest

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


if __name__ == "__main__":
    unittest.main()
