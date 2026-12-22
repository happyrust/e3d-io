"""Synthetic controls for the G1 coverage checker. Never an E3D acceptance run."""
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch

import check_write_g1 as g
from write_evidence import SCOPES


class G1(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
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
        self.write(self.inputs, {"sample": "control"})
        self.runs = []
        mock = patch.object(g.candidate, "source_state", return_value=("a" * 40, "b" * 64))
        mock.start()
        self.addCleanup(mock.stop)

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
                                                      install=install, core_sha256=hashes[1], core3d_sha256=hashes[2]))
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

    def record(self, folder, key, *, db=None, session=None, capture=None, op=None, prior=100):
        doc = g.load(folder / "manifest.json")
        number, expected, _ = dict(g.scenarios(folder.name))[key]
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
        self.write(path, compare)
        pins = {k: v["sha256"] for k, v in doc["pins"].items()}
        result = dict(case=key, status="PASS", origin="current", commit=doc["commit"],
                      candidate=doc["candidate"], pins=pins, dbno=db, session=session, rust=True,
                      native_read=True, native_resume=True, engineering=True,
                      runtime={k: pins[k] for k in ("core", "core3d")},
                      comparison=dict(file=path.name, sha256=self.digest(path)))
        trace = path.with_suffix(".jsonl")
        pid = path.with_suffix(".pid")
        pid.write_text(str(1000 + len(doc["results"])), encoding="ascii")
        self.runtime(trace, "run.mac", int(pid.read_text()), pins["core"], pins["core3d"])
        result.update(runtime_log=dict(file=trace.name, sha256=self.digest(trace)),
                      pid_file=dict(file=pid.name, sha256=self.digest(pid)))
        if expected is None:
            result.update(prior_session=prior, operation_id=op or key.rsplit("/", 1)[0])
        # Write the simulated files directly. The audit must reject bad evidence
        # even if it did not come through the incremental recorder.
        row = folder / "records" / path.name
        self.write(row, result)
        doc["results"].append(dict(file="records/" + row.name, sha256=self.digest(row)))
        tmp = folder / "next.json"
        self.write(tmp, doc)
        tmp.replace(folder / "manifest.json")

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
            diff = a / (g.document_hash(key) + ".json")
            row = a / "records" / diff.name
            manifest = a / "manifest.json"
            compare, record, doc = (g.load(p) for p in (diff, row, manifest))
            item = next(x for x in doc["results"] if x["file"] == "records/" + diff.name)

            def write_base(value):
                if value is None:
                    compare["content"].pop("base_session", None)
                else:
                    compare["content"]["base_session"] = value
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

    def test_changes_must_be_one_operation(self):
        a = self.make("primary")
        self.make("secondary")
        for db in g.DBS:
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
        diff = folder / (g.document_hash(key) + ".json")
        row = folder / "records" / diff.name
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
        self.change_comparison(a, second, first.upper() + "/native/ams7999_0001", "other/ams7999_0001")
        with self.assertRaisesRegex(ValueError, "reused comparison"):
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
            for n in g.DBS:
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
        g.check_runtime(trace, pid, pins, preflight=True)
        for bad in [good.replace('"pid": 1', '"pid": true'), good.replace("read.mac", "run.mac"),
                    good.replace('"exit": 0', '"exit": false'), good.replace(core, other),
                    good + '{}\n', good.replace("core.dll", "wrong.dll")]:
            trace.write_text(bad, encoding="utf8")
            with self.subTest(trace=bad), self.assertRaises(ValueError):
                g.check_runtime(trace, pid, pins, preflight=True)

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
