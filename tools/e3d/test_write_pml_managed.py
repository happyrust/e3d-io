"""Managed DN65: journal phase boundaries and refusal before a native read."""

import unittest

import check_pml_readback as check
import pml_managed as managed


class ManagedTests(unittest.TestCase):
    def test_success_requires_both_publications_and_final_confirmation(self):
        phases = [
            ("project_prepared", {"copy": False, "destination": None}),
            ("project_backed_up", {"count": 2}),
            ("project_staged", {}),
            ("publishing", {"dbno": 8000}),
            ("published", {"dbno": 8000}),
            ("publishing", {"dbno": 7997}),
            ("published", {"dbno": 7997}),
            ("project_verified", {"count": 2}),
        ]
        rows = [dict(phase=k, data=v) for k, v in phases]
        managed.complete(rows)
        for i in range(len(rows)):
            with self.subTest(i=i), self.assertRaises(ValueError):
                managed.complete(rows[:i] + rows[i + 1 :])
        for bad in (rows + [rows[-1]], [*rows[:3], *rows[5:7], *rows[3:5], rows[-1]]):
            with self.assertRaises(ValueError):
                managed.complete(bad)
        rows[0]["data"].update(copy=True, destination="D:/published")
        with self.assertRaises(ValueError):
            managed.complete(rows)
        rows.append(dict(phase="copy_published", data={"output": "D:/published"}))
        managed.complete(rows)
        rows[-1]["data"]["output"] = "D:/elsewhere"
        with self.assertRaises(ValueError):
            managed.complete(rows)

    def test_unknown_protocol_never_uses_legacy_recovery(self):
        with self.assertRaises(ValueError):
            managed.participants({"journal_format": "project/6"})

    def test_wrong_operation_is_not_an_expected_value(self):
        for name in check.ORDER:
            if name == "create":
                continue
            op = check.scenario(name)[3]
            wanted = check.expectations(name, op)
            with self.assertRaises(ValueError):
                check.expectations(name, {**op, "new": op["expected_old"]})
            self.assertTrue(wanted)
