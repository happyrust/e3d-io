"""Portable, offline candidate checks. All database inputs are read-only."""
import json
from pathlib import Path
import tempfile
import unittest

import write_candidate as c


class Candidate(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name).resolve()
        self.src = self.root / "src"
        self.src.mkdir()
        for file in ("writer", "reader", "core", "core3d", "schema", "inputs"):
            (self.src / file).write_bytes(file.encode())
        self.inputs = {k: self.src / k for k in c.PINS if k != "exemptions"}
        self.inputs["exemptions"] = c.RULES
        self.expected = ["move/7997/525", "move/8000/1216"]
        self.output = self.root / "bundle"

    def create(self):
        return c.freeze(self.output, self.inputs, self.expected, "a"*40, "b"*64)

    def test_missing_runs_block_and_manifest_relocates(self):
        self.create()
        target = self.root / "new"
        self.output.rename(target)
        report = c.inspect(target)
        self.assertEqual(report["status"], "BLOCKED")
        self.assertEqual(report["cases"], dict.fromkeys(self.expected, "NOT_RUN"))
        self.assertEqual(report["source_sha256"], "b"*64)

    def test_wrong_runtime_and_duplicate_cases_never_create_a_bundle(self):
        self.expected.append(self.expected[0])
        with self.assertRaises(ValueError):
            self.create()
        self.assertFalse(self.output.exists())
        self.expected.pop()
        self.inputs["exemptions"] = self.src / "reader"
        with self.assertRaises(ValueError):
            self.create()
        self.assertFalse(self.output.exists())

    def test_existing_output_and_changed_file_fail(self):
        self.create()
        with self.assertRaises(FileExistsError):
            self.create()
        (self.output / "pins" / "writer").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            c.inspect(self.output)

    def test_wrong_source_or_truncated_case_list_rejected(self):
        self.create()
        f = self.output / "manifest.json"
        doc = json.loads(f.read_bytes())
        doc["expected"].pop()
        f.write_text(json.dumps(doc), encoding="utf8")
        with self.assertRaises(ValueError):
            c.inspect(self.output)

    def test_cannot_smuggle_missing_or_changed_run(self):
        self.create()
        row = {"case": self.expected[0], "status": "BLOCKED", "origin": "current"}
        c.record(self.output, row)
        self.assertEqual(c.inspect(self.output)["cases"][self.expected[0]], "BLOCKED")
        with self.assertRaises(ValueError):
            c.record(self.output, row)
        with self.assertRaises(ValueError):
            c.record(self.output, {**row, "case": self.expected[1], "status": "PASS"})
        with self.assertRaises(ValueError):
            c.record(self.output, {**row, "case": self.expected[1], "commit": "f"*40})
        self.assertEqual(c.inspect(self.output)["cases"][self.expected[1]], "NOT_RUN")

    def test_runtime_loaded_files_must_agree(self):
        self.create()
        info = c.load(self.output / "manifest.json")
        row = {"case": self.expected[0], "status": "PASS", "origin": "current",
               "runtime": {"core": "0"*64, "core3d": info["pins"]["core3d"]["sha256"]}}
        with self.assertRaisesRegex(ValueError, "runtime"):
            c.record(self.output, row)

    def test_pass_needs_independent_pins_before_recording(self):
        self.create()
        info = c.load(self.output / "manifest.json")
        row = {"case": self.expected[0], "status": "PASS", "origin": "current",
               "candidate": info["candidate"], "commit": info["commit"],
               "runtime": {k: info["pins"][k]["sha256"] for k in ("core", "core3d")}}
        with self.assertRaisesRegex(ValueError, "original commit and pins"):
            c.record(self.output, row)
        self.assertFalse(list((self.output / "records").iterdir()))

    def test_incomplete_evidence_cannot_poison_a_later_record(self):
        self.create()
        manifest = self.output / "manifest.json"
        before = manifest.read_bytes()
        row = {"case": self.expected[0], "status": "INVALID", "origin": "current"}
        with self.assertRaises(ValueError):
            c.record(self.output, row)
        self.assertEqual(before, manifest.read_bytes())
        self.assertFalse(list((self.output / "records").iterdir()))
        c.record(self.output, {**row, "status": "BLOCKED"})
        self.assertEqual(c.inspect(self.output)["cases"][self.expected[0]], "BLOCKED")

    def test_invalid_case_policy_never_creates_a_bundle(self):
        key = self.expected[0]
        for bad in ({"required_tables": {key: ["CLAIM", "CLAIM"]}},
                    {"required_tables": {"unknown": ["CLAIM"]}},
                    {"required_tables": {key: []}},
                    {"not_applicable": {key: " "}},
                    {"not_applicable": {"unknown": "absent"}},
                    {"required_tables": {key: ["CLAIM"]}, "not_applicable": {key: "test"}}):
            with self.subTest(policy=bad):
                with self.assertRaises(ValueError):
                    c.freeze(self.output, self.inputs, {"expected": self.expected, **bad},
                             "a" * 40, "b" * 64)
                self.assertFalse(self.output.exists())

    def test_complete_pins_cannot_mask_a_broken_claim_comparison(self):
        from write_evidence import SCOPES
        key = self.expected[0]
        policy = {"expected": self.expected, "required_tables": {key: ["CLAIM", "SPAMAP"]}}
        c.freeze(self.output, self.inputs, policy, "a" * 40, "b" * 64)
        manifest = self.output / "manifest.json"
        before = manifest.read_bytes()
        info = c.load(manifest)
        pins = {k: v["sha256"] for k, v in info["pins"].items()}
        scopes = {k: dict(diffs=0, unexempted=0) for k in SCOPES}
        scopes["base"]["base_writer_claim"] = 0
        raw = {k: dict(diff_count=0, unexempted_count=0, diffs=[]) for k in SCOPES}
        raw["base"].update(base_writer_claim=0, writer_claims=[], first_unexempted_pages=[])
        for field in ("session", "page0", "page1"):
            raw[field]["unexempted"] = []
        claim = dict(table="CLAIM", entries_a=23931, entries_b=23932, diffs=0, unexempted=0)
        spatial = dict(table="SPAMAP", entries_a=4, entries_b=4, diffs=0, unexempted=0)
        comparison = {"input_a": "native/file", "input_b": "rust/file",
                      "session_a": 525, "session_b": 525, "session": raw.pop("session"),
                      "page0": raw.pop("page0"), "content": raw,
                      "summary": {"scopes": scopes, "pass": True}}
        row = dict(case=key, status="PASS", origin="current", commit=info["commit"],
                   candidate=info["candidate"], pins=pins, session=525, rust=True,
                   native_read=True, native_resume=True, engineering=True,
                   runtime={k: pins[k] for k in ("core", "core3d")})
        def submit(name, tables):
            raw["table"]["compared"] = tables
            path = self.output / name
            c.write_json(path, comparison)
            return c.record(self.output, dict(row, comparison=dict(file=name, sha256=c.digest(path))))
        for reason, tables in (("cardinality", [claim, spatial]), ("CLAIM", [spatial])):
            with self.assertRaisesRegex(ValueError, reason):
                submit(reason + ".json", tables)
            self.assertEqual(manifest.read_bytes(), before)
            self.assertFalse(list((self.output / "records").iterdir()))
            self.assertFalse((self.output / ".next.json").exists())
            self.assertFalse((self.output / ".record.lock").exists())
        claim["entries_b"] = claim["entries_a"]
        result = submit("control.json", [claim, spatial])
        self.assertEqual(result["cases"][key], "PASS")
        self.assertEqual(result["status"], "BLOCKED")

        # Even after repinning the result bytes, a direct manifest read must
        # not bypass the candidate verifier's native-module checks.
        doc = c.load(manifest)
        spec = doc["results"][0]
        record = self.output / spec["file"]
        data = c.load(record)
        data["runtime"]["core"] = "0" * 64
        record.write_text(json.dumps(data), encoding="utf8")
        spec["sha256"] = c.digest(record)
        manifest.write_text(json.dumps(doc), encoding="utf8")
        for verify in (lambda: c.report(manifest), lambda: c.inspect(self.output)):
            with self.assertRaisesRegex(ValueError, "runtime"):
                verify()

    def test_both_entry_points_require_the_same_candidate_identity(self):
        self.create()
        manifest = self.output / "manifest.json"
        original = c.load(manifest)
        for bad in (dict(original, source_sha256="f" * 64),
                    dict(original, required_tables={self.expected[0]: ["CLAIM"]}),
                    dict(original, not_applicable={self.expected[0]: "late change"}),
                    dict(original, candidate="a" * 64)):
            manifest.write_text(json.dumps(bad), encoding="utf8")
            for inspect in (lambda: c.report(manifest), lambda: c.inspect(self.output)):
                with self.assertRaisesRegex(ValueError, "candidate identity"):
                    inspect()

    def test_invalid_input_alias_rejected(self):
        self.inputs["writer"] = self.inputs["reader"]
        with self.assertRaises(ValueError):
            self.create()


if __name__ == "__main__":
    unittest.main()
