"""Offline controls for the routine map and release-log association."""
import unittest

import check_write_inventory as check


class Inventory(unittest.TestCase):
    def setUp(self):
        self.doc = (check.ROOT / "docs/write-routine-coverage.md").read_text("utf-8-sig")
        self.matrix = (check.ROOT / "docs/write-status-matrix.md").read_text("utf-8-sig")
        self.lines = [r for r in check.rows(self.doc) if r[0].isdigit()]
        self.native = {"core_sha256": "a6cf7129eace0d277ed877804109cd60322bdd7d0c62bb39ec94a05e97953c4f",
                       "rows": [dict(index=int(r[0]), fortran=r[1], routine=r[2]) for r in self.lines]}
        self.tests = {r[6]: True for r in self.lines if r[6] != "-"}

    def verify(self, text):
        return check.catalogue(text, self.native, check.matrix_index(self.matrix), self.tests, check.ROOT)

    def test_declared_entries(self):
        self.assertEqual(len(self.verify(self.doc)), 70)

    def test_missing_duplicate_wrong_routine(self):
        row = next(s for s in self.doc.splitlines() if s.startswith("| 137 |"))
        for text in (self.doc.replace(row, ""), self.doc + row + "\n",
                     self.doc.replace("db_open_write_db", "db_open_shared_db")):
            with self.assertRaises(ValueError):
                self.verify(text)

    def test_missing_test_evidence_or_source(self):
        for text in (self.doc.replace("src/write/transaction.rs", "src/write/missing_file.rs"),
                     self.doc.replace(self.lines[0][6], "tests/write_create.rs::nonexistent")):
            with self.assertRaises(ValueError):
                self.verify(text)
        self.tests[self.lines[0][6]] = False
        with self.assertRaisesRegex(ValueError, "not verified"):
            self.verify(self.doc)

    def test_missing_storage_type(self):
        with self.assertRaisesRegex(ValueError, "storage type"):
            check.matrix_index(self.matrix.replace("ST-08", "XX-08"))

    def test_two_missing_inputs_for_one_test_are_one_skip(self):
        raw = (" Running tests/live.rs (live.exe)\nrunning 3 tests\n"
               "SKIP: first.tsv missing\nSKIP: second.tsv missing\n"
               "test needs_both ... ok\n"
               "test diagnostic ... skipped: first.tsv missing\n"
               "more diagnostics\nSKIP: second.tsv missing\nok\n"
               "test real ... ok\n"
               "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n")
        counts = check.release_counts(raw)
        self.assertEqual(counts["actual_passes"], 1)
        self.assertEqual(len(counts["skips"]), 2)
        for entry in counts["skips"]:
            self.assertIn("first.tsv", entry)
            self.assertIn("second.tsv", entry)
        self.assertEqual(sum(check.test_results(raw).values()), 1)

    def test_identical_missing_file_in_distinct_tests_is_counted_twice(self):
        raw = (" Running tests/live.rs (live.exe)\nrunning 2 tests\n"
               "SKIP: missing.tsv\ntest one ... ok\n"
               "SKIP: missing.tsv\ntest two ... ok\n"
               "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n")
        counts = check.release_counts(raw)
        self.assertEqual(counts["skips"], ["SKIP: missing.tsv"] * 2)
        self.assertEqual(counts["actual_passes"], 0)

    def test_orphan_diagnostics_do_not_carry_over_to_the_next_group(self):
        raw = (" Running tests/live.rs (live.exe)\nrunning 1 test\n"
               "test one ... ok\nSKIP: stray\n"
               "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
               " Running tests/other.rs (other.exe)\nrunning 1 test\ntest two ... ok\n"
               "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n")
        with self.assertRaises(ValueError):
            check.release_counts(raw)

    def test_serial_skip_does_not_hide_the_next_test(self):
        raw = (" Running tests/hello.rs (test.exe)\n"
               "test first ... skipped: fixtures not installed: missing\nok\n"
               "test second ... ok\n"
               "test third ... diagnostics\nmore details\nok\n"
               "test fourth ... ignored, needs a project\n"
               "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n")
        self.assertEqual(check.test_results(raw), {
            "tests/hello.rs::first": False, "tests/hello.rs::second": True,
            "tests/hello.rs::third": True, "tests/hello.rs::fourth": False,
        })
        self.assertEqual(check.release_counts(raw), {
            "groups": 1, "passed": 3, "failed": 0, "ignored": 1, "actual_passes": 2,
            "skips": ["skipped: fixtures not installed: missing"],
        })
        with self.assertRaises(ValueError):
            check.test_results(raw.replace("more details\nok\n", ""))
        with self.assertRaises(ValueError):
            check.test_results(raw.replace("test second ... ok", "test second ... FAILED"))
        with self.assertRaises(ValueError):
            check.test_results(raw.replace("test second ... ok", "test first ... ok"))

    def test_missing_or_mixed_group_is_rejected(self):
        one = (" Running tests/a.rs (test.exe)\ntest first ... ok\n"
               "test result: ok. 1 passed; 0 failed; 0 ignored\n")
        with self.assertRaises(ValueError):
            check.test_results(one.split("test result:")[0] + one.replace("a.rs", "b.rs"))
        with self.assertRaises(ValueError):
            check.release_counts(one.replace("test result: ok.", "test result: FAILED."))
        with self.assertRaises(ValueError):
            check.release_counts(one.replace("1 passed", "0 passed").replace("... ok", "... SKIP: missing"))

    def test_next_cargo_header_can_precede_the_previous_stdout(self):
        raw = (" Running tests/a.rs (a.exe)\nrunning 1 test\n"
               " Running tests/b.rs (b.exe)\ntest same ... ok\n"
               "test result: ok. 1 passed; 0 failed; 0 ignored\n"
               "running 1 test\ntest same ... skipped: data\nok\n"
               "test result: ok. 1 passed; 0 failed; 0 ignored\n")
        self.assertEqual(check.test_results(raw), {
            "tests/a.rs::same": True, "tests/b.rs::same": False,
        })
        with self.assertRaises(ValueError):
            check.test_results(raw.replace(" (b.exe)\n", " (b.exe)\nrunning 1 test\n"))

    def test_binary_scope_and_skip(self):
        group = " Running tests/hello.rs (test.exe)\n{}test same ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored\n"
        raw = group.format("skipped: missing input\n") + group.replace("hello", "other").format("")
        self.assertEqual(check.test_results(raw), {"tests/hello.rs::same": False, "tests/other.rs::same": True})
        for bad in (raw + raw, raw.replace("0 failed", "1 failed"), raw.split("test result:")[0]):
            with self.assertRaises(ValueError):
                check.test_results(bad)


if __name__ == "__main__":
    unittest.main()
