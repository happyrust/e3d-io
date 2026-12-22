"""Offline integrity tests for write_evidence.py."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

import write_evidence as gate


class Gate(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name).resolve()
        pins = {k: self.put(k, k) for k in gate.PINS}
        (self.root / "exemptions").write_bytes(gate.RULES.read_bytes())
        pins["exemptions"]["sha256"] = gate.RULES_SHA256
        self.doc = {"format": "e3d-write-evidence/1", "commit": "a" * 40, "pins": pins,
                    "expected": ["control"], "results": []}
        self.scopes = {x: {"diffs": 0, "unexempted": 0} for x in gate.SCOPES}
        self.row = dict(case="control", status="PASS", origin="current", commit=self.doc["commit"],
                        pins={n: p["sha256"] for n, p in pins.items()}, session=245, rust=True,
                        native_read=True, native_resume=True, engineering=True)

    def put(self, name, value):
        body = json.dumps(value).encode()
        (self.root / name).write_bytes(body)
        return {"file": name, "sha256": hashlib.sha256(body).hexdigest()}

    def run_gate(self):
        raw = {k: {"diff_count": row["diffs"], "unexempted_count": row["unexempted"],
                   "diffs": [{}] * row["diffs"]} for k, row in self.scopes.items()}
        raw["base"].update(base_writer_claim=0, writer_claims=[], first_unexempted_pages=[])
        self.scopes["base"]["base_writer_claim"] = 0
        raw["record"]["diffs"] = [
            {"exempt": False, "noun": "BRAN", "key": "explicit:CACHID"}
            for _ in range(raw["record"]["diff_count"])
        ]
        raw["table"]["compared"] = []
        if "page1" in raw:
            raw["page1"]["unexempted"] = []
        comparison = {"input_a": "native/db", "input_b": "rust/db",
                      "session_a": 245, "session_b": 245, "session": raw.pop("session"),
                      "page0": raw.pop("page0"), "content": raw,
                      "summary": {"scopes": self.scopes,
                                  "pass": not any(row["unexempted"] for row in self.scopes.values())}}
        for domain in ("session", "page0"):
            if domain in self.scopes:
                comparison[domain]["diffs"] = [{"word": i} for i in range(self.scopes[domain]["diffs"])]
                comparison[domain]["unexempted"] = list(range(self.scopes[domain]["unexempted"]))
        if getattr(self, "damage", False):
            comparison["content"]["table"]["diff_count"] = 9
        self.row["comparison"] = self.put("compare", comparison)
        self.doc["results"] = [self.put("result", self.row)]
        self.put("manifest", self.doc)
        return gate.report(self.root / "manifest")

    def test_table_cardinality_and_required_tables(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        table = data["content"]["table"]
        row = dict(table="CLAIM", entries_a=23931, entries_b=23932, diffs=0, unexempted=0)
        table["compared"] = [row]
        with self.assertRaisesRegex(ValueError, "cardinality"):
            gate.strict_result(data, 245, "ordinary")
        row["entries_b"] = 23931
        with self.assertRaisesRegex(ValueError, "SPAMAP"):
            gate.strict_result(data, 245, "move/7997/525")
        table["compared"].append(dict(row, table="SPAMAP"))
        self.assertTrue(gate.strict_result(data, 245, "move/7997/525"))
        table["compared"].pop(0)
        with self.assertRaisesRegex(ValueError, "CLAIM"):
            gate.strict_result(data, 245, "move/7997/525")
        # A named mandatory table cannot disappear into an untouched count.
        table["untouched"] = 2
        with self.assertRaisesRegex(ValueError, "CLAIM"):
            gate.strict_result(data, 245, "move/7997/525")

    def test_missing_claim_when_its_root_changed(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["session"].update(diffs=[dict(word=9, a=13, b=14)], unexempted=[])
        data["summary"]["scopes"]["session"]["diffs"] = 1
        with self.assertRaisesRegex(ValueError, "CLAIM"):
            gate.strict_result(data, 245, "control")
        data["content"]["table"]["compared"].append(dict(
            table="CLAIM", entries_a=1, entries_b=1, diffs=0, unexempted=0))
        self.assertTrue(gate.strict_result(data, 245, "control"))

    def test_table_presence_and_entry_deltas(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        detail = data["content"]["table"]
        for kind, a, b in [("only_a", 3, 2), ("only_b", 2, 3),
                           ("table_only_a", 0, None), ("table_only_b", None, 0)]:
            row = dict(table="NAME", entries_a=a, entries_b=b, diffs=1, unexempted=1)
            diff = dict(table="NAME", kind=kind, exempt=False, a=None, b=None)
            if kind.startswith("only_"):
                diff[kind[-1]] = [7]
            detail.update(compared=[row], diff_count=1, unexempted_count=1, diffs=[diff])
            data["summary"]["scopes"]["table"].update(diffs=1, unexempted=1)
            data["summary"]["pass"] = False
            self.assertFalse(gate.strict_result(data, 245, kind))
            row["entries_a"], row["entries_b"] = b, a
            with self.assertRaises(ValueError):
                gate.strict_result(data, 245, kind)

    def test_missing_inputs_cannot_be_declared_inapplicable(self):
        self.row.update(status="NOT_APPLICABLE", basis="missing fixture", origin="historical")
        with self.assertRaises(ValueError):
            self.run_gate()
        self.row["origin"] = "current"
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_frozen_exclusion_requires_matching_basis(self):
        self.doc["not_applicable"] = {"control": "non-spatial dictionary case"}
        self.row.update(status="NOT_APPLICABLE", basis="different")
        with self.assertRaises(ValueError):
            self.run_gate()
        self.row.update(basis="non-spatial dictionary case")
        self.assertEqual(self.run_gate()["status"], "BLOCKED")

    def test_clean_and_output(self):
        result = self.run_gate()
        self.assertEqual(result["status"], "PASS")
        dest = self.root / "summary"
        gate.render(result, dest)
        self.assertEqual(len(list(dest.iterdir())), 3)
        with self.assertRaises(FileExistsError):
            gate.render(result, dest)

    def test_omitted_round_blocks(self):
        self.doc["expected"].append("another")
        self.assertEqual(self.run_gate()["status"], "BLOCKED")

    def test_scope_missing(self):
        self.scopes.pop("page1")
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_mixed_inputs(self):
        self.row["pins"]["core"] = "0" * 64
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_summary_cannot_replace_missing_detail(self):
        self.damage = True
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_wrong_session(self):
        self.row["session"] = 246
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_historical_cannot_pass(self):
        self.row["origin"] = "historical"
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_damaged_pin(self):
        (self.root / "reader").write_text("wrong")
        with self.assertRaises(ValueError):
            self.run_gate()

    def test_no_exemption_for_existing_mismatches(self):
        for name in ("session", "record"):
            self.scopes[name] = {"diffs": 1, "unexempted": 1}
            self.assertEqual(self.run_gate()["status"], "FAIL")
            self.scopes[name] = {"diffs": 0, "unexempted": 0}

    def test_reason_required(self):
        self.row["status"] = "NOT_APPLICABLE"
        with self.assertRaises(ValueError):
            self.run_gate()


    def test_every_domain_must_agree_with_detail(self):
        from copy import deepcopy
        self.run_gate()
        comparison = gate.load(self.root / "compare")
        for name in gate.SCOPES:
            broken = deepcopy(comparison)
            broken["summary"]["scopes"][name]["diffs"] = 1
            with self.assertRaises(ValueError):
                gate.strict_result(broken, 245, "edited")
        malformed = deepcopy(comparison)
        malformed["summary"]["pass"] = False
        with self.assertRaises(ValueError):
            gate.strict_result(malformed, 245, "contradictory")

    def test_another_filename_cannot_reuse_the_same_comparison(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["input_a"] = "original/native.db"
        data["input_b"] = "original/rust.db"
        self.row["comparison"] = self.put("compare", data)
        self.doc["results"] = [self.put("result", self.row)]
        self.doc["expected"].append("second")
        self.row["case"] = "second"
        body = json.dumps(data, indent=3, sort_keys=True).encode()
        (self.root / "copy").write_bytes(body)
        self.row["comparison"] = {"file": "copy", "sha256": hashlib.sha256(body).hexdigest()}
        self.doc["results"].append(self.put("second", self.row))
        self.put("manifest", self.doc)
        with self.assertRaisesRegex(ValueError, "reused"):
            gate.report(self.root / "manifest")

    def test_matching_input_paths_do_not_prove_a_native_comparison(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["input_a"] = data["input_b"] = "same.db"
        with self.assertRaisesRegex(ValueError, "input"):
            gate.strict_result(data, 245, "same")

    def test_record_detail_cannot_hide_an_unexempted_change(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["summary"]["scopes"]["record"]["diffs"] = 1
        data["content"]["record"].update(
            compared=1, diff_count=1,
            diffs=[{"key": "explicit:CACHID", "noun": "BRAN", "exempt": False}],
        )
        with self.assertRaisesRegex(ValueError, "record"):
            gate.strict_result(data, 245, "bad record")

    def test_identical_number_with_different_inputs_is_a_distinct_capture(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["input_a"], data["input_b"] = "second/native.db", "second/rust.db"
        self.doc["expected"].append("second")
        self.row["case"] = "second"
        self.row["comparison"] = self.put("other", data)
        self.doc["results"].append(self.put("second", self.row))
        self.put("manifest", self.doc)
        self.assertEqual(gate.report(self.root / "manifest")["status"], "PASS")

    def test_prevsp_cannot_be_renamed_as_a_table_root_or_silently_ignored(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        scope = data["summary"]["scopes"]["session"]
        scope.update(diffs=1, table_root_page=0)
        data["session"]["diffs"] = [{"word": 1, "a": 38638, "b": 38635}]
        with self.assertRaisesRegex(ValueError, "unapproved"):
            gate.strict_result(data, 245, "prevsp")
        data["session"]["table_root_page"] = [{"word": 1, "table": "INDEX"}]
        scope["table_root_page"] = 1
        with self.assertRaisesRegex(ValueError, "index root"):
            gate.strict_result(data, 245, "prevsp")

    def test_frozen_rules_distinguish_timestamp_and_cachid(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["session"]["diffs"] = [{"word": 16, "a": 600, "b": 601}]
        data["summary"]["scopes"]["session"]["diffs"] = 1
        self.assertTrue(gate.strict_result(data, 245, "time"))
        data["content"]["record"].update(
            diff_count=1, diffs=[{"noun": "BRAN", "key": "explicit:CACHID", "exempt": True}],
        )
        data["summary"]["scopes"]["record"]["diffs"] = 1
        with self.assertRaisesRegex(ValueError, "unapproved record"):
            gate.strict_result(data, 245, "cache")

    def test_elements_and_page_one_cannot_hide_unexempted_changes(self):
        self.run_gate()
        for name, row in (("elements", {"refno": "24381/57710"}), ("page1", {"word": 8})):
            data = gate.load(self.root / "compare")
            data["content"][name].update(diff_count=1, diffs=[row])
            data["summary"]["scopes"][name]["diffs"] = 1
            with self.assertRaises(ValueError):
                gate.strict_result(data, 245, name)

    def test_same_windows_path_aliases_are_rejected_without_opening_the_file(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["input_a"] = r"\\?\D:\Capture\AMS0001_0001"
        data["input_b"] = "d:/capture/sub/../ams0001_0001"
        with self.assertRaisesRegex(ValueError, "identical comparison inputs"):
            gate.strict_result(data, 245, "alias")

    def test_invalid_exemption_file_cannot_be_repinned(self):
        self.doc["pins"]["exemptions"] = self.put("exemptions", ["session", 1])
        self.row["pins"]["exemptions"] = self.doc["pins"]["exemptions"]["sha256"]
        with self.assertRaisesRegex(ValueError, "wrong exemption table"):
            self.run_gate()

    def test_per_table_counts_cannot_contradict_the_global_total(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        detail = data["content"]["table"]
        table = {"table": "CLAIM", "entries_a": 1, "entries_b": 1, "diffs": 1, "unexempted": 0}
        detail["compared"] = [table]
        with self.assertRaisesRegex(ValueError, "table totals"):
            gate.strict_result(data, 245, "missing table details")
        detail.update(diff_count=1, diffs=[{
            "table": "CLAIM", "kind": "value", "element_noun": "DBMETA",
            "a": [4, 301], "b": [0, 301], "exempt": True,
        }])
        data["summary"]["scopes"]["table"]["diffs"] = 1
        self.assertTrue(gate.strict_result(data, 245, "documented claim"))
        detail["diffs"][0]["b"][1] = 302
        with self.assertRaisesRegex(ValueError, "unapproved table"):
            gate.strict_result(data, 245, "changed claim payload")

    def test_unexplained_base_pages_and_claims_are_distinct(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        detail = data["content"]["base"]
        scope = data["summary"]["scopes"]["base"]
        scope.update(diffs=2, base_writer_claim=1, unexempted=1)
        data["summary"]["pass"] = False
        detail.update(diff_count=2, unexempted_count=1, base_writer_claim=1,
                      first_unexempted_pages=[20],
                      writer_claims=[{"page": 21, "kind": "claim_owner",
                                      "words": [{"word": 3, "a": 4, "b": 0}]}])
        self.assertFalse(gate.strict_result(data, 245, "one unexplained"))
        detail["writer_claims"][0]["page"] = 20
        with self.assertRaisesRegex(ValueError, "invalid base pages"):
            gate.strict_result(data, 245, "duplicate page")

    def test_swapped_comparison_paths_cannot_count_twice(self):
        self.run_gate()
        data = gate.load(self.root / "compare")
        data["input_a"], data["input_b"] = data["input_b"], data["input_a"]
        self.doc["expected"].append("second")
        self.row["case"] = "second"
        self.row["comparison"] = self.put("reverse", data)
        self.doc["results"].append(self.put("second", self.row))
        self.put("manifest", self.doc)
        with self.assertRaisesRegex(ValueError, "reused"):
            gate.report(self.root / "manifest")

    def test_comparison_cannot_be_shared_by_multiple_runs(self):
        self.run_gate()
        self.doc["expected"].append("second")
        self.row["case"] = "second"
        self.doc["results"].append(self.put("second", self.row))
        self.put("manifest", self.doc)
        with self.assertRaises(ValueError):
            gate.report(self.root / "manifest")

if __name__ == "__main__":
    unittest.main()
