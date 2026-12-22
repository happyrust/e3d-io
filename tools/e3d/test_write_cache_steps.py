"""Offline X5 continuation checks use synthetic reports, never a live design session."""

import hashlib
import json
import struct
import tempfile
import unittest
import zipfile
from pathlib import Path

from verify_cache_steps import check_steps
from verify_equipment_move_evidence import page_layout


class CacheSteps(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve() / "first-0"
        self.cache = [1, 1, 1, 2, 3, 3]
        self.files = {}
        for side in ("native", "writer"):
            for n in range(243, 249):
                self.put(f"{side}/{n}/session.json", dict(
                    sesno=n, page=n * 10, previous_page=n * 10 - 10, end_page=n * 10 + 1,
                    tail=dict(base_sesno=n-1, reason=0)))
                if n > 243 and (side == "native" or n == 248):
                    self.tty(side, n)
            self.tty(side, "export")
        for n in range(244, 249):
            report = dict(input_a="E:/first-0/native/AvevaMarineSample/ams000/ams7999_0001",
                          input_b="E:/first-0/writer/AvevaMarineSample/ams000/ams7999_0001",
                          session_a=n, session_b=n, session_page_a=n*10, session_page_b=n*10,
                          session=dict(diffs=[], unexempted=[]), page0=dict(diffs=[], unexempted=[]))
            keys = ("base", "elements", "record", "table", "page1")
            report["content"] = {k: dict(diff_count=0, unexempted_count=0, diffs=[]) for k in keys}
            report["content"]["base"].update(base_writer_claim=0, writer_claims=[], first_unexempted_pages=[])
            report["content"]["base_session"] = 243
            report["content"]["record"]["compared"] = 1
            report["content"]["table"]["compared"] = []
            report["content"]["page1"]["unexempted"] = []
            scopes = {k: dict(diffs=0, unexempted=0) for k in (*keys, "session", "page0")}
            scopes["base"]["base_writer_claim"] = 0
            report["summary"] = {"pass": True, "scopes": scopes}
            self.put(f"diff-{n}.json", report)

    def put(self, name, data):
        self.files[name] = data
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data), encoding="utf-8")

    def tty(self, side, n, diagnostic=""):
        marker = f"{self.root.name} {side} {n}"
        path = self.root / side / str(n) / "attributes.log"
        path.parent.mkdir(parents=True, exist_ok=True)
        empty = "" if n == 246 else "C540 THIS BRANCH HAS NO COMPONENTS\n"
        last = "PIPE-EXPORTED" if n == "export" else "CREATE-DONE"
        path.write_text(f"X5-CE-BEGIN {marker}\nDate  21 Dec 2026 Time 01:00\n"
                        "BRANCH /E3DIO-X5-V2-BRAN\n A 10 HEAD  REFERENCE NOT SET\n"
                        f" B 10 TAIL REFERENCE NOT SET\n{empty}{diagnostic}END\nX5-CE-END {marker}\n{last}\n",
                        encoding="utf-8-sig")

    def verify(self, native=None):
        return check_steps(self.root, native or self.cache, self.cache)

    def test_continuation_compares_to_the_shared_243_copy(self):
        comparison = self.files["diff-246.json"]
        for invalid in (242, 245, 243.0, "243", True, None):
            with self.subTest(base=invalid):
                comparison["content"]["base_session"] = invalid
                self.put("diff-246.json", comparison)
                with self.assertRaisesRegex(ValueError, "base session"):
                    self.verify()
        comparison["content"]["base_session"] = 243
        self.put("diff-246.json", comparison)
        self.assertEqual(len(self.verify()), 5)

    def test_clean_and_intermediate_geometry_failure(self):
        self.assertTrue(all(r["strict"] and r["geometry"] for r in self.verify()))
        self.tty("native", 246, "ELBOW /V2-VERIFY-ELBO\n  E710 BAD LEAVE GEOMETRY\n")
        rows = self.verify()
        self.assertEqual([r["session"] for r in rows if not r["geometry"]], [246])
        self.assertTrue(all(r["strict"] for r in rows))
        self.assertIn("E710 BAD LEAVE GEOMETRY", rows[2]["diagnostics"]["native"])
        self.tty("writer", "export", "D410 BAD ARRIVE GEOMETRY\n")
        self.assertFalse(self.verify()[-1]["geometry"])

    def test_missing_repeated_and_mislabelled_check(self):
        path = self.root / "native/246/attributes.log"
        text = path.read_text(encoding="utf-8-sig")
        for bad in (text * 2, text.replace("246", "247"), text.replace("END\n", ""),
                    text.replace("A 10 HEAD  REFERENCE NOT SET", ""), text.replace("CREATE-DONE", "")):
            path.write_text(bad, encoding="utf-8")
            with self.assertRaises(ValueError):
                self.verify()
        path.unlink()
        with self.assertRaises(OSError):
            self.verify()

    def test_cache_discrepancy_must_be_reported_on_correct_side(self):
        cache = [1, 1, 99, 100, 101, 101]
        with self.assertRaisesRegex(ValueError, "CACHID"):
            self.verify(cache)
        for n in range(245, 249):
            d = self.files[f"diff-{n}.json"]
            d["summary"]["pass"] = False
            d["summary"]["scopes"]["record"].update(diffs=1, unexempted=1)
            d["content"]["record"].update(diff_count=1, unexempted_count=1, diffs=[
                dict(refno="24383/101743", key="explicit:CACHID", noun="BRAN", exempt=False,
                     a=[3072, cache[n-243]], b=[3072, self.cache[n-243]])])
            self.put(f"diff-{n}.json", d)
        self.assertEqual(sum(r["strict"] for r in self.verify(cache)), 1)
        d = self.files["diff-245.json"]
        d["content"]["record"]["diffs"][0]["b"] = [3072, 99]
        self.put("diff-245.json", d)
        with self.assertRaisesRegex(ValueError, "CACHID"):
            self.verify(cache)

    def test_writer_keeps_existing_cache_on_tail_only_move(self):
        with self.assertRaisesRegex(ValueError, "writer reset CACHID"):
            check_steps(self.root, [99, 99, 1, 2, 3, 3], [99, 99, 1, 2, 3, 3])

    def test_previous_page_difference_and_invalid_chain(self):
        h = self.files["native/245/session.json"]
        h.update(page=2452, end_page=2453)
        self.put("native/245/session.json", h)
        d = self.files["diff-245.json"]
        d["session_page_a"] = 2452
        self.put("diff-245.json", d)
        with self.assertRaisesRegex(ValueError, "session chain"):
            self.verify()
        h = self.files["native/246/session.json"]
        h["previous_page"] = 2452
        self.put("native/246/session.json", h)
        with self.assertRaisesRegex(ValueError, "PREVSP"):
            self.verify()
        d = self.files["diff-246.json"]
        d["session"] = dict(diffs=[dict(word=1, a=2452, b=2450)], unexempted=[1])
        d["summary"]["pass"] = False
        d["summary"]["scopes"]["session"].update(diffs=1, unexempted=1)
        self.put("diff-246.json", d)
        row = self.verify()[2]
        self.assertFalse(row["strict"])
        self.assertEqual(row["previous_pages"], [2452, 2450])
        d["session"]["diffs"][0]["a"] = 2453
        self.put("diff-246.json", d)
        with self.assertRaisesRegex(ValueError, "PREVSP"):
            self.verify()

    def test_reject_wrong_page_zero_record_count_and_exit_session(self):
        for name, edit in [
            ("diff-244.json", lambda d: d.update(session_page_b=1)),
            ("diff-245.json", lambda d: d["content"]["record"].update(compared=0)),
            ("native/247/session.json", lambda d: d["tail"].update(reason=15)),
        ]:
            original = self.files[name]
            changed = json.loads(json.dumps(original))
            edit(changed)
            self.put(name, changed)
            with self.assertRaises(ValueError):
                self.verify()
            self.put(name, original)
        self.verify()

    def test_reject_wrong_input_and_unreported_table_mismatch(self):
        d = self.files["diff-246.json"]
        orig = d["input_b"]
        d["input_b"] = orig.replace("first-0", "first-1")
        self.put("diff-246.json", d)
        with self.assertRaisesRegex(ValueError, "input"):
            self.verify()
        d["input_b"] = orig
        d["content"]["table"]["compared"] = [
            dict(table="CLAIM", entries_a=101, entries_b=100, diffs=0, unexempted=0)]
        self.put("diff-246.json", d)
        with self.assertRaisesRegex(ValueError, "cardinality"):
            self.verify()


class PageLayout(unittest.TestCase):
    def test_physical_pages_are_checked_against_both_capture_sides(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        files = {f"ams000\\ams{db}_0001": "a" * 64 for db in (7997, 8000)}
        deps = {"AvevaMarineSample\\" + k: {"sha256": v} for k, v in files.items()}
        (root / "preview.json").write_text(json.dumps({"dependencies": {"files": deps}}))
        row = dict(sesno=8, page=5, previous_page=1, index_root=4, end_page=5)
        events = [dict(db=db, round=0, native=row, writer=row) for db in ("peer", "design")]
        (root / "events.json").write_text(json.dumps(events))
        block = bytearray(6 * 2048)
        for page, kind, table in ((2, 5, 7618377), (3, 7, 0), (4, 5, 13387743)):
            struct.pack_into(">II", block, page * 2048, kind, table)
        struct.pack_into(">7I", block, 2048, 3, 0, 1, 7, 0, 2, 1)
        struct.pack_into(">10I", block, 5 * 2048, 3, 1, 1, 8, 0, 5, 1, 4, 1, 2)
        digest = hashlib.sha256(block).hexdigest()
        manifest = dict(block_size=1024**2, baseline=files, files={
            k: dict(original=v, bytes=len(block), changed_blocks=[[0, digest]]) for k, v in files.items()
        })
        for side in ("native", "writer"):
            path = root / f"capture-{side}-AvevaMarineSample.zip"
            with zipfile.ZipFile(path, "w") as z:
                z.writestr("manifest.json", json.dumps(manifest))
                z.writestr("blocks/" + digest, block)
            path.with_suffix(".json").write_text(json.dumps({"sha256": hashlib.sha256(path.read_bytes()).hexdigest()}))
        result = page_layout(root, root)
        self.assertEqual(len(result), 4)
        self.assertEqual(result[0]["between_sessions"], dict(CLAIM=1, DATA=1, INDEX=1))
        self.assertEqual(result[0]["leading_claim_pages"], 1)
        self.assertEqual(result[0]["previous_tail"], dict(CLAIM=1))
        self.assertEqual(result[0]["appended"], dict(DATA=1, INDEX=1))
        self.assertEqual(result[0]["appended_leading_claim"], 0)
        events[1]["writer"] = dict(row, previous_page=2)
        (root / "events.json").write_text(json.dumps(events))
        with self.assertRaisesRegex(ValueError, "session page disagrees"):
            page_layout(root, root)
        path.with_suffix(".json").write_text(json.dumps({"sha256": "b" * 64}))
        with self.assertRaisesRegex(ValueError, "wrong delta archive"):
            page_layout(root, root)


if __name__ == "__main__":
    unittest.main()
