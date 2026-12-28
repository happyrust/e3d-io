"""Synthetic controls for the G1 coverage checker. Never an E3D acceptance run."""
import json
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch

import check_write_g1 as g
import g1_x5_fixture as fixture
import g1_move_fixture as movement
import g1_route_fixture as routing
import g1_change_fixture as changing
from write_g1_policy import ACTIONS, DBS, check_runtime, scenarios
from write_evidence import SCOPES


class G1(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="g")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.write = g.candidate.write_json
        self.digest = g.candidate.digest
        self.writer = self.root / "e3d-write.exe"
        self.reader = self.root / "e3d-descriptor.exe"
        self.schema = self.root / "schema"
        self.inputs = self.root / "inputs"
        for p in (self.writer, self.reader, self.schema):
            p.write_bytes(p.name.encode())
        self.bases = {act: {str(db): 100 for db in DBS} for act in ACTIONS}
        self.write(self.inputs, {"sample": "control", "change_bases": self.bases,
                                 "x5_variant": fixture.variant_pin(),
                                 "x5_baseline": fixture.initial(1),
                                 "move_source_sha256": movement.move.source_identity(movement.inputs())})
        self.runs = []
        self.creation_links = {}
        mock = patch.object(g.candidate, "source_state", return_value=("a" * 40, "b" * 64))
        mock.start()
        self.addCleanup(mock.stop)
        # Matrix controls exercise file binding. Specialist geometry is separately
        # checked without these stubs by the negative capture test.
        self.route_checks = {}
        self.route_patchers = {}
        for kind, module in (("reconnect", routing.routes.compare_reconnect),
                             ("reorient", routing.routes.compare_turn)):
            checker = patch.object(module, "check", return_value={})
            self.route_patchers[kind] = checker
            self.route_checks[kind] = checker.start()
            self.addCleanup(checker.stop)

    def make(self, env, token=None, *, preflight=True, change=None):
        folder = self.root / env
        runtime = self.root / (env + "-runtime")
        runtime.mkdir()
        for n in ("core.dll", "Core3D.dll", "des.exe"):
            (runtime / n).write_bytes((n + (env if n == "core.dll" else "")).encode())
        proof = None
        if preflight:
            proof = self.root / (env + "-proof")
            proof.mkdir()
            token = token or ("1" if env == "primary" else "2") * 32
            hashes = [self.digest(p) for p in (runtime / "des.exe", runtime / "core.dll", runtime / "Core3D.dll",
                                               self.schema, self.reader, self.writer)] + ["a" * 64] * 4
            names = ["des.exe", "core.dll", "Core3D.dll", "runner.cmd", "e3d-descriptor.exe",
                     "e3d-write.exe", "evarsAvevaMarineSample.bat", "ams000/ams7999_0001", "ams000/amssys", "ams000/amscom"]
            install = str(runtime)
            data = [{"Path": install + "/" + name, "Hash": h} for name, h in zip(names, hashes)]
            for index, path in ((4, self.reader), (5, self.writer)):
                data[index]["Path"] = str(path)
            self.write(proof / "inputs.json", data)
            (proof / "runner.pid").write_text("456\n", encoding="ascii")
            self.runtime(proof / "runtime.jsonl", "read.mac", 456, hashes[1], hashes[2])
            self.write(proof / "preflight.json", dict(token=token, ready=True, runner_exit=0, session=242,
                                                      install=install, core_sha256=hashes[1], core3d_sha256=hashes[2],
                                                      runner_sha256=hashes[3]))
            (proof / "read.log").write_text(
                f"PARITY-BEGIN {token}\nRef =24383/66458\nType PIPE\nPARITY-END {token}\n", encoding="utf8")
            if change:
                change(proof)
        result = g.freeze(folder, env, self.root, self.writer, self.reader, self.schema, self.inputs, runtime, proof)
        self.runs.append((folder, result["candidate"]))
        return folder

    @staticmethod
    def runtime(path, macro, pid, core, core3d):
        records = [dict(pid=pid, macro=macro), dict(module="core.dll", sha256=core),
                   dict(module="Core3D.dll", sha256=core3d), dict(exit=0)]
        path.write_text("".join(g.json.dumps(row) + "\n" for row in records), encoding="utf8")

    def check(self):
        (a, first), (b, second) = self.runs
        return g.verify(a, b, first, second)

    def record(self, folder, key, *, db=None, session=None, capture=None, op=None, prior=100,
               generic=False):
        doc = g.load(folder / "manifest.json")
        number, expected, _ = dict(scenarios(folder.name))[key]
        session = session or expected or prior + 1
        db = db or number
        capture = capture or key
        scopes = {name: dict(diffs=0, unexempted=0) for name in SCOPES}
        scopes["base"]["base_writer_claim"] = 0
        raw = {k: dict(diff_count=0, unexempted_count=0, diffs=[]) for k in SCOPES}
        raw["base"].update(base_writer_claim=0, writer_claims=[], first_unexempted_pages=[])
        if key.startswith("change/"):
            raw["base_session"] = prior
        elif key.startswith("x5/"):
            raw["base_session"] = 243 if "/resume/" in key else 242
        else:
            raw["base_session"] = {7997: 523, 8000: 1214}[number]
        for field in ("session", "page0", "page1"):
            raw[field]["unexempted"] = []
        raw["table"]["compared"] = [dict(table=t, entries_a=8, entries_b=8, diffs=0, unexempted=0)
                                    for t in ("CLAIM", "SPAMAP")]
        compare = {"input_a": f"{capture}/native/ams{db}_0001", "input_b": f"{capture}/writer/ams{db}_0001",
                   "session_a": session, "session_b": session, "session": raw.pop("session"),
                   "page0": raw.pop("page0"), "content": raw, "summary": {"scopes": scopes, "pass": True}}
        path = folder / (g.document_hash(key) + ".json")
        if "/resume/" in key:
            group = fixture.capture(self, folder, key.split("/")[3], compare)
            compare = g.load(group / f"diff-{session}.json")
        if key.startswith("move/"):
            ref, move_hash, receipt = movement.capture(self, folder, compare)
            move_index = (50, 100, 25, 0).index(int(key.split("/")[2]))
            role = "peer" if number == 7997 else "design"
            compare = g.load(ref / f"{role}-{move_index}.json")
            compare["session_a"] = compare["session_b"] = session
        pins = {k: v["sha256"] for k, v in doc["pins"].items()}
        if key.startswith(("reconnect/", "reorient/")):
            _, pair, route_run, route_hash = routing.capture(self, folder, key, compare, pins)
            compare = g.load(pair)
        if key.startswith("change/"):
            change, identity, change_hash, actual = changing.capture(self, folder, key, compare, pins, op)
            compare = g.load(actual)
            compare["content"]["base_session"] = prior
            compare["session_a"] = compare["session_b"] = session
        self.write(path, compare)
        if key.startswith("change/") and compare == g.load(actual):
            path.write_bytes(actual.read_bytes())
        result = dict(case=key, status="PASS", origin="current", commit=doc["commit"],
                      candidate=doc["candidate"], pins=pins, dbno=db, session=session, rust=True,
                      native_read=True, native_resume=True, engineering=True,
                      runtime={k: pins[k] for k in ("core", "core3d")},
                      comparison=dict(file=path.name, sha256=self.digest(path)))
        trace = path.with_suffix(".jsonl")
        pid = path.with_suffix(".pid")
        pid.write_text(str(1000 + len(doc["results"])), encoding="ascii")
        self.runtime(trace, "run.mac", int(pid.read_text()), pins["core"], pins["core3d"])
        if "/resume/" in key:
            step = group / "native" / str(session)
            trace.write_bytes((step / "runtime.jsonl").read_bytes())
            pid.write_bytes((step / "tty.pid").read_bytes())
            result["x5_sha256"] = fixture.pin(group.parent)
        if key.startswith("move/"):
            native = ref / "native" / f"move-{move_index}"
            trace.write_bytes((native / "runtime.jsonl").read_bytes())
            pid.write_bytes((native / "tty.pid").read_bytes())
            result.update(move_sha256=move_hash, first_save_sha256=receipt)
        if key.startswith(("reconnect/", "reorient/")):
            trace.write_bytes((route_run / "runtime.jsonl").read_bytes())
            pid.write_bytes((route_run / "tty.pid").read_bytes())
            result["route_sha256"] = route_hash
        if key.startswith("change/"):
            trace.write_bytes((change / "native/change/runtime.jsonl").read_bytes())
            pid.write_bytes((change / "native/change/tty.pid").read_bytes())
            result["change_sha256"] = change_hash
        result.update(runtime_log=dict(file=trace.name, sha256=self.digest(trace)),
                      pid_file=dict(file=pid.name, sha256=self.digest(pid)))
        if not generic and key.startswith("x5/") and "/create/" in key and (folder / "preflight").exists():
            if folder not in self.creation_links:
                target = folder / "x5/create"
                locations = fixture.creation_batch(self, folder, target, compare, independent=True,
                                                   label=capture if capture != key else folder.name)
                self.creation_links[folder] = fixture.creation_links(folder, locations)
            result.update(self.creation_links[folder][int(key.split("/")[-1])])
        if expected is None:
            result.update(prior_session=prior, operation_id=identity)
        # Write the simulated files directly. The audit must reject bad evidence
        # even if it did not come through the incremental recorder.
        row = folder / "records" / path.name
        self.write(row, result)
        doc["results"].append(dict(file="records/" + row.name, sha256=self.digest(row)))
        tmp = folder / "next.json"
        self.write(tmp, doc)
        tmp.replace(folder / "manifest.json")

    def prepare_row(self, folder, key, **options):
        # Make one complete capture, leaving it outside the candidate until record().
        manifest = folder / "manifest.json"
        original = manifest.read_bytes()
        self.record(folder, key, **options)
        path = folder / "records" / (g.document_hash(key) + ".json")
        row = g.load(path)
        path.unlink()
        manifest.write_bytes(original)
        return row

    def test_generic_path_cannot_replace_creation_originals(self):
        from write_evidence import report
        a = self.make("primary")
        self.make("secondary")
        key = "x5/primary/create/01"
        row = self.prepare_row(a, key, generic=True)
        # Unique, non-live paths and a matching PID used to bypass the V2 batch.
        path = a / "unverified.json"
        original = g.load(a / row["comparison"]["file"])
        original.update(input_a="D:/unique/native/ams7999_0001", input_b="D:/unique/writer/ams7999_0001")
        self.write(path, original)
        row["comparison"] = dict(file=path.name, sha256=self.digest(path))
        trace = a / "unverified.jsonl"
        pid = a / "unverified.pid"
        self.runtime(trace, "run.mac", 9232, row["pins"]["core"], row["pins"]["core3d"])
        pid.write_text("9232")
        row.update(runtime_log=dict(file=trace.name, sha256=self.digest(trace)),
                   pid_file=dict(file=pid.name, sha256=self.digest(pid)))
        manifest = a / "manifest.json"
        before = manifest.read_bytes()
        for status in ("PASS", "FAIL"):
            with self.subTest(status=status), self.assertRaisesRegex(ValueError, "X5 round"):
                g.candidate.record(a, dict(row, status=status))
            self.assertEqual(manifest.read_bytes(), before)
            self.assertFalse(list((a / "records").iterdir()))
        # Also catch a hand-edited manifest at both local and paired inspection.
        doc = g.load(manifest)
        entry = a / "records/claimed.json"
        self.write(entry, row)
        doc["results"].append(dict(file="records/claimed.json", sha256=self.digest(entry)))
        manifest.write_text(json.dumps(doc), encoding="utf8")
        for check in (lambda: g.candidate.inspect(a), lambda: report(manifest), self.check):
            with self.assertRaisesRegex(ValueError, "X5 round"):
                check()

    def test_per_round_collection_rechecks_all_originals(self):
        folder = self.make("primary")
        key = "x5/primary/create/01"
        row = self.prepare_row(folder, key)
        capture = folder / "x5/create"
        external = self.root / "source"
        capture.rename(external)
        last = external / "round-20/live/x5-v2"
        before = (folder / "manifest.json").read_bytes()
        for name, old, new in (("e3d.mac", b"SAVEWORK", b"FINISH"),
                               ("e3d-v2-branch.json", b'"CACHID"', b'"DUMMY"'),
                               ("io-v2-branch.json", b'"BRAN"', b'"PIPE"'),
                               ("diff_ams7999_0001.json", b'"SPAMAP"', b'"OTHER"'),
                               ("runtime.jsonl", b"e3d.mac", b"run.mac"),
                               ("project.report.json", b"101743", b"101745")):
            path = last / name
            original = path.read_bytes()
            self.assertIn(old, original)
            path.write_bytes(original.replace(old, new))
            try:
                with self.subTest(file=name), self.assertRaises((ValueError, KeyError)):
                    g.collect_x5(folder, external, "create", row["candidate"])
                self.assertFalse(capture.exists())
                self.assertEqual(before, (folder / "manifest.json").read_bytes())
            finally:
                path.write_bytes(original)
        result = g.collect_x5(folder, external, "create", row["candidate"])
        self.assertEqual(result["passed"], 20)
        row.update(result["rounds"]["1"])
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")
        (capture / "round-20/live/x5-v2/e3d.mac").unlink()
        with self.assertRaises(OSError):
            g.candidate.inspect(folder)

    def test_incomplete_preparation_history_cannot_score_creations(self):
        data = g.load(self.inputs)
        seed = data["x5_variant"]
        # An old variant still identifies the historical file, not all preparation runs.
        seed.pop("preparation_tokens")
        self.inputs.write_text(json.dumps(data), encoding="utf8")
        folder = self.make("primary")
        row = self.prepare_row(folder, "x5/primary/create/01")
        with self.assertRaisesRegex(ValueError, "missing X5 preparation"):
            g.candidate.record(folder, row)
        self.assertFalse(list((folder / "records").iterdir()))
        tokens = fixture.variant_pin()["preparation_tokens"]
        for incorrect in (tokens[:19], tokens[::-1], tokens[:19]+tokens[:1], [False]+tokens[1:]):
            seed["preparation_tokens"] = incorrect
            self.inputs.write_text(json.dumps(data), encoding="utf8")
            with self.subTest(invalid=incorrect), self.assertRaisesRegex(ValueError, "preparation"):
                g.freeze(self.root / "unused", "secondary", self.root, self.writer, self.reader,
                         self.schema, self.inputs, self.root)

    def test_creation_rejects_any_preparation_token_before_publishing(self):
        inputs = g.load(self.inputs)
        variant = inputs["x5_variant"]
        variant["preparation_tokens"][-1] = f"{5001:032x}"
        self.inputs.write_text(json.dumps(inputs), encoding="utf8")
        folder = self.make("primary")
        key = "x5/primary/create/02"
        row = self.prepare_row(folder, key)
        capture = folder / "x5/create"
        external = self.root / "original"
        capture.rename(external)
        with self.assertRaisesRegex(ValueError, "preparation"):
            g.collect_x5(folder, external, "create", row["candidate"])
        self.assertFalse(capture.exists())
        external.rename(capture)
        with self.assertRaisesRegex(ValueError, "preparation"):
            g.candidate.record(folder, row)
        self.assertFalse(list((folder / "records").iterdir()))

    @staticmethod
    def _difference(path, *, contradictory=False):
        diff = g.load(path)
        diff["summary"]["pass"] = contradictory
        diff["summary"]["scopes"]["record"].update(diffs=1, unexempted=1)
        diff["content"]["record"].update(compared=2, diff_count=1, unexempted_count=1, diffs=[
            dict(refno="24384/26732", noun="BRAN", key="explicit:CACHID",
                 a=[3072, 200], b=[3072, 1], exempt=False)])
        path.write_text(json.dumps(diff), encoding="utf8")

    def test_change_difference_retained_but_contradiction_blocked(self):
        import subprocess
        import sys
        from write_evidence import report

        folder = self.make("primary")
        self.make("secondary")
        key = "change/primary/disconnect-tail/copy/8000"
        row = self.prepare_row(folder, key)
        capture = folder / "changes/disconnect-tail/copy"
        external = self.root / "original"
        capture.rename(external)
        before = (folder / "manifest.json").read_bytes()

        def collect():
            return subprocess.run(
                [sys.executable, "-B", g.__file__, "collect-change", "--folder", folder,
                 "--source", external, "--scenario", "disconnect-tail", "--mode", "copy",
                 "--expected-id", row["candidate"]], cwd=self.root, capture_output=True)

        self._difference(external / "design.json", contradictory=True)
        bad = collect()
        self.assertEqual(bad.returncode, 2, bad.stderr)
        self.assertIn(b"BLOCKED", bad.stderr)
        self.assertFalse(capture.exists())
        self._difference(external / "design.json")
        result = collect()
        self.assertEqual(result.returncode, 1, result.stderr)
        out = json.loads(result.stdout)
        self.assertEqual((out["strict"], out["failed"]), (1, {key: {"record": 1}}))
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        self.assertTrue(capture.is_dir())
        row.update(out["rows"][key], status="FAIL", engineering=False)
        for field in ("change_sha256", "runtime_log", "comparison", "operation_id", "pins"):
            bad_row = dict(row)
            del bad_row[field]
            with self.subTest(field=field), self.assertRaises((ValueError, KeyError)):
                g.candidate.record(folder, bad_row)
            self.assertEqual(before, (folder / "manifest.json").read_bytes())
        recorded = g.candidate.record(folder, row)
        for data in (recorded, g.candidate.inspect(folder), report(folder / "manifest.json"), self.check()["primary"]):
            self.assertEqual(data["cases"][key], "FAIL")
            self.assertEqual(data["status"], "FAIL")
        (capture / "peer.json").unlink()
        with self.assertRaises(OSError):
            self.check()

    def test_route_differences_are_scored_without_skipping_geometry(self):
        import contextlib
        import io
        import sys
        folder = self.make("primary")
        self.make("secondary")
        for kind, end, step in (("reconnect", "tail-offset", ""), ("reorient", "head", "turn/")):
            with self.subTest(kind=kind):
                key = f"{kind}/primary/{end}/{step}8000"
                row = self.prepare_row(folder, key)
                capture = folder / "routes" / kind / end
                external = self.root / kind
                capture.rename(external)
                self._difference(external / step / "design.json")
                before = (folder / "manifest.json").read_bytes()
                checker = routing.routes.compare_reconnect if kind == "reconnect" else routing.routes.compare_turn
                with patch.object(checker, "check", side_effect=ValueError("invalid geometry")):
                    with self.assertRaisesRegex(ValueError, "invalid geometry"):
                        g.collect_route(folder, external, kind, end, row["candidate"])
                self.assertFalse(capture.exists())
                stdout = io.StringIO()
                command = [g.__file__, "collect-route", "--folder", str(folder), "--source", str(external),
                           "--kind", kind, "--end", end, "--expected-id", row["candidate"]]
                with patch.object(sys, "argv", command), contextlib.redirect_stdout(stdout):
                    self.assertEqual(g.main(), 1)
                out = json.loads(stdout.getvalue())
                self.assertEqual(out["failed"], {key: {"record": 1}})
                self.assertEqual(out["strict"], len(out["rows"]) - 1)
                self.assertEqual(before, (folder / "manifest.json").read_bytes())
                row.update(out["rows"][key])
                for field in ("route_sha256", "pid_file", "comparison"):
                    bad_row = dict(row, status="FAIL")
                    del bad_row[field]
                    with self.assertRaises((ValueError, KeyError)):
                        g.candidate.record(folder, bad_row)
                    self.assertEqual(before, (folder / "manifest.json").read_bytes())
                # A caller claiming PASS must not override the recomputed mismatch.
                if kind == "reorient":
                    row.update(status="FAIL", engineering=False)
                self.assertEqual(g.candidate.record(folder, row)["cases"][key], "FAIL")
                self.assertEqual(self.check()["primary"]["cases"][key], "FAIL")
                clean = key.replace("8000", "7997")
                peer = dict(row, case=clean, status="PASS", engineering=True)
                peer.update(out["rows"][clean])
                self.assertEqual(g.candidate.record(folder, peer)["cases"][clean], "PASS")

    def test_route_comparator_keeps_record_differences_only_for_g1(self):
        import contextlib

        folder = self.make("primary")
        key = "reconnect/primary/tail-offset/8000"
        self.prepare_row(folder, key)
        base = folder / "routes/reconnect/tail-offset"
        self._difference(base / "design.json")
        peer = g.load(base / "peer.json")
        peer["content"]["record"]["compared"] = 2
        (base / "peer.json").write_text(json.dumps(peer), encoding="utf8")
        self.route_patchers["reconnect"].stop()
        comp = routing.routes.compare_reconnect
        with contextlib.ExitStack() as stack:
            for name in ("verify_reports", "verify_native", "verify_maps", "check_exports"):
                stack.enter_context(patch.object(comp, name, return_value={}))
            with self.assertRaisesRegex(ValueError, "record differs"):
                comp.check(base, "tail-offset")
            result = comp.check(base, "tail-offset", retain_differences=True)
            self.assertFalse(result["sessions"]["design"]["pass"])
            self.assertTrue(result["sessions"]["peer"]["pass"])

    def test_failed_turn_still_reaches_the_actual_export_check(self):
        folder = self.make("primary")
        self.prepare_row(folder, "reorient/primary/head/create/8000")
        base = folder / "routes/reorient/head"
        self._difference(base / "create/design.json")
        peer = g.load(base / "create/peer.json")
        peer["content"]["record"]["compared"] = 2
        (base / "create/peer.json").write_text(json.dumps(peer), encoding="utf8")
        (base / "writer/create/attributes.log").write_bytes(b"wrong export")
        self.route_patchers["reorient"].stop()
        checker = routing.routes.compare_turn
        with self.assertRaisesRegex(ValueError, "create design record"):
            checker.check(base, "head")
        with self.assertRaisesRegex(ValueError, "create attributes"):
            checker.check(base, "head", retain_differences=True)

    def test_route_and_change_failures_require_originals_even_without_links(self):
        folder = self.make("primary")
        before = (folder / "manifest.json").read_bytes()
        for key in ("change/primary/delete-pipe/copy/8000", "reorient/primary/tail/return/7997",
                    "reconnect/primary/head-offset/8000"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                g.candidate.record(folder, dict(case=key, status="FAIL", origin="current"))
        self.assertEqual((folder / "manifest.json").read_bytes(), before)
        self.assertFalse(list((folder / "records").iterdir()))

    def test_change_strict_differences_all_scopes(self):
        folder = self.make("primary")
        key = "change/primary/disconnect-tail/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/disconnect-tail/copy"
        path = source / "design.json"
        self._difference(path)
        diff = g.load(path)
        for scope in SCOPES:
            diff["summary"]["scopes"][scope].update(diffs=1, unexempted=1)
            if scope not in ("page0", "session"):
                diff["content"][scope].update(diff_count=1, unexempted_count=1)
        for report in (diff["session"], diff["page0"], diff["content"]["page1"]):
            report.update(diffs=[dict(word=1, a=1002, b=1003)], unexempted=[1])
        diff["content"]["base"]["first_unexempted_pages"] = [12]
        diff["content"]["elements"]["diffs"] = [dict(refno="24384/26732", a="modified", b="rewritten")]
        table = diff["content"]["table"]
        table["compared"][0].update(diffs=1, unexempted=1)
        table["diffs"] = [dict(table="CLAIM", kind="value", key=[24384, 26732],
                               exempt=False, a=[0, 100], b=[0, 101])]
        changing.write(path, diff)
        external = self.root / "all-scopes"
        source.rename(external)
        out = g.collect_change(folder, external, "disconnect-tail", "copy", row["candidate"])
        self.assertEqual(out["failed"], {key: {scope: 1 for scope in SCOPES}})
        row.update(out["rows"][key])
        result = g.candidate.record(folder, row)
        self.assertEqual(result["cases"][key], "FAIL")
        self.assertEqual(set(result["diagnostics"][key]["unexempted"]), {f"{scope}: 1" for scope in SCOPES})
        from write_evidence import render
        report = self.root / "review"
        render(result, report)
        for suffix in ("md", "html"):
            summary = (report / ("summary." + suffix)).read_text(encoding="utf8")
            for scope in SCOPES:
                self.assertIn(f"unexempted · {scope}: 1", summary)

    def test_failed_record_requires_a_real_difference(self):
        folder = self.make("primary")
        key = "change/primary/delete-branch/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/delete-branch/copy"
        path = source / "design.json"
        self._difference(path)
        original = g.load(path)
        for defect in ("empty", "identical", "missing", "unreadable", "other_db", "no_records"):
            record = original["content"]["record"]["diffs"][0]
            changed = {"empty": {"exempt": False}, "identical": dict(record, a=record["b"]),
                       "missing": {k: v for k, v in record.items() if k != "b"}, "no_records": record,
                       "unreadable": dict(record, key="unreadable", a=None, b=None),
                       "other_db": dict(record, refno="24381/57801")}[defect]
            malformed = json.loads(json.dumps(original))
            malformed["content"]["record"]["diffs"] = [changed]
            if defect == "no_records":
                malformed["content"]["record"]["compared"] = 0
            path.write_text(json.dumps(malformed), encoding="utf8")
            row.update(status="FAIL", change_sha256=g.document_hash(changing.changes.snapshot(source)),
                       comparison=dict(file="changes/delete-branch/copy/design.json", sha256=self.digest(path)))
            with self.subTest(defect=defect), self.assertRaises((ValueError, KeyError)):
                g.candidate.record(folder, row)
            self.assertFalse(list((folder / "records").iterdir()))

    def test_record_checks_the_g1_contract_before_publishing(self):
        a = self.make("primary")
        key = "move/primary/50/7997"
        row = self.prepare_row(a, key)
        manifest = a / "manifest.json"
        before = manifest.read_bytes()
        comparison = a / row["comparison"]["file"]
        original = comparison.read_bytes()
        for field in ("base", "session", "dbno", "runtime_log", "pid_file", "process"):
            with self.subTest(field=field):
                record = dict(row)
                if field in ("base", "session"):
                    diff = g.load(comparison)
                    if field == "base":
                        diff["content"]["base_session"] = 999999
                    else:
                        record["session"] += 1
                        diff["session_a"] = diff["session_b"] = record["session"]
                    comparison.write_text(g.json.dumps(diff), encoding="utf8")
                    record["comparison"] = dict(row["comparison"], sha256=self.digest(comparison))
                elif field == "dbno":
                    record["dbno"] = 8000
                elif field == "process":
                    bad = a / "bad.pid"
                    bad.write_text("9000", encoding="ascii")
                    record["pid_file"] = dict(file=bad.name, sha256=self.digest(bad))
                else:
                    del record[field]
                try:
                    with self.assertRaises(ValueError):
                        g.candidate.record(a, record)
                finally:
                    comparison.write_bytes(original)
                self.assertEqual(manifest.read_bytes(), before)
                self.assertEqual(list((a / "records").iterdir()), [])
                for name in (".next.json", ".record.lock"):
                    self.assertFalse((a / name).exists())
        self.assertEqual(g.candidate.record(a, row)["cases"][key], "PASS")

    def test_local_capture_formats_are_not_native_inputs(self):
        for meta in ({"format": "local-only-move/1", "native": "NOT_RUN"},
                     {"format": "e3d-local-x5-geometry/1", "native": "NOT_RUN"},
                     {"format": "e3d-g1-readiness/1", "native_started": False},
                     {"scope": "local_only"}, {"scope": " LOCAL_ONLY "},
                     {"format": "e3d-local-inventory/1"}):
            with self.subTest(meta=meta), self.assertRaises(ValueError):
                g.check_native_source(meta)

    def test_local_diagnostics_cannot_be_admitted_with_a_preflight(self):
        for env, extra in [("primary", {"scope": "LOCAL_ONLY"}),
                           ("secondary", {"format": "e3d-local-retained/1"})]:
            data = g.load(self.inputs)
            data.pop("scope", None)
            self.inputs.write_text(json.dumps(dict(data, **extra)), encoding="utf8")
            with self.subTest(env=env), self.assertRaisesRegex(ValueError, "local"):
                self.make(env)
            self.assertFalse((self.root/env).exists())

    def test_local_inventory_is_allowed_only_as_blocked(self):
        self.inputs.write_text(json.dumps({"scope": "LOCAL_ONLY"}), encoding="utf8")
        self.make("primary", preflight=False)
        self.make("secondary", preflight=False)
        audit = self.check()
        self.assertEqual(audit["status"], "BLOCKED")
        self.assertEqual(audit["primary"]["counts"], {"NOT_RUN": 74})

    def test_recheck_rejects_local_inventory_even_with_fresh_digest(self):
        folder = self.make("primary")
        path = folder / "manifest.json"
        doc = g.load(path)
        inputs = folder / doc["pins"]["inputs"]["file"]
        data = g.load(inputs)
        data["scope"] = "LOCAL_ONLY"
        inputs.write_text(json.dumps(data), encoding="utf8")
        doc["pins"]["inputs"]["sha256"] = self.digest(inputs)
        doc["candidate"] = g.candidate.identity(doc)
        path.write_text(json.dumps(doc), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "local"):
            g.candidate.inspect(folder)

    def test_preflight_must_retain_the_reviewed_launcher_hash(self):
        def change_launcher(proof):
            path = proof / "inputs.json"
            inputs = g.load(path)
            inputs[3]["Hash"] = "0"*64
            path.write_text(json.dumps(inputs), encoding="utf8")

        def remove_review(proof):
            path = proof / "preflight.json"
            data = g.load(path)
            data.pop("runner_sha256")
            path.write_text(json.dumps(data), encoding="utf8")

        for env, change in (("primary", change_launcher), ("secondary", remove_review)):
            with self.subTest(env=env), self.assertRaisesRegex(ValueError, "launcher"):
                self.make(env, change=change)
            self.assertFalse((self.root/env).exists())

    def test_preflight_launcher_cannot_reuse_a_runtime_or_cli(self):
        def reuse(proof):
            path = proof / "inputs.json"
            items = g.load(path)
            items[3]["Hash"] = items[4]["Hash"]
            path.write_text(json.dumps(items), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "launcher"):
            self.make("primary", change=reuse)

    def test_record_never_promotes_a_candidate_without_preflight(self):
        a = self.make("primary", preflight=False)
        key = "x5/primary/create/01"
        row = self.prepare_row(a, key)
        with self.assertRaisesRegex(ValueError, "preflight"):
            g.candidate.record(a, row)
        self.assertEqual(g.candidate.inspect(a)["cases"][key], "NOT_RUN")
        result = g.candidate.record(a, dict(case=key, origin="current", status="BLOCKED"))
        self.assertEqual(result["cases"][key], "BLOCKED")

    def test_both_local_readers_check_a_handwritten_g1_row(self):
        from write_evidence import report
        a = self.make("primary")
        key = "x5/primary/create/01"
        self.record(a, key, session=244, generic=True)
        for inspect in (lambda: g.candidate.inspect(a), lambda: report(a / "manifest.json")):
            with self.assertRaisesRegex(ValueError, "wrong business session"):
                inspect()

    def test_collection_refuses_reusing_a_launch_without_consuming_the_case(self):
        a = self.make("primary")
        keys = ["x5/primary/create/01", "x5/primary/create/02"]
        first = self.prepare_row(a, keys[0])
        g.candidate.record(a, first)
        second = self.prepare_row(a, keys[1])
        before = (a / "manifest.json").read_bytes()
        with self.assertRaisesRegex(ValueError, "reused runtime"):
            g.candidate.record(a, dict(second, runtime_log=first["runtime_log"], pid_file=first["pid_file"]))
        self.assertEqual((a / "manifest.json").read_bytes(), before)
        self.assertEqual(g.candidate.record(a, second)["cases"][keys[1]], "PASS")

    def test_g1_namespace_cannot_downgrade_to_generic_comparisons(self):
        from write_evidence import report
        folder = self.make("primary")
        key = "x5/primary/create/01"
        row = self.prepare_row(folder, key)
        manifest = folder / "manifest.json"
        doc = g.load(manifest)
        del doc["g1_environment"]
        doc["candidate"] = row["candidate"] = g.candidate.identity(doc)
        manifest.write_text(g.json.dumps(doc), encoding="utf8")
        self.assertEqual(report(manifest)["status"], "BLOCKED")
        before = manifest.read_bytes()
        with self.assertRaisesRegex(ValueError, "G1 environment"):
            g.candidate.record(folder, row)
        self.assertEqual(manifest.read_bytes(), before)
        self.assertFalse(list((folder / "records").iterdir()))
        # Hand-write the same attempted row, keeping its original comparison.
        entry = folder / "records" / (g.document_hash(key) + ".json")
        self.write(entry, row)
        doc["results"].append(dict(file="records/" + entry.name, sha256=self.digest(entry)))
        manifest.write_text(g.json.dumps(doc), encoding="utf8")
        for fn in (lambda: report(manifest), lambda: g.candidate.inspect(folder)):
            with self.assertRaisesRegex(ValueError, "G1 environment"):
                fn()

    def test_declared_preflight_is_checked_even_before_the_first_row(self):
        folder = self.make("primary")
        self.assertEqual(g.candidate.inspect(folder)["status"], "BLOCKED")
        trace = folder / "preflight" / "runtime.jsonl"
        trace.write_bytes(trace.read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            g.candidate.inspect(folder)

    def test_record_and_verify_clis_reject_bad_runtime_without_consuming_a_slot(self):
        import subprocess
        import sys

        folder = self.make("primary")
        key = "move/primary/50/7997"
        row = self.prepare_row(folder, key)
        spec = self.root / "new-result.json"
        manifest = folder / "manifest.json"
        before = manifest.read_bytes()
        original = row.pop("runtime_log")
        self.write(spec, row)
        tool = str(Path(g.candidate.__file__).resolve())

        def invoke(*args):
            return subprocess.run([sys.executable, "-B", tool, *map(str, args)],
                                  cwd=self.root, capture_output=True)

        args = ("record", "--bundle", folder, "--result", spec)
        invalid = invoke(*args)
        self.assertEqual(invalid.returncode, 2, invalid.stdout)
        self.assertIn(b"missing runtime evidence", invalid.stderr)
        self.assertEqual(manifest.read_bytes(), before)
        self.assertEqual(list((folder / "records").iterdir()), [])
        row["runtime_log"] = original
        spec.write_text(g.json.dumps(row), encoding="utf8")
        recorded = invoke(*args)
        self.assertEqual(recorded.returncode, 0, recorded.stderr)
        self.assertEqual(g.json.loads(recorded.stdout)["cases"][key], "PASS")
        (folder / original["file"]).write_bytes(b"altered")
        for command in ([tool, "verify", "--bundle", folder],
                        [str(Path(tool).with_name("write_evidence.py")), "--manifest", manifest]):
            response = subprocess.run([sys.executable, "-B", *map(str, command)],
                                      cwd=self.root, capture_output=True)
            self.assertEqual(response.returncode, 2)
            self.assertIn(b"digest mismatch", response.stderr)

    def test_bad_runtime_cannot_consume_a_slot_or_pass_after_rehashing(self):
        folder = self.make("primary")
        self.make("secondary")
        key = "reconnect/primary/head-offset/7997"
        row = self.prepare_row(folder, key)
        manifest = folder / "manifest.json"
        before = manifest.read_bytes()
        trace = folder / row["runtime_log"]["file"]
        original = trace.read_bytes()
        variants = (original.replace(b'"pid":', b'"PID": 0, "pid":'),
                    original.replace(b'run.mac', b'RUN.MAC'),
                    original.replace(b'run.mac', b'e3d.mac'))
        for invalid in variants:
            self.assertNotEqual(original, invalid)
            trace.write_bytes(invalid)
            row["runtime_log"]["sha256"] = self.digest(trace)
            with self.assertRaises(ValueError):
                g.candidate.record(folder, row)
            self.assertEqual(manifest.read_bytes(), before)
            self.assertEqual(list((folder / "records").iterdir()), [])
            self.assertFalse((folder / ".next.json").exists())
            self.assertFalse((folder / ".record.lock").exists())

        trace.write_bytes(original)
        row["runtime_log"]["sha256"] = self.digest(trace)
        result = g.candidate.record(folder, row)
        self.assertEqual(result["cases"][key], "PASS")
        self.assertEqual(result["status"], "BLOCKED")
        self.assertEqual(g.candidate.inspect(folder)["cases"][key], "PASS")

        doc = g.load(manifest)
        item = doc["results"][0]
        entry = folder / item["file"]
        stored = g.load(entry)
        for invalid in variants:
            trace.write_bytes(invalid)
            stored["runtime_log"]["sha256"] = self.digest(trace)
            entry.write_text(g.json.dumps(stored), encoding="utf8")
            item["sha256"] = self.digest(entry)
            manifest.write_text(g.json.dumps(doc), encoding="utf8")
            frozen = manifest.read_bytes()
            with self.assertRaises(ValueError):
                g.candidate.inspect(folder)
            with self.assertRaises(ValueError):
                self.check()
            self.assertEqual(manifest.read_bytes(), frozen)

    def test_runtime_verifier_is_frozen_without_rewriting_old_candidate(self):
        import write_g1_policy as policy
        folder = self.make("primary")
        manifest = folder / "manifest.json"
        before = manifest.read_bytes()
        file_hash = policy.file_hash

        def changed(path):
            return "0" * 64 if path.name == "write_runtime_evidence.py" else file_hash(path)

        with patch.object(policy, "file_hash", side_effect=changed):
            with self.assertRaisesRegex(ValueError, "verifier"):
                g.candidate.inspect(folder)
        self.assertEqual(manifest.read_bytes(), before)
        self.assertEqual(g.candidate.inspect(folder)["status"], "BLOCKED")

    def test_invalid_runtime_object_is_not_a_python_traceback(self):
        import subprocess
        import sys

        folder = self.make("primary")
        row = self.prepare_row(folder, "x5/primary/create/01")
        trace = folder / row["runtime_log"]["file"]
        trace.write_text(trace.read_text().replace('"core.dll"', 'null'), encoding="utf8")
        row["runtime_log"]["sha256"] = self.digest(trace)
        spec = self.root / "invalid-runtime.json"
        self.write(spec, row)
        before = (folder / "manifest.json").read_bytes()
        proc = subprocess.run([sys.executable, "-B", g.candidate.__file__, "record",
                               "--result", spec, "--bundle", folder], capture_output=True)
        self.assertEqual(proc.returncode, 2)
        self.assertIn(b"BLOCKED", proc.stderr)
        self.assertNotIn(b"Traceback", proc.stderr)
        self.assertEqual((folder / "manifest.json").read_bytes(), before)

    def test_legacy_manifest_cannot_supply_a_g1_pass_by_stripping_the_candidate(self):
        from write_evidence import report
        folder = self.make("primary")
        key = "move/primary/50/7997"
        self.record(folder, key)
        manifest = folder / "manifest.json"
        doc = g.load(manifest)
        for field in ("candidate", "source_sha256", "g1_environment"):
            del doc[field]
        item = doc["results"][0]
        path = folder / item["file"]
        row = g.load(path)
        del row["candidate"], row["runtime"]
        path.write_text(g.json.dumps(row), encoding="utf8")
        item["sha256"] = self.digest(path)
        manifest.write_text(g.json.dumps(doc), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "G1 environment"):
            report(manifest)

    def test_unlabelled_blocked_candidate_remains_read_only_for_passes(self):
        folder = self.make("primary", preflight=False)
        manifest = folder / "manifest.json"
        doc = g.load(manifest)
        del doc["g1_environment"]
        doc["candidate"] = g.candidate.identity(doc)
        manifest.write_text(g.json.dumps(doc), encoding="utf8")
        self.assertEqual(g.candidate.inspect(folder)["status"], "BLOCKED")

    def test_environment_is_frozen_before_any_rows(self):
        folder = self.make("primary")
        manifest = folder / "manifest.json"
        doc = g.load(manifest)
        self.assertEqual(doc["g1_environment"], "primary")
        doc["g1_environment"] = "secondary"
        manifest.write_text(g.json.dumps(doc), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "candidate identity"):
            g.candidate.inspect(folder)

    def test_full_matrix_and_one_missing_database(self):
        for env in g.ENVIRONMENTS:
            folder = self.make(env)
            plan = g.policy(env)
            self.assertEqual(len(plan["required_tables"]), 12)
            self.assertEqual(sum(k.startswith("reorient/") for k in plan["expected"]), 12)
            self.assertEqual(sum(k.startswith("change/") for k in plan["expected"]), 20)
            for key in plan["expected"][:-1]:
                self.record(folder, key)
            if env == "secondary":
                partial = self.check()
                self.assertEqual(partial["status"], "BLOCKED")
                self.assertEqual(partial[env]["counts"], {"PASS": 73, "NOT_RUN": 1})
            self.record(folder, plan["expected"][-1])
        self.assertEqual(self.check()["status"], "PASS")

    def test_no_preflight_and_mislabelled_result(self):
        a = self.make("primary", preflight=False)
        self.make("secondary", preflight=False)
        self.assertEqual(self.check()["primary"]["counts"], {"NOT_RUN": 74})
        self.record(a, "x5/primary/create/01")
        with self.assertRaisesRegex(ValueError, "without read-only preflight"):
            self.check()

    def test_base_session_is_independent_of_the_result_session(self):
        a = self.make("primary")
        self.make("secondary")
        for key, base in (("x5/primary/create/01", 242),
                          ("move/primary/50/7997", 523),
                          ("move/primary/0/8000", 1214),
                          ("x5/primary/resume/variant/248", 243),
                          ("reconnect/primary/tail-offset/8000", 1214),
                          ("reorient/primary/head/return/7997", 523),
                          ("change/primary/delete-pipe/copy/8000", 100)):
            self.record(a, key)
            row = a / "records" / (g.document_hash(key) + ".json")
            diff = a / g.load(row)["comparison"]["file"]
            manifest = a / "manifest.json"
            compare, record, doc = (g.load(p) for p in (diff, row, manifest))
            original = diff.read_bytes()
            item = next(x for x in doc["results"] if x["file"] == "records/" + row.name)

            def write_base(value):
                if value is None:
                    compare["content"].pop("base_session", None)
                else:
                    compare["content"]["base_session"] = value
                if type(value) is int and value == base:
                    diff.write_bytes(original)
                else:
                    diff.write_text(g.json.dumps(compare), encoding="utf8")
                record["comparison"]["sha256"] = self.digest(diff)
                row.write_text(g.json.dumps(record), encoding="utf8")
                item["sha256"] = self.digest(row)
                manifest.write_text(g.json.dumps(doc), encoding="utf8")

            for bad in (None, base-1, 999999, True, float(base), str(base)):
                write_base(bad)
                with self.subTest(key=key, base=bad), self.assertRaisesRegex(ValueError, "base session"):
                    self.check()
            write_base(base)
            self.assertEqual(self.check()["primary"]["counts"]["PASS"], len(doc["results"]))

    def test_wrong_session(self):
        a = self.make("primary")
        self.make("secondary")
        self.record(a, "move/primary/25/7997", session=526)
        with self.assertRaisesRegex(ValueError, "wrong business session"):
            self.check()

    def test_wrong_database(self):
        a = self.make("primary")
        self.make("secondary")
        self.record(a, "reorient/primary/head/create/7997", db=8000)
        with self.assertRaisesRegex(ValueError, "DBNO"):
            self.check()

    def test_collect_route_requires_real_comparator_and_rechecks_after_copy(self):
        import write_g1_routes as routes
        folder = self.make("primary")
        key = "reorient/primary/head/turn/8000"
        row = self.prepare_row(folder, key)
        capture = folder / "routes/reorient/head"
        external = self.root / "original"
        capture.rename(external)
        before = (folder / "manifest.json").read_bytes()
        args = folder, external, "reorient", "head", row["candidate"]
        with patch.object(routes.compare_turn, "check", side_effect=ValueError("invalid native RVM")):
            with self.assertRaisesRegex(ValueError, "invalid native RVM"):
                g.collect_route(*args)
        self.assertFalse(capture.exists())
        self.assertFalse((folder / ".record.lock").exists())
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        check = self.route_checks["reorient"]
        check.reset_mock()
        out = g.collect_route(*args)
        self.assertEqual(out["runs"], 9)
        self.assertEqual(len(out["rows"]), 6)
        self.assertEqual(out["route_sha256"], row["route_sha256"])
        check.assert_called_once()
        self.assertEqual(check.call_args.args[1], "head")
        with self.assertRaisesRegex(ValueError, "already present"):
            g.collect_route(*args)
        for field in ("comparison", "pid_file", "runtime_log"):
            row[field] = out["rows"][key][field]
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")
        moved = self.root / "relocated"
        shutil.copytree(folder, moved)
        shutil.rmtree(external)
        self.assertEqual(g.candidate.inspect(moved)["cases"][key], "PASS")
        (moved / "routes/reorient/head/writer/return/pipe.rvm").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "route evidence digest"):
            g.candidate.inspect(moved)
        self.assertEqual(g.candidate.inspect(folder)["cases"][key], "PASS")

    def test_route_capture_rejects_rehashed_mismatch_without_taking_slot(self):
        import write_g1_routes as routes
        folder = self.make("primary")
        key = "reconnect/primary/tail-offset/7997"
        row = self.prepare_row(folder, key)
        capture = folder / "routes/reconnect/tail-offset"
        before = (folder / "manifest.json").read_bytes()
        for name, value in [
            ("preflight-sha256.json", b"{}"),
            ("native/change/run.mac", b"FINISH"),
            ("writer/export/run.mac", (capture / "native/export/run.mac").read_bytes()),
            ("writer/export/runtime.jsonl", b"{}"),
            ("native/export/tty.pid", b"42"),
            ("design.json", (capture / "peer.json").read_bytes()),
            ("peer.json", (capture / "design.json").read_bytes()),
        ]:
            with self.subTest(file=name):
                file = capture / name
                original = file.read_bytes()
                try:
                    file.write_bytes(value)
                    changed = dict(row, route_sha256=g.document_hash(routes.snapshot(capture, "reconnect", "tail-offset")))
                    with self.assertRaises(ValueError):
                        g.candidate.record(folder, changed)
                    self.assertEqual((folder / "manifest.json").read_bytes(), before)
                    self.assertFalse(list((folder / "records").iterdir()))
                    self.assertFalse((folder / ".next.json").exists())
                finally:
                    file.write_bytes(original)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_synthetic_route_without_geometry_cannot_pass_real_audit(self):
        folder = self.make("primary")
        other = self.make("secondary")
        for dest, key in ((folder, "reconnect/primary/head-offset/8000"),
                          (other, "reorient/secondary/tail/create/7997")):
            self.record(dest, key)
            self.assertEqual(g.candidate.inspect(dest)["cases"][key], "PASS")
            self.route_patchers[key.split("/")[0]].stop()
            with self.assertRaises((ValueError, TypeError, KeyError)):
                g.candidate.inspect(dest)
        with self.assertRaises((ValueError, TypeError, KeyError)):
            self.check()

    def test_route_rejects_runtime_from_another_step_and_unrelated_comparison(self):
        folder = self.make("primary")
        key = "reorient/primary/tail/create/8000"
        row = self.prepare_row(folder, key)
        wrong = self.prepare_row(folder, "reorient/primary/tail/turn/8000")
        before = (folder / "manifest.json").read_bytes()
        with self.assertRaisesRegex(ValueError, "route capture"):
            g.candidate.record(folder, dict(row, runtime_log=wrong["runtime_log"], pid_file=wrong["pid_file"]))
        path = folder / row["comparison"]["file"]
        doc = g.load(path)
        doc["ignored_metadata"] = "not in the original export"
        path.write_text(g.json.dumps(doc), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "route capture"):
            g.candidate.record(folder, dict(row, comparison=dict(row["comparison"], sha256=self.digest(path))))
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        self.assertFalse(list((folder / "records").iterdir()))

    def test_route_collector_cli_refuses_missing_exports_before_publication(self):
        import subprocess
        import sys

        folder = self.make("primary")
        key = "reconnect/primary/head-offset/7997"
        row = self.prepare_row(folder, key)
        external = self.root / "incomplete"
        target = folder / "routes/reconnect/head-offset"
        target.rename(external)
        (external / "writer/export/pipe.rvm").unlink()
        before = (folder / "manifest.json").read_bytes()
        command = [sys.executable, "-B", g.__file__, "collect-route", "--kind", "reconnect",
                   "--end", "head-offset", "--expected-id", row["candidate"],
                   "--folder", str(folder), "--source", str(external)]
        result = subprocess.run(command, cwd=self.root, capture_output=True)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn(b"BLOCKED", result.stderr)
        self.assertNotIn(b"Traceback", result.stderr)
        self.assertFalse(target.exists())
        self.assertFalse(list(folder.glob(".collect-route-*")))
        self.assertFalse((folder / ".record.lock").exists())
        self.assertEqual((folder / "manifest.json").read_bytes(), before)

    def test_route_capture_cannot_reuse_an_export_launch(self):
        import write_g1_routes as routes

        folder = self.make("primary")
        key = "reconnect/primary/head-offset/8000"
        row = self.prepare_row(folder, key)
        capture = folder / "routes/reconnect/head-offset"
        for filename in ("tty.pid", "runtime.jsonl"):
            shutil.copyfile(capture / "native/change" / filename, capture / "writer/export" / filename)
        row["route_sha256"] = g.document_hash(routes.snapshot(capture, "reconnect", "head-offset"))
        with self.assertRaisesRegex(ValueError, "reused route process"):
            g.candidate.record(folder, row)
        self.assertFalse(list((folder / "records").iterdir()))

    def test_route_receipts_require_the_original_capture(self):
        for kind, step in (("reconnect", "head-offset"), ("reorient", "tail/return")):
            with self.subTest(kind=kind):
                folder = self.make("primary" if kind == "reconnect" else "secondary")
                key = f"{kind}/{folder.name}/{step}/8000"
                row = self.prepare_row(folder, key)
                row.pop("route_sha256", None)
                before = (folder / "manifest.json").read_bytes()
                with self.assertRaisesRegex(ValueError, "route originals"):
                    g.candidate.record(folder, row)
                self.assertEqual(before, (folder / "manifest.json").read_bytes())
                self.assertFalse(list((folder / "records").iterdir()))
                self.assertFalse((folder / ".next.json").exists())
                self.assertFalse((folder / ".record.lock").exists())

    def test_move_originals_required_even_if_acceptance_flags_are_true(self):
        folder = self.make("primary")
        key = "move/primary/50/7997"
        row = self.prepare_row(folder, key)
        before = (folder / "manifest.json").read_bytes()
        for field in ("move_sha256", "first_save_sha256"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                g.candidate.record(folder, {k: v for k, v in row.items() if k != field})
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        self.assertFalse(list((folder / "records").iterdir()))
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_collect_move_is_private_relocatable_and_checks_archived_originals(self):
        folder = self.make("primary")
        self.make("secondary")
        key = "move/primary/50/8000"
        row = self.prepare_row(folder, key)
        source = self.root / "capture"
        (folder / "move").rename(source)
        archive = self.root / "originals"
        (source / "first-save").rename(archive)
        original = archive / movement.first.relative(8000)
        saved = original.read_bytes()

        def collect(first=row["first_save_sha256"]):
            return g.collect_move(folder, source, archive, first, row["candidate"])

        with self.assertRaises(ValueError):
            collect("0"*64)
        for bad in (saved[:-1], movement.sample(8000, 1217), movement.sample(7997, 525)):
            original.write_bytes(bad)
            with self.assertRaises(ValueError):
                collect()
            self.assertFalse((folder / "move").exists())
        original.write_bytes(saved)
        for rel in ("preflight-sha256.json", "events.json", "native/move-1/runtime.jsonl",
                    "state/equipment-abc-10-0/journal.jsonl", "peer-3.json", "writer/export-0/check.log"):
            file = source / rel
            content = file.read_bytes()
            file.unlink()
            try:
                with self.subTest(rel=rel), self.assertRaises((OSError, ValueError)):
                    collect()
                self.assertFalse((folder / "move").exists())
            finally:
                file.write_bytes(content)
        result = collect()
        self.assertEqual(result["strict"], 8)
        self.assertEqual(len(result["rows"]), 8)
        self.assertFalse((folder / "move/native/AvevaMarineSample").exists())
        self.assertEqual(g.candidate.inspect(folder)["cases"][key], "NOT_RUN")
        with self.assertRaises(ValueError):
            collect()
        row.update(result["rows"][key])
        g.candidate.record(folder, row)
        new = self.root / "relocated"
        folder.rename(new)
        self.runs[0] = new, row["candidate"]
        self.assertEqual(self.check()["primary"]["cases"][key], "PASS")
        original = new / "move/first-save" / movement.first.relative(7997)
        original.write_bytes(b"changed")
        for reader in (self.check, lambda: g.candidate.inspect(new)):
            with self.assertRaises(ValueError):
                reader()

    def test_move_cli_reopens_all_exports_and_refuses_changed_geometry(self):
        import subprocess
        import sys

        folder = self.make("primary")
        key = "move/primary/50/7997"
        row = self.prepare_row(folder, key)
        source = self.root / "capture"
        (folder / "move").rename(source)
        command = [sys.executable, "-s", "-B", g.__file__, "collect-move", "--folder", folder,
                   "--source", source, "--archive", source / "first-save", "--expected-id",
                   row["candidate"], "--first-save-sha256", row["first_save_sha256"]]
        before = (folder / "manifest.json").read_bytes()
        for file, old, bad in (
                ("native/export-2/pipe.rvm", b"PRIM", b"truncated"),
                ("writer/export-3/attributes.log", b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"),
                ("writer/export-1/check.log", b"NO DATA INCONSISTENCIES", b"D400 SHORT TUBE"),
                ("native/export-1/historical-57737.json", b"596.16", b"596.17"),
                ("writer/export-2/spatial.json", b'"agree": 5', b'"agree": 3')):
            path = source / file
            saved = path.read_bytes()
            try:
                path.write_bytes(saved[:24] if file.endswith(".rvm") else saved.replace(old, bad))
                self.assertNotEqual(saved, path.read_bytes())
                result = subprocess.run(command, cwd=self.root, capture_output=True)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertNotIn(b"Traceback", result.stderr)
                self.assertEqual(before, (folder / "manifest.json").read_bytes())
                self.assertFalse((folder / "move").exists())
            finally:
                path.write_bytes(saved)
        result = subprocess.run(command, cwd=self.root, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        batch = g.json.loads(result.stdout)
        self.assertEqual((batch["runs"], batch["history"], batch["strict"]), (15, 24, 8))
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        row.update(batch["rows"][key])
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_move_failed_comparison_keeps_real_previous_pages(self):
        folder = self.make("primary")
        self.make("secondary")
        key = "move/primary/100/7997"
        row = self.prepare_row(folder, key)
        ref = folder / "move"
        events = g.load(ref / "events.json")
        events[0]["writer"].update(page=9, end_page=9)
        events[2]["writer"].update(previous_page=9)
        events[2]["strict"] = 1
        (ref / "events.json").write_text(g.json.dumps(events))
        first = g.load(ref / "peer-0.json")
        first["session_page_b"] = 9
        (ref / "peer-0.json").write_text(g.json.dumps(first))
        journal = next((ref / "state").glob("*/journal.jsonl"))
        previous = ""
        lines = []
        for raw in journal.read_bytes().splitlines():
            body = g.json.loads(raw)
            item = body["item"]
            if item["phase"] == "move_staged":
                item["data"]["expected"][0].update(page=9, end=9)
            item["previous"] = previous
            payload = g.json.dumps(item, separators=(",", ":")).encode()
            previous = movement.hashlib.sha256(payload).hexdigest()
            lines.append(b'{"digest":"' + previous.encode() + b'","item":' + payload + b'}\n')
        journal.write_bytes(b"".join(lines))
        diff = g.load(ref / "peer-1.json")
        diff["summary"]["pass"] = False
        diff["summary"]["scopes"]["session"] = dict(diffs=1, unexempted=1)
        diff["session"] = dict(diffs=[dict(word=1, a=10, b=9)], unexempted=[1])
        (ref / "peer-1.json").write_text(g.json.dumps(diff))
        source = self.root / "captured"
        ref.rename(source)
        out = g.collect_move(folder, source, source / "first-save", row["first_save_sha256"], row["candidate"])
        self.assertEqual(out["strict"], 7)
        row.update(out["rows"][key], status="FAIL", engineering=False)
        result = g.candidate.record(folder, row)
        for report in (result, g.candidate.inspect(folder), self.check()["primary"]):
            self.assertEqual(report["cases"][key], "FAIL")
            self.assertIn("native 10, writer 9", report["diagnostics"][key]["PREVSP"][0])

    def test_invalid_move_evidence_does_not_publish(self):
        folder = self.make("primary")
        key = "move/primary/25/8000"
        row = self.prepare_row(folder, key)
        baseline = (folder / "manifest.json").read_bytes()
        ref = folder / "move"
        for name, op in (
                ("pins.json", lambda x: x[2].update(Hash="a"*64)),
                ("inputs.json", lambda x: x[1].update(Hash="b"*64)),
                ("preflight-sha256.json", lambda x: x.update({"read.log": "c"*64})),
                ("events.json", lambda x: x[6]["native"].update(previous_page=888)),
                ("events.json", lambda x: x[7].update(lift=1)),
                ("events.json", lambda x: x[4].update(db="design")),
                ("events.json", lambda x: x.pop()),
                ("design-0.json", lambda x: x.update(input_b=x["input_a"])),
                ("design-2.json", lambda x: x["content"].update(base_session=1215))):
            path = ref / name
            original = path.read_bytes()
            try:
                item = g.load(path)
                op(item)
                path.write_text(g.json.dumps(item), encoding="utf8")
                digest = g.document_hash(movement.move.snapshot(ref, ref / "first-save"))
                with self.subTest(name=name), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row, move_sha256=digest))
                self.assertEqual((folder / "manifest.json").read_bytes(), baseline)
                self.assertFalse(list((folder / "records").iterdir()))
            finally:
                path.write_bytes(original)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_change_cli_collects_portable_receipts_and_rejects_rehashed_bad_records(self):
        import subprocess
        import sys

        folder = self.make("primary")
        key = "change/primary/disconnect-tail/copy/8000"
        row = self.prepare_row(folder, key)
        target = folder / "changes/disconnect-tail/copy"
        outside = self.root / "actual"
        target.rename(outside)
        command = [sys.executable, "-B", g.__file__, "collect-change", "--folder", str(folder),
                   "--source", str(outside), "--scenario", "disconnect-tail", "--mode", "copy",
                   "--expected-id", row["candidate"]]
        before = (folder / "manifest.json").read_bytes()
        receipt = outside / "recovery.json"
        raw = receipt.read_bytes()
        changing.write(receipt, dict(g.load(receipt), finalised=False))
        result = subprocess.run(command, cwd=self.root, capture_output=True)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn(b"BLOCKED", result.stderr)
        self.assertFalse(target.exists())
        self.assertFalse(list(folder.glob(".collect-change-*")))
        self.assertFalse((folder / ".record.lock").exists())
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        receipt.write_bytes(raw)
        result = subprocess.run(command, cwd=self.root, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = g.json.loads(result.stdout)
        self.assertEqual(len(manifest["rows"]), 2)
        row.update(manifest["rows"][key])
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")
        moved = self.root / "m"
        shutil.copytree(folder, moved)
        self.assertEqual(g.candidate.inspect(moved)["cases"][key], "PASS")
        (moved / "changes/disconnect-tail/copy/writer/reopen/check.log").write_text("changed")
        with self.assertRaisesRegex(ValueError, "change evidence digest"):
            g.candidate.inspect(moved)
        self.assertEqual(g.candidate.inspect(folder)["cases"][key], "PASS")

    def test_change_originals_reject_rehashed_corruption_before_recording(self):
        folder = self.make("primary")
        key = "change/primary/delete-pipe/copy/7997"
        row = self.prepare_row(folder, key)
        capture = folder / "changes/delete-pipe/copy"
        before = (folder / "manifest.json").read_bytes()
        journal = capture / "state" / row["operation_id"] / "journal.jsonl"
        events = [g.json.loads(line)["item"] for line in journal.read_bytes().splitlines()]
        original = journal.read_bytes()
        def refused():
            changed = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(capture)))
            with self.assertRaises((ValueError, KeyError, TypeError)):
                g.candidate.record(folder, changed)
            self.assertEqual((folder / "manifest.json").read_bytes(), before)
            self.assertFalse(list((folder / "records").iterdir()))
            self.assertFalse((folder / ".record.lock").exists())
            self.assertFalse((folder / ".next.json").exists())
        for index, value in [(3, {"dbno": 7997}), (7, {"count": 1}), (8, {"output": "D:/other"})]:
            with self.subTest(event=index):
                changing.chain(journal, [(e["phase"], value if i == index else e["data"])
                                         for i, e in enumerate(events)])
                refused()
                journal.write_bytes(original)
        for file, field, bad in [
            ("recovery.json", "finalised", False),
            ("recovery.json", "replay_allowed", True),
            ("commit.json", "copy", False),
            ("commit.json", "operation_id", "foreign"),
            ("preview.json", "target", "24384/42"),
            ("peer.json", "session_b", 999),
            ("design.json", "input_b", "D:/other/ams8000_0001"),
        ]:
            with self.subTest(file=file, field=field):
                path = capture / file
                raw = path.read_bytes()
                changing.write(path, dict(g.load(path), **{field: bad}))
                refused()
                path.write_bytes(raw)
        for name in ["native/reopen/tty.pid", "writer/reopen/run.mac", "native/change/attributes.log",
                     "writer/reopen/attributes.log", "writer/reopen/check.log"]:
            with self.subTest(path=name):
                path = capture / name
                raw = path.read_bytes()
                path.write_bytes(b"invalid")
                refused()
                path.write_bytes(raw)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_identical_wrong_readbacks_do_not_prove_the_requested_change(self):
        folder = self.make("primary")
        key = "change/primary/disconnect-head/copy/8000"
        row = self.prepare_row(folder, key)
        capture = folder / "changes/disconnect-head/copy"
        before = (folder / "manifest.json").read_bytes()
        for side in ("native", "writer"):
            log = capture / side / "reopen/attributes.log"
            marker = log.read_text().splitlines()[-1]
            log.write_text("BRANCH /OTHER/B1\n" + marker + "\n", encoding="ascii")
        row["change_sha256"] = g.document_hash(changing.changes.snapshot(capture))
        with self.assertRaises(ValueError):
            g.candidate.record(folder, row)
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        self.assertFalse(list((folder / "records").iterdir()))

    def test_change_local_proof_does_not_promote_native_acceptance(self):
        folder = self.make("primary")
        key = "change/primary/delete-branch/copy/8000"
        self.prepare_row(folder, key)
        source = folder / "changes/delete-branch/copy"
        snapshot = (folder / "manifest.json").read_bytes()
        (source / "native").rename(self.root / "withheld-native")
        result = changing.changes.facts.local_check(source, "delete-branch", "copy")
        self.assertTrue(result["writer_verified"])
        self.assertFalse(result["production_accepted"])
        self.assertEqual(result["native_preflight"], "NOT_RUN")
        self.assertEqual(snapshot, (folder / "manifest.json").read_bytes())
        with self.assertRaises(OSError):
            changing.changes.snapshot(source)

    def test_change_requires_both_actual_nozzle_bounds_and_historical_entries(self):
        folder = self.make("primary")
        key = "change/primary/move-multi/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/move-multi/copy"
        before = (folder / "manifest.json").read_bytes()
        for side in ("native", "writer"):
            path = source / side / "reopen/peer.json"
            value = g.load(path)
            value["after"]["24381/57801"]["entries"][0][6] -= 1
            changing.write(path, value)
        row["change_sha256"] = g.document_hash(changing.changes.snapshot(source))
        with self.assertRaisesRegex(ValueError, "translated spatial bounds"):
            g.candidate.record(folder, row)
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        self.assertFalse(list((folder / "records").iterdir()))

    def test_matching_tty_records_with_false_peer_are_refused(self):
        folder = self.make("primary")
        key = "change/primary/disconnect-head/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/disconnect-head/copy"
        for side in ("native", "writer"):
            path = source / side / "reopen/attributes.log"
            original = path.read_text()
            self.assertIn("Cref Nulref", original)
            path.write_text(original.replace("Cref Nulref", "Cref =24384/26732"), encoding="ascii")
        row["change_sha256"] = g.document_hash(changing.changes.snapshot(source))
        with self.assertRaisesRegex(ValueError, "wrong TTY"):
            g.candidate.record(folder, row)
        self.assertFalse(list((folder / "records").iterdir()))

    def test_change_marker_and_coordinate_are_not_check_codes(self):
        folder = self.make("primary")
        key = "change/primary/disconnect-head/copy/8000"
        row = self.prepare_row(folder, key)
        capture = folder / "changes/disconnect-head/copy"
        for side in ("native", "writer"):
            path = capture / side / "reopen/attributes.log"
            path.write_text("E 1200 N 3400 U 10\n" + path.read_text(), encoding="ascii")
        row["change_sha256"] = g.document_hash(changing.changes.snapshot(capture))
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_change_rejects_identical_rehashed_errors_on_both_sides(self):
        folder = self.make("primary")
        before = (folder / "manifest.json").read_bytes()
        for action in ACTIONS:
            key = f"change/primary/{action}/copy/8000"
            row = self.prepare_row(folder, key)
            capture = folder / "changes" / action / "copy"
            for failure in ("history", "session", "target", "members", "name", "spatial", "peer", "missing"):
                with self.subTest(action=action, failure=failure):
                    originals = {}
                    for side in ("native", "writer"):
                        name = "peer" if failure == "peer" else "design"
                        path = capture / side / "reopen" / (name + ".json")
                        originals[path] = path.read_bytes()
                        value = g.load(path)
                        branch, parent, nozzle = "24384/26732", "24384/26731", "24381/57801"
                        result = value["after"]
                        if failure == "history":
                            value["before"][branch]["record"]["attrs"]["TPOS"][0] += 1
                        elif failure == "session":
                            value["session"] += 1
                        elif failure == "target":
                            result[branch] = value["before"][branch]
                        elif failure == "members":
                            ref = parent if action != "delete-pipe" else "24384/47"
                            result[ref]["record"]["members"].append("24384/10")
                        elif failure == "name":
                            result[parent]["lookup"] = "24384/100"
                        elif failure == "spatial":
                            result[branch]["entries"] = [[42, 24384, 1111, 0, 0, 0, 0, 10, 10, 10, 0]]
                        elif failure == "peer":
                            result[nozzle]["record"]["attrs"]["CREF"] = "24384/100"
                        else:
                            del result[branch]
                        changing.write(path, value)
                    changed = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(capture)))
                    with self.assertRaises((KeyError, ValueError, TypeError)):
                        g.candidate.record(folder, changed)
                    self.assertEqual(before, (folder / "manifest.json").read_bytes())
                    self.assertFalse(list((folder / "records").iterdir()))
                    self.assertFalse((folder / ".record.lock").exists())
                    self.assertFalse((folder / ".next.json").exists())
                    for path, raw in originals.items():
                        path.write_bytes(raw)

    def test_change_macro_requires_the_exact_edit_and_all_checks(self):
        folder = self.make("primary")
        manifest = (folder / "manifest.json").read_bytes()
        for action, command, wrong in [
            ("delete-branch","DELETE BRAN","DELETE PIPE"),
            ("delete-pipe","DELETE PIPE","DELETE BRAN"),
            ("disconnect-head","DISCONNECT HEAD","DISCONNECT TAIL"),
            ("disconnect-tail","DISCONNECT TAIL","DISCONNECT HEAD"),
            ("move-multi","TPOS E 1 N 2 U 53","TPOS E 1 N 2 U 52")]:
            key = f"change/primary/{action}/copy/8000"
            row = self.prepare_row(folder, key)
            source = folder / "changes" / action / "copy"
            for launch, old, bad in (("native/change",command,""), ("native/change",command,wrong),
                                     ("native/change",command,command+"\n"+command),
                                     ("native/reopen","CHECK CE\n",""), ("writer/reopen","CHECK CE","SAVEWORK")):
                with self.subTest(action=action, launch=launch, edit=bad):
                    path = source / launch / "run.mac"
                    original = path.read_bytes()
                    self.assertIn(old, path.read_text())
                    path.write_text(path.read_text().replace(old, bad, 1), encoding="ascii")
                    changed = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(source)))
                    with self.assertRaises(ValueError):
                        g.candidate.record(folder, changed)
                    self.assertEqual((folder / "manifest.json").read_bytes(),manifest)
                    self.assertFalse((folder / ".record.lock").exists())
                    self.assertFalse(list((folder / "records").iterdir()))
                    path.write_bytes(original)

    def test_move_space_cannot_be_replaced_by_matching_bad_geometry(self):
        folder = self.make("primary")
        key = "change/primary/move-multi/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/move-multi/copy"
        before = (folder / "manifest.json").read_bytes()
        for fault in ("position", "catalogue", "world", "entry", "hash", "session"):
            originals = {}
            for side in ("native", "writer"):
                path = source / side / "reopen/move-space-24384-26732.json"
                originals[path] = path.read_bytes()
                doc = g.load(path)
                if fault == "position":
                    doc["segments"][0]["ends_mm"][0][1] += 50.
                elif fault == "world":
                    doc["origin_mm"][2] += 10.
                elif fault == "entry":
                    doc["entries"]["24384/26732"][0][9] += 10
                elif fault == "hash":
                    doc["sha256"] = "0"*64
                elif fault == "catalogue":
                    doc["catalogues"][0]["sha256"] = "0"*64
                else:
                    doc["session"] += 1
                changing.write(path,doc)
            updated = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(source)))
            with self.subTest(fault=fault), self.assertRaises(ValueError):
                g.candidate.record(folder,updated)
            self.assertEqual(before,(folder/"manifest.json").read_bytes())
            self.assertFalse(list((folder/"records").iterdir()))
            for path, raw in originals.items():
                path.write_bytes(raw)

    def test_matching_tube_errors_do_not_reserve_a_change_slot(self):
        folder = self.make("primary")
        key = "change/primary/move-multi/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/move-multi/copy"
        before = (folder / "manifest.json").read_bytes()
        for side in ("native", "writer"):
            reopen = source / side / "reopen"
            design = g.load(reopen / "design.json")
            space = g.load(reopen / "move-space-24384-26732.json")
            for entry in (design["after"]["24384/26732"]["entries"][0],
                          space["entries"]["24384/26732"][0]):
                entry[9] -= 250
            changing.write(reopen / "design.json", design)
            changing.write(reopen / "move-space-24384-26732.json", space)
        row["change_sha256"] = g.document_hash(changing.changes.snapshot(source))
        with self.assertRaisesRegex(ValueError, "tube bounds"):
            g.candidate.record(folder, row)
        self.assertEqual(before, (folder / "manifest.json").read_bytes())
        self.assertFalse(list((folder / "records").iterdir()))
        self.assertFalse((folder / ".record.lock").exists())

    def test_catalogue_evidence_cannot_drop_the_tube_spec_database(self):
        folder = self.make("primary")
        key = "change/primary/move-multi/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/move-multi/copy"
        initial = (folder / "manifest.json").read_bytes()
        for part in ("before", "native/reopen", "writer/reopen"):
            path = source / part / "move-space-24384-26732.json"
            doc = g.load(path)
            doc["segments"][0]["spec"]["spec"] = "15192/838807"
            changing.write(path, doc)
        changed = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(source)))
        with self.assertRaisesRegex(ValueError, "outside mounted"):
            g.candidate.record(folder, changed)
        self.assertEqual(initial, (folder / "manifest.json").read_bytes())
        self.assertFalse(list((folder / "records").iterdir()))

    def test_rehashed_wrong_moving_port_cannot_be_recorded_or_replayed(self):
        folder = self.make("primary")
        row = self.prepare_row(folder, "change/primary/move-multi/copy/8000")
        source = folder / "changes/move-multi/copy"
        manifest = (folder / "manifest.json").read_bytes()
        paths = [source / part / "design.json" for part in ("before", "native/reopen", "writer/reopen")]
        original = {p: p.read_bytes() for p in paths}
        for field, wrong in (("TBOR", 80.), ("TDIR", [1., 0., 0.]), ("TCON", dict(raw=0, text="BWD"))):
            for p in paths:
                doc = json.loads(original[p])
                for view in ("before", "after"):
                    doc[view]["24384/26732"]["record"]["attrs"][field] = wrong
                changing.write(p, doc)
            candidate = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(source)))
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "moving port"):
                g.candidate.record(folder, candidate)
            self.assertEqual(manifest, (folder / "manifest.json").read_bytes())
            self.assertFalse(list((folder / "records").iterdir()))
            self.assertFalse((folder / ".record.lock").exists())
        for p, raw in original.items():
            p.write_bytes(raw)
        g.candidate.record(folder, row)

    def test_geometry_catalogue_identity_is_bound_to_the_preview(self):
        folder = self.make("primary")
        key = "change/primary/move-multi/copy/8000"
        row = self.prepare_row(folder, key)
        source = folder / "changes/move-multi/copy"
        original = (folder / "manifest.json").read_bytes()
        for field in ("sha256", "session", "dbno"):
            backups = {}
            for part in ("before", "native/reopen", "writer/reopen"):
                path = source / part / "move-space-24384-26732.json"
                backups[path] = path.read_bytes()
                doc = g.load(path)
                cat = doc["catalogues"][0]
                if field == "sha256":
                    cat[field] = g.load(source / "before/design.json")["sha256"]
                else:
                    cat[field] += 1
                changing.write(path, doc)
            changed = dict(row, change_sha256=g.document_hash(changing.changes.snapshot(source)))
            with self.subTest(field=field), self.assertRaises(ValueError):
                g.candidate.record(folder, changed)
            self.assertEqual(original, (folder / "manifest.json").read_bytes())
            self.assertFalse(list((folder / "records").iterdir()))
            self.assertFalse((folder / ".record.lock").exists())
            for path, raw in backups.items():
                path.write_bytes(raw)

    def test_change_rejects_native_errors_even_when_marker_follows(self):
        folder = self.make("primary")
        key = "change/primary/disconnect-tail/copy/7997"
        row = self.prepare_row(folder, key)
        capture = folder / "changes/disconnect-tail/copy"
        path = capture / "native/change/attributes.log"
        original = path.read_text()
        before = (folder / "manifest.json").read_bytes()
        for line in ("PML-ERR call failed", "(12, 456) failed to save"):
            with self.subTest(line=line):
                path.write_text(line + "\\n" + original, encoding="ascii")
                row["change_sha256"] = g.document_hash(changing.changes.snapshot(capture))
                with self.assertRaisesRegex(ValueError, "launch marker"):
                    g.candidate.record(folder, row)
                self.assertEqual((folder / "manifest.json").read_bytes(), before)
                self.assertFalse(list((folder / "records").iterdir()))

    def test_change_matching_error_logs_cannot_pass(self):
        folder = self.make("primary")
        key = "change/primary/delete-branch/copy/8000"
        row = self.prepare_row(folder, key)
        capture = folder / "changes/delete-branch/copy"
        for side in ("native", "writer"):
            path = capture / side / "reopen/check.log"
            path.write_text("  D400 Bad tube\n" + path.read_text(), encoding="ascii")
        row["change_sha256"] = g.document_hash(changing.changes.snapshot(capture))
        with self.assertRaisesRegex(ValueError, "CHECK CE"):
            g.candidate.record(folder, row)
        self.assertFalse(list((folder / "records").iterdir()))

    def test_change_requires_publication_and_reopen_originals(self):
        folder = self.make("primary")
        manifest = folder / "manifest.json"
        for action in ACTIONS:
            for mode in ("copy", "isolated-in-place"):
                key = f"change/primary/{action}/{mode}/8000"
                row = self.prepare_row(folder, key)
                row.pop("change_sha256", None)
                before = manifest.read_bytes()
                with self.subTest(key=key), self.assertRaisesRegex(ValueError, "change originals"):
                    g.candidate.record(folder, row)
                self.assertEqual(before, manifest.read_bytes())
                self.assertFalse(list((folder / "records").iterdir()))
                self.assertFalse((folder / ".next.json").exists())
                self.assertFalse((folder / ".record.lock").exists())

    def test_changes_must_be_one_operation(self):
        a = self.make("primary")
        self.make("secondary")
        for db in DBS:
            self.record(a, f"change/primary/delete-pipe/copy/{db}", op=f"run-{db}")
        with self.assertRaisesRegex(ValueError, "mixed"):
            self.check()

    def test_changes_start_from_same_session(self):
        a = self.make("primary")
        self.make("secondary")
        self.record(a, "change/primary/delete-branch/copy/8000")
        self.record(a, "change/primary/delete-branch/isolated-in-place/8000", prior=101)
        with self.assertRaisesRegex(ValueError, "bases"):
            self.check()

    def test_recomputed_digest_does_not_hide_wrong_x5_inputs(self):
        import json
        folder = self.make("primary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        group = base / "first-0"
        manifest = (folder / "manifest.json").read_bytes()

        def field(data, key):
            return next(f for f in data["attributes"] if f["name"] == key)

        cases = [
            ("writer/246/BRAN.json", lambda d: field(d, "TDIR").update(value=[-1, 0, 0])),
            ("writer/245/BRAN.json", lambda d: d["attributes"].insert(0, dict(name="TPOS", value=[0, 0, 0]))),
            ("native/244/BRAN.json", lambda d: field(d, "CACHID")["storage"].update(storage_words=True)),
            ("writer/246/ops.json", lambda d: d["ops"][0].update(op="delete", refno="24383/101744")),
            ("writer/244/ops.json", lambda d: d.update(ops=[])),
            ("writer/244/preview.json", lambda d: d.update(primary_dbno=8000)),
            ("writer/245/preview.json", lambda d: d["ops"][0].update(attrs=["DESC"])),
            ("writer/246/commit.json", lambda d: d["ops"][1].update(owner="24383/101742")),
            ("writer/247/commit.json", lambda d: d.update(error="unverified")),
            ("writer/247/ops.json", lambda d: d["ops"][0].update(refno="24383/101743")),
            ("native/247/map.json", lambda d: d.update(sesno=246)),
            ("writer/244/map.json", lambda d: d.update(refno="24383/101744")),
            ("native/247/record.json", lambda d: d.update(session=247.0)),
            ("writer/245/commit.json", lambda d: d["commit"]["previous"].update(sesno=244.0)),
            ("writer/246/commit.json", lambda d: d["ops"][0].update(refno="24383/101745")),
            ("native/243/BRAN.json", lambda d: field(d, "HPOS").update(value=[1, 2, 3])),
            ("writer/245/BRAN.json", lambda d: field(d, "HDIR").update(value=[True, 0, 0])),
            ("native/248/BRAN.json", lambda d: field(d, "HSTU").update(value={"display": "1/2"})),
            ("native/246/check.json", lambda d: d["databases"][0].update(sesno=246.0)),
            ("writer/247/check.json", lambda d: d["databases"][0].update(entries=True)),
        ]
        for name, mutate in cases:
            path = group / name
            saved = path.read_bytes()
            try:
                data = json.loads(saved)
                mutate(data)
                self.assertNotEqual(json.dumps(data), json.dumps(json.loads(saved)))
                path.write_text(json.dumps(data), encoding="utf8")
                with self.subTest(name=name), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                self.assertEqual((folder / "manifest.json").read_bytes(), manifest)
                self.assertFalse(list((folder / "records").iterdir()))
            finally:
                path.write_bytes(saved)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_three_matching_x5_receipts_cannot_override_frozen_input(self):
        for env, sample, group in (("primary", "baseline", "first-0"), ("secondary", "variant", "first-1")):
            folder = self.make(env)
            key = f"x5/{env}/resume/{sample}/246"
            row = self.prepare_row(folder, key)
            base = folder / "x5" / sample
            original = (folder / "manifest.json").read_bytes()
            paths = [base / group / sub / "source-243.json" for sub in ("", "native/243", "writer/243")]
            for path in paths:
                record = g.load(path)
                record["database"] = "e" * 64
                path.write_text(g.json.dumps(record), encoding="utf8")
            with self.subTest(sample=sample), self.assertRaises(ValueError):
                g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
            self.assertEqual((folder / "manifest.json").read_bytes(), original)
            self.assertFalse(list((folder / "records").iterdir()))

    def test_missing_x5_baseline_does_not_consume_a_result(self):
        doc = g.load(self.inputs)
        doc.pop("x5_baseline")
        self.inputs.write_text(g.json.dumps(doc), encoding="utf8")
        folder = self.make("primary")
        row = self.prepare_row(folder, "x5/primary/resume/baseline/244")
        before = (folder / "manifest.json").read_bytes()
        with self.assertRaisesRegex(ValueError, "baseline"):
            g.candidate.record(folder, row)
        self.assertEqual((folder / "manifest.json").read_bytes(), before)
        self.assertFalse(list((folder / "records").iterdir()))

    def test_malformed_baseline_or_legacy_variant_cannot_be_frozen(self):
        original = g.load(self.inputs)
        for name, field, wrong in (
                ("x5_baseline", "cache", 2), ("x5_baseline", "cache", True),
                ("x5_baseline", "database", "bad"), ("x5_baseline", "reason", 15),
                ("x5_variant", "format", "x5-native-seed/1"),
                ("x5_variant", "start_sha256", "bad")):
            data = g.json.loads(g.json.dumps(original))
            data[name][field] = wrong
            self.inputs.write_text(g.json.dumps(data), encoding="utf8")
            with self.subTest(name=name, field=field), self.assertRaises(ValueError):
                g.freeze(self.root / "unused", "primary", self.root, self.writer, self.reader,
                         self.schema, self.inputs, self.root)
            self.assertFalse((self.root / "unused").exists())

    def test_matching_rehashed_x5_starts_cannot_replace_the_source(self):
        import json

        for sample, group in (("variant", "first-1"), ("baseline", "first-0")):
            env = "primary" if sample == "variant" else "secondary"
            folder = self.make(env)
            key = f"x5/{env}/resume/{sample}/246"
            row = self.prepare_row(folder, key)
            base = folder / "x5" / sample
            capture = base / group
            before = (folder / "manifest.json").read_bytes()
            for name, value in (("previous_page", 123), ("end_page", 2434), ("index_root", 20)):
                paths = [capture / side / "243/session.json" for side in ("native", "writer")]
                saved = [p.read_bytes() for p in paths]
                try:
                    for path in paths:
                        data = g.load(path)
                        data[name] = value
                        path.write_text(json.dumps(data), encoding="utf8")
                    with self.subTest(sample=sample, field=name), self.assertRaises(ValueError):
                        g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                    self.assertEqual((folder / "manifest.json").read_bytes(), before)
                    self.assertFalse(list((folder / "records").iterdir()))
                finally:
                    for path, raw in zip(paths, saved):
                        path.write_bytes(raw)
            self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_x5_requires_unedited_description_raw_refno_and_stored_tube(self):
        import json

        folder = self.make("primary")
        key = "x5/primary/resume/variant/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/variant"
        before = (folder / "manifest.json").read_bytes()
        for name, change in (
                ("native/243/BRAN.json", lambda v: next(x for x in v["attributes"] if x["name"] == "DESC").update(value="foreign")),
                ("writer/245/BRAN.json", lambda v: v["refno"].update(word0=24381)),
                ("writer/246/BRAN.json", lambda v: v["refno"].update(word1=123)),
                ("native/248/BRAN.json", lambda v: v.update(noun_hash=1)),
                ("writer/246/elbow-map.json", lambda v: v["entries"][1].__setitem__(5, 0)),
                ("native/246/elbow-map.json", lambda v: v["entries"][1].__setitem__(8, 130000)),
                ("writer/246/elbow-map.json", lambda v: v["entries"][1].__setitem__(7, 107000))):
            path = base / "first-1" / name
            saved = path.read_bytes()
            try:
                data = g.load(path)
                change(data)
                path.write_text(json.dumps(data), encoding="utf8")
                with self.subTest(name=name), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                self.assertEqual((folder / "manifest.json").read_bytes(), before)
                self.assertFalse(list((folder / "records").iterdir()))
            finally:
                path.write_bytes(saved)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_rehashed_spatial_rows_must_fit_the_actual_x5_route(self):
        folder = self.make("primary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        before = (folder / "manifest.json").read_bytes()
        for side, session, name, index in (
                ("native", 246, "elbow-map.json", 4),
                ("writer", 246, "elbow-map.json", 10),
                ("writer", 246, "map.json", 7),
                ("native", 245, "map.json", 8),
                ("writer", 247, "map.json", 0)):
            path = base / "first-0" / side / str(session) / name
            original = {path: path.read_bytes()}
            if name == "map.json":
                record = path.with_name("record.json")
                original[record] = record.read_bytes()
            try:
                for file in original:
                    data = g.load(file)
                    data["keys" if file.name == "record.json" else "entries"][0][index] += 1
                    file.write_text(g.json.dumps(data), encoding="utf8")
                with self.subTest(side=side, session=session, name=name), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                self.assertEqual((folder / "manifest.json").read_bytes(), before)
                self.assertFalse(list((folder / "records").iterdir()))
            finally:
                for file, contents in original.items():
                    file.write_bytes(contents)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_aligned_elbow_and_removed_spatial_entries_are_required(self):
        folder = self.make("primary")
        key = "x5/primary/resume/variant/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/variant"
        before = (folder / "manifest.json").read_bytes()
        for relative, mutate in (
                ("first-1/seed.json", lambda obj: obj.update(cache=1)),
                ("first-1/seed.json", lambda obj: obj.update(database="c"*64)),
                ("first-1/seed.json", lambda obj: obj.update(session=244)),
                ("first-1/native/247/elbow-map.json", lambda obj: obj.update(entries=[[1]])),
                ("first-1/writer/248/elbow-map.json", lambda obj: obj.update(sesno=245)),
                ("first-1/writer/246/ops.json", lambda obj: obj["ops"].pop(0)),
                ("first-1/writer/247/ops.json", lambda obj: obj["ops"].reverse()),
                ("first-1/native/246/elbow-geometry.json",
                 lambda obj: obj["p_points"][1].update(direction=[1,0,0]))):
            path = base / relative
            original = path.read_bytes()
            doc = g.load(path)
            mutate(doc)
            path.write_text(g.json.dumps(doc),encoding="utf8")
            try:
                with self.subTest(relative=relative), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row,x5_sha256=fixture.pin(base)))
                self.assertEqual((folder / "manifest.json").read_bytes(), before)
                self.assertFalse(list((folder / "records").iterdir()))
            finally:
                path.write_bytes(original)
        self.assertEqual(g.candidate.record(folder,row)["cases"][key],"PASS")

    def test_x5_counts_distinguish_two_elements_from_three_spatial_entries(self):
        folder = self.make("primary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        step = base / "first-0/native/246"
        before = (folder / "manifest.json").read_bytes()
        for field, bad in (("entries", 2), ("entries", 4), ("coverage", 3)):
            saved = {}
            try:
                for name in ("check.json", "record.json"):
                    path = step / name
                    saved[path] = path.read_bytes()
                    doc = g.load(path)
                    actual = doc["databases"][0] if name == "check.json" else doc
                    if field == "entries":
                        actual["entries"] = bad
                    else:
                        actual["coverage" if name == "check.json" else "spatial"].update(total=bad, agree=bad)
                    path.write_text(g.json.dumps(doc), encoding="utf8")
                with self.subTest(field=field, bad=bad), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                self.assertEqual((folder / "manifest.json").read_bytes(), before)
            finally:
                for path, content in saved.items():
                    path.write_bytes(content)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_writer_only_bad_leave_fails_without_tty_warning(self):
        import json

        folder = self.make("primary")
        self.make("secondary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        step = base / "first-0/writer/246"
        branch = step / "branch-geometry.json"
        report = g.load(branch)
        report["segments"][1]["holds"] = False
        branch.write_text(json.dumps(report))
        spatial = step / "elbow-map.json"
        report = g.load(spatial)
        report["entries"].pop()
        spatial.write_text(json.dumps(report))
        for name in ("record.json", "check.json"):
            path = step / name
            contents = g.load(path)
            db = contents["databases"][0] if name == "check.json" else contents
            db["entries"] = 2
            path.write_text(json.dumps(contents))
        row["x5_sha256"] = fixture.pin(base)
        for result in (g.candidate.record(folder, row), g.candidate.inspect(folder), self.check()["primary"]):
            self.assertEqual(result["cases"][key], "FAIL")
            notes = " ".join(result["diagnostics"][key]["writer"])
            self.assertIn("tube disconnected", notes)
            self.assertIn("key 1", notes)
        self.assertEqual(self.check()["status"], "FAIL")

    def test_x5_ports_are_bound_to_both_sides_and_session(self):
        import json

        folder = self.make("primary")
        key = "x5/primary/resume/variant/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/variant"
        original = (folder / "manifest.json").read_bytes()
        for side in ("native", "writer"):
            for filename in ("elbow-map.json", "elbow-geometry.json", "branch-geometry.json"):
                path = base / "first-1" / side / "246" / filename
                saved = path.read_bytes()
                try:
                    altered = json.loads(saved)
                    altered["sesno"] = 247
                    path.write_text(json.dumps(altered))
                    with self.assertRaises(ValueError):
                        g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                    path.unlink()
                    with self.assertRaises((OSError, ValueError)):
                        g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                    self.assertEqual((folder / "manifest.json").read_bytes(), original)
                    self.assertFalse(list((folder / "records").iterdir()))
                finally:
                    path.write_bytes(saved)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")

    def test_early_geometry_failure_survives_a_clean_final_export(self):
        folder = self.make("primary")
        self.make("secondary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        path = base / "first-0/native/246/attributes.log"
        original = path.read_text(encoding="utf-8-sig")
        self.assertIn("\nEND\n", original)
        path.write_text(original.replace("\nEND\n", "\nE710 BAD LEAVE GEOMETRY\nEND\n"),
                        encoding="utf-8-sig")
        row["x5_sha256"] = fixture.pin(base)
        result = g.candidate.record(folder, row)
        for item in (result, g.candidate.inspect(folder), self.check()["primary"]):
            self.assertEqual(item["cases"][key], "FAIL")
            self.assertIn("E710 BAD LEAVE GEOMETRY", item["diagnostics"][key]["native"])
        self.assertEqual(self.check()["status"], "FAIL")
        from write_evidence import render
        output = self.root / "rendered"
        render(result, output)
        for path in ("summary.html", "summary.md", "results.json"):
            report = (output / path).read_text(encoding="utf8")
            self.assertIn("E710 BAD LEAVE GEOMETRY", report)
            self.assertIn(key, report)

    def test_operator_can_record_a_failed_x5_check_without_claiming_engineering_pass(self):
        folder = self.make("primary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        source = self.root / "scratch"
        (folder / "x5/baseline").rename(source)
        log = source / "first-0/native/246/attributes.log"
        original = log.read_text(encoding="utf-8-sig")
        self.assertIn("\nEND\n", original)
        log.write_text(original.replace("\nEND\n", "\nE710 BAD LEAVE GEOMETRY\nEND\n"), encoding="utf-8-sig")
        output = g.collect_x5(folder, source, "baseline", row["candidate"])
        self.assertFalse(output["steps"][2]["geometry"])
        row.update(output["files"]["246"], status="FAIL", engineering=False, x5_sha256=output["x5_sha256"])
        result = g.candidate.record(folder, row)
        self.assertEqual(result["cases"][key], "FAIL")
        self.assertIn("E710 BAD LEAVE GEOMETRY", result["diagnostics"][key]["native"])
        log = folder / "x5/baseline/first-0/native/246/attributes.log"
        log.write_text(original, encoding="utf-8-sig")
        with self.assertRaisesRegex(ValueError, "X5"):
            g.candidate.inspect(folder)

    def test_missing_mixed_or_changed_x5_capture_does_not_take_a_slot(self):
        folder = self.make("primary")
        key = "x5/primary/resume/variant/245"
        row = self.prepare_row(folder, key)
        base = folder / "x5/variant"
        before = (folder / "manifest.json").read_bytes()
        for label, record in [("missing", {k: v for k, v in row.items() if k != "x5_sha256"}),
                              ("wrong", dict(row, x5_sha256="e"*64))]:
            with self.subTest(label=label), self.assertRaisesRegex(ValueError, "X5"):
                g.candidate.record(folder, record)
        for file, old, new in (
                ("first-1/native/245/BRAN.json", "1055", "1056"),
                ("first-1/native/246/session.json", "2450", "2452"),
                ("first-1/native/246/attributes.log", "246", "247"),
                ("first-1/writer/248/attributes.log", "CREATE-DONE", "incomplete"),
                ("first-1/writer/248/tty.pid", "5120", "9001"),
                ("first-1/native/245/tty.pid", "5100", "6000"),
                ("inputs.json", self.digest(folder / "pins/writer"), "a"*64),
                ("preflight-sha256.json", self.digest(folder / "preflight/read.log"), "d"*64),
                ("first-1/diff-245.json", "primary", "foreign")):
            path = base / file
            original = path.read_bytes()
            self.assertIn(old.encode(), original)
            path.write_bytes(original.replace(old.encode(), new.encode()))
            try:
                with self.subTest(file=file), self.assertRaises(ValueError):
                    g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
                self.assertEqual((folder / "manifest.json").read_bytes(), before)
                self.assertFalse(list((folder / "records").iterdir()))
            finally:
                path.write_bytes(original)
        self.assertEqual(g.candidate.record(folder, row)["cases"][key], "PASS")
        (base / "first-1/native/246/attributes.log").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "X5"):
            g.candidate.inspect(folder)

    def test_collect_x5_uses_only_expected_files_and_survives_relocation(self):
        import subprocess
        import sys

        folder = self.make("primary")
        key = "x5/primary/resume/baseline/246"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        source = self.root / "scratch"
        base.rename(source)
        (source / "first-0/native/246/runner.txt").write_text("private", encoding="ascii")
        self.assertFalse(base.exists())

        def collect(wanted):
            return subprocess.run([sys.executable, "-B", g.__file__, "collect-x5",
                                   "--folder", str(folder), "--expected-id", wanted,
                                   "--source", str(source), "--start", "baseline"],
                                  cwd=self.root, capture_output=True)
        self.assertEqual(collect("a"*64).returncode, 2)
        self.assertFalse(base.exists())
        log = source / "first-0/native/246/attributes.log"
        original = log.read_bytes()
        log.write_bytes(b"bad")
        self.assertEqual(collect(row["candidate"]).returncode, 2)
        self.assertFalse(base.exists())
        log.write_bytes(original)
        result = collect(row["candidate"])
        self.assertEqual(result.returncode, 0, result.stderr)
        output = g.json.loads(result.stdout)
        self.assertEqual(output["x5_sha256"], row["x5_sha256"])
        self.assertEqual(set(output["files"]), set(map(str, range(244, 249))))
        row.update(output["files"]["246"])
        self.assertEqual(collect(row["candidate"]).returncode, 2)
        self.assertFalse(list(base.rglob("runner.txt")))
        self.assertEqual(g.candidate.inspect(folder)["cases"][key], "NOT_RUN")
        g.candidate.record(folder, row)
        relocated = self.root / "relocated"
        shutil.copytree(folder, relocated)
        self.assertEqual(g.candidate.inspect(relocated)["cases"][key], "PASS")

    def test_copying_x5_does_not_hide_a_shared_source_file(self):
        folder = self.make("primary")
        row = self.prepare_row(folder, "x5/primary/resume/baseline/244")
        base = folder / "x5/baseline"
        source = self.root / "shared"
        base.rename(source)
        target = source / "first-0/writer/244/map.json"
        target.unlink()
        target.hardlink_to(source / "first-0/native/244/map.json")
        with self.assertRaisesRegex(ValueError, "linked"):
            g.collect_x5(folder, source, "baseline", row["candidate"])
        self.assertFalse(base.exists())

    def test_x5_local_audit_cannot_substitute_different_business_process(self):
        folder = self.make("primary")
        key = "x5/primary/resume/baseline/245"
        row = self.prepare_row(folder, key)
        base = folder / "x5/baseline"
        trace = base / "first-0/native/245/runtime.jsonl"
        pid = trace.with_name("tty.pid")
        self.runtime(trace, "run.mac", 9139, row["pins"]["core"], row["pins"]["core3d"])
        pid.write_text("9139", encoding="ascii")
        with self.assertRaisesRegex(ValueError, "wrong X5 business runtime"):
            g.candidate.record(folder, dict(row, x5_sha256=fixture.pin(base)))
        self.assertFalse(list((folder / "records").iterdir()))

    def test_matching_but_wrong_change_base_is_not_evidence(self):
        a = self.make("primary")
        self.make("secondary")
        key = "change/primary/delete-branch/copy/8000"
        self.record(a, key, prior=101)
        for audit in (lambda: g.candidate.inspect(a), self.check):
            with self.assertRaisesRegex(ValueError, "change bases"):
                audit()

    def test_bases_cannot_drift_between_environments(self):
        for index, env in enumerate(g.ENVIRONMENTS):
            folder = self.make(env)
            for mode in ("copy", "isolated-in-place"):
                self.record(folder, f"change/{env}/delete-branch/{mode}/8000", prior=100+index)
        with self.assertRaisesRegex(ValueError, "change bases"):
            self.check()

    def test_change_requires_frozen_start_before_using_slot(self):
        self.inputs.write_text('{"sample": "legacy"}', encoding="utf8")
        folder = self.make("primary")
        key = "change/primary/delete-pipe/copy/7997"
        row = self.prepare_row(folder, key)
        before = (folder / "manifest.json").read_bytes()
        with self.assertRaisesRegex(ValueError, "change bases"):
            g.candidate.record(folder, row)
        self.assertEqual((folder / "manifest.json").read_bytes(), before)
        self.assertFalse(list((folder / "records").iterdir()))
        self.assertEqual(g.candidate.inspect(folder)["status"], "BLOCKED")

    def test_change_bases_are_specific_to_action_and_db(self):
        self.bases["delete-pipe"]["8000"] = 108
        self.inputs.write_text(g.json.dumps({"change_bases": self.bases}), encoding="utf8")
        for env in g.ENVIRONMENTS:
            folder = self.make(env)
            for action in ("delete-pipe", "move-multi"):
                for db in DBS:
                    key = f"change/{env}/{action}/copy/{db}"
                    self.record(folder, key, prior=self.bases[action][str(db)])
        self.assertEqual(self.check()["primary"]["counts"]["PASS"], 4)

    def test_incomplete_or_ambiguous_change_bases_cannot_be_frozen(self):
        for bad in ({}, {"move-multi": {"7997": 523}}, None, [], True, 1.0, -1, 0, "100"):
            with self.subTest(value=bad), tempfile.TemporaryDirectory() as tmp:
                fixture = dict(self.bases, **{"delete-pipe": {"7997": bad, "8000": 1214}})
                values = bad if isinstance(bad, (dict, list)) or bad is None else fixture
                self.inputs.write_text(g.json.dumps({"change_bases": values}), encoding="utf8")
                folder = Path(tmp) / "new"
                runtime = Path(tmp) / "install"
                runtime.mkdir()
                for name in ("des.exe", "core.dll", "Core3D.dll"):
                    (runtime / name).write_bytes(name.encode())
                with self.assertRaisesRegex(ValueError, "change bases"):
                    g.freeze(folder, "primary", self.root, self.writer, self.reader,
                             self.schema, self.inputs, runtime)
                self.assertFalse(folder.exists())

    def test_reuse_across_environments(self):
        for env in g.ENVIRONMENTS:
            self.record(self.make(env), f"x5/{env}/create/01", capture="same")
        with self.assertRaisesRegex(ValueError, "reused comparison"):
            self.check()

    def test_relabelled_runtime_is_not_a_second_environment(self):
        self.make("primary", preflight=False)
        # Two labelled directories can still contain the same runtime build.
        def same_runtime(proof):
            core = self.root / "secondary-runtime" / "core.dll"
            core.write_bytes((self.root / "primary-runtime" / "core.dll").read_bytes())
            changed = self.digest(core)
            self.runtime(proof / "runtime.jsonl", "read.mac", 456, changed,
                         self.digest(core.with_name("Core3D.dll")))
            for file in ("inputs.json", "preflight.json"):
                p = proof / file
                doc = g.load(p)
                if file == "inputs.json":
                    doc[1]["Hash"] = changed
                else:
                    doc["core_sha256"] = changed
                p.write_text(g.json.dumps(doc), encoding="utf8")
        self.make("secondary", change=same_runtime)
        with self.assertRaisesRegex(ValueError, "same core"):
            self.check()

    def test_reuse_preflight(self):
        for env in g.ENVIRONMENTS:
            self.make(env, "a" * 32)
        with self.assertRaisesRegex(ValueError, "reused preflight"):
            self.check()

    def test_changed_writer(self):
        self.make("primary")
        self.writer.write_bytes(b"other")
        self.make("secondary")
        with self.assertRaisesRegex(ValueError, "different source"):
            self.check()

    def test_changed_preflight_and_expected_identity(self):
        a = self.make("primary")
        self.make("secondary")
        with self.assertRaisesRegex(ValueError, "wrong frozen candidate"):
            g.verify(a, self.runs[1][0], "f" * 64, self.runs[1][1])
        (a / "preflight/read.log").write_text("x", encoding="utf8")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            self.check()

    def test_bad_object_outside_markers(self):
        def change(proof):
            log = proof / "read.log"
            log.write_text("Ref =24383/66458\n" + log.read_text().replace("Ref =24383/66458", ""), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "object"):
            self.make("primary", change=change)
        self.assertFalse((self.root / "primary").exists())

    def test_same_path_with_different_separators(self):
        a = self.make("primary")
        self.make("secondary")
        key = "x5/primary/create/01"
        self.record(a, key)
        self.change_comparison(a, key, "A/native/ams7999_0001", r"a\native\ams7999_0001")
        with self.assertRaisesRegex(ValueError, "identical"):
            self.check()

    def change_comparison(self, folder, key, left, right):
        row = folder / "records" / (g.document_hash(key) + ".json")
        diff = folder / g.load(row)["comparison"]["file"]
        manifest = folder / "manifest.json"
        compare, record, doc = (g.load(p) for p in (diff, row, manifest))
        for p in (diff, row, manifest):
            p.unlink()
        self.write(diff, dict(compare, input_a=left, input_b=right))
        record["comparison"]["sha256"] = self.digest(diff)
        self.write(row, record)
        item = next(x for x in doc["results"] if x["file"] == "records/" + row.name)
        item["sha256"] = self.digest(row)
        self.write(manifest, doc)

    def test_cannot_reuse_one_side_of_a_capture(self):
        a = self.make("primary")
        self.make("secondary")
        first, second = "x5/primary/create/01", "x5/primary/create/02"
        self.record(a, first)
        self.record(a, second)
        earlier = g.load(a / "records" / (g.document_hash(first) + ".json"))
        reused = g.load(a / earlier["comparison"]["file"])["input_a"]
        self.change_comparison(a, second, reused.upper(), "other/ams7999_0001")
        with self.assertRaisesRegex(ValueError, "mixed original root|reused comparison"):
            self.check()

    def reuse_runtime(self, folder, src, dst):
        manifest = folder / "manifest.json"
        doc = g.load(manifest)
        source = g.load(folder / "records" / (g.document_hash(src) + ".json"))
        target = "records/" + g.document_hash(dst) + ".json"
        item = next(row for row in doc["results"] if row["file"] == target)
        path = folder / target
        row = g.load(path)
        for field in ("runtime_log", "pid_file"):
            row[field] = source[field]
        path.write_text(g.json.dumps(row), encoding="utf8")
        item["sha256"] = self.digest(path)
        manifest.write_text(g.json.dumps(doc), encoding="utf8")

    def test_reused_trace_cannot_count_as_independent_creations(self):
        a = self.make("primary")
        self.make("secondary")
        first, second = "x5/primary/create/01", "x5/primary/create/02"
        self.record(a, first)
        self.record(a, second)
        self.reuse_runtime(a, first, second)
        with self.assertRaisesRegex(ValueError, "reused runtime"):
            self.check()

    def test_participants_and_successive_steps_can_share_a_process(self):
        a = self.make("primary")
        self.make("secondary")
        for one, two in (("move/primary/50/7997", "move/primary/50/8000"),
                         ("x5/primary/resume/baseline/244", "x5/primary/resume/baseline/245")):
            self.record(a, one)
            self.record(a, two)
            self.reuse_runtime(a, one, two)
        self.assertEqual(self.check()["primary"]["counts"]["PASS"], 4)

    def test_different_environments_cannot_share_a_change_operation(self):
        for env in g.ENVIRONMENTS:
            folder = self.make(env)
            for n in DBS:
                self.record(folder, f"change/{env}/delete-pipe/copy/{n}", op="shared")
        with self.assertRaisesRegex(ValueError, "repeated change operation"):
            self.check()

    def test_preflight_path_must_be_the_runtime_being_frozen(self):
        def change(proof):
            p = proof / "preflight.json"
            data = g.load(p)
            data["install"] = "D:/wrong"
            p.write_text(g.json.dumps(data), encoding="utf8")
            p = proof / "inputs.json"
            data = g.load(p)
            for row in data[:3]:
                row["Path"] = "D:/wrong/" + Path(row["Path"]).name
            p.write_text(g.json.dumps(data), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "selected install"):
            self.make("primary", change=change)

    def test_synthetic_runtime_traces_fail_closed(self):
        def change(proof):
            path = proof / "runtime.jsonl"
            lines = path.read_text(encoding="utf8").splitlines()
            path.write_text("\n".join(lines[:2] + lines[1:2] + lines[3:]), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "module"):
            self.make("primary", change=change)

    def test_missing_preflight_runtime_is_refused(self):
        def change(proof):
            (proof / "runtime.jsonl").unlink()
        with self.assertRaises(FileNotFoundError):
            self.make("primary", change=change)

    def test_runtime_requires_exact_process_macro_and_exit(self):
        core, other = "a"*64, "b"*64
        trace = self.root / "trace"
        pid = self.root / "pid"
        pid.write_text("1")
        self.runtime(trace, "read.mac", 1, core, other)
        pins = dict(core=core, core3d=other)
        good = trace.read_text()
        check_runtime(trace, pid, pins, preflight=True)
        for bad in [good.replace('"pid": 1', '"pid": true'), good.replace("read.mac", "run.mac"),
                    good.replace('"exit": 0', '"exit": false'), good.replace(core, other),
                    good + '{}\n', good.replace("core.dll", "wrong.dll")]:
            trace.write_text(bad, encoding="utf8")
            with self.subTest(trace=bad), self.assertRaises(ValueError):
                check_runtime(trace, pid, pins, preflight=True)

    def test_wrong_business_pid_and_missing_proof(self):
        a = self.make("primary")
        self.make("secondary")
        key = "x5/primary/create/01"
        self.record(a, key)
        manifest = a / "manifest.json"
        doc = g.load(manifest)
        path = a / doc["results"][0]["file"]
        result = g.load(path)
        pid = a / result["pid_file"]["file"]
        pid.write_text("555", encoding="ascii")
        result["pid_file"]["sha256"] = self.digest(pid)
        for error in ("process", "missing"):
            if error == "missing":
                del result["runtime_log"]
            path.write_text(g.json.dumps(result), encoding="utf8")
            doc["results"][0]["sha256"] = self.digest(path)
            manifest.write_text(g.json.dumps(doc), encoding="utf8")
            with self.assertRaisesRegex(ValueError, error):
                self.check()

    def test_duplicate_preflight_runtime_key_cannot_replace_pid(self):
        def change(proof):
            p = proof / "runtime.jsonl"
            p.write_text(p.read_text().replace('"pid":', '"pid": 0, "pid":'), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "duplicate JSON field"):
            self.make("primary", change=change)

    def test_dbno_cannot_disguise_wrong_physical_file(self):
        a = self.make("primary")
        self.make("secondary")
        key = "x5/primary/create/01"
        self.record(a, key)
        self.change_comparison(a, key, "left/ams7999_0001", "right/ams8000_0001")
        with self.assertRaisesRegex(ValueError, "physical database"):
            self.check()

    def test_a_failed_comparison_is_not_downgraded_to_missing(self):
        a = self.make("primary")
        self.make("secondary")
        g.candidate.record(a, dict(case="x5/primary/create/01", origin="current", status="FAIL"))
        self.assertEqual(self.check()["status"], "FAIL")

    def test_ambiguous_tty_reply(self):
        def change(proof):
            log = proof / "read.log"
            log.write_text(log.read_text().replace("Type PIPE", "Type PIPE\nRef"), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "object"):
            self.make("primary", change=change)
        self.assertFalse((self.root / "primary").exists())

    def test_wrong_preflight_program(self):
        def change(proof):
            path = proof / "inputs.json"
            data = g.load(path)
            data[5]["Hash"] = "0" * 64
            path.unlink()
            self.write(path, data)
        with self.assertRaisesRegex(ValueError, "TTY version"):
            self.make("primary", change=change)

    def test_relocated_and_missing_scope(self):
        a = self.make("primary")
        self.make("secondary")
        new = self.root / "moved"
        shutil.copytree(a, new)
        self.runs[0] = new, self.runs[0][1]
        self.assertEqual(self.check()["status"], "BLOCKED")
        doc = g.load(new / "manifest.json")
        doc["expected"].pop(0)
        doc["candidate"] = g.candidate.identity(doc)
        (new / "manifest.json").unlink()
        self.write(new / "manifest.json", doc)
        self.runs[0] = new, doc["candidate"]
        with self.assertRaisesRegex(ValueError, "scope"):
            self.check()


if __name__ == "__main__":
    unittest.main()
