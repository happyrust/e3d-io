"""Offline V2 round checks. All records in this file are synthetic."""
import json
from pathlib import Path
import shutil
import unittest

import check_write_g1 as g
import test_check_write_g1 as controls


class RepeatedCreation(unittest.TestCase):
    def setUp(self):
        self.cases = controls.G1()
        self.cases.setUp()
        self.addCleanup(self.cases.doCleanups)
        self.folder = self.cases.make("primary")
        self.manifest = self.folder / "manifest.json"
        self.id = g.load(self.manifest)["candidate"]
        self.batch = self.cases.root / "source"
        self.write = self.cases.write
        self.sha = self.cases.digest
        self.rows = {n: self.cases.prepare_row(self.folder, f"x5/primary/create/{n:02}", generic=True)
                     for n in range(1, 21)}
        comparison = g.load(self.folder / self.rows[1]["comparison"]["file"])
        self.locations = controls.fixture.creation_batch(self.cases, self.folder, self.batch, comparison)

    def collect(self):
        return g.collect_x5(self.folder, self.batch, "create", self.id)

    def test_same_workspace_is_valid_for_distinct_original_rounds(self):
        result = self.collect()
        self.assertEqual(len(result["rounds"]), 20)
        self.assertEqual(result["passed"], 20)
        self.assertEqual(g.candidate.inspect(self.folder)["cases"][self.rows[1]["case"]], "NOT_RUN")
        for n in (2, 1, 20):
            row = dict(self.rows[n], **result["rounds"][str(n)])
            status = g.candidate.record(self.folder, row)
            self.assertEqual(status["cases"][row["case"]], "PASS")
        before = self.manifest.read_bytes()
        with self.assertRaises(ValueError):
            g.candidate.record(self.folder, dict(self.rows[3], **result["rounds"]["1"]))
        self.assertEqual(self.manifest.read_bytes(), before)
        self.assertEqual(status, g.candidate.inspect(self.folder))
        with self.assertRaises(ValueError):
            self.collect()
        new = self.cases.root / "relocated"
        shutil.copytree(self.folder, new)
        self.assertEqual(status, g.candidate.inspect(new))
        self.cases.make("secondary")
        self.assertEqual(self.cases.check()["primary"]["counts"]["PASS"], 3)

    def test_unverified_shared_working_paths_stay_blocked(self):
        for n in (1, 2):
            row = self.rows[n]
            source = self.locations[n] / "diff_ams7999_0001.json"
            dest = self.folder / row["comparison"]["file"]
            shutil.copyfile(source, dest)
            row["comparison"]["sha256"] = self.sha(dest)
            with self.assertRaisesRegex(ValueError, "round"):
                g.candidate.record(self.folder, row)
        self.assertFalse(list((self.folder / "records").iterdir()))

    def test_missing_or_substituted_round_cannot_be_collected(self):
        before = self.manifest.read_bytes()
        for path, old, new in [
                (self.locations[1] / "e3d.log", b"BRANCH", b"PIPE"),
                (self.locations[2] / "e3d.mac", b"SAVEWORK", b"FINISH"),
                (self.locations[2] / "project.report.json", b"101743", b"101742"),
                (self.locations[1] / "e3d-v2-branch.json", b"12000", b"10000"),
                (self.locations[1] / "io-v2-branch.json", b"24383", b"24384"),
                (self.locations[2] / "runtime.jsonl", b"7102", b"7101"),
                (self.locations[2] / "runtime.jsonl", b"e3d.mac", b"run.mac"),
                (self.locations[2] / "runtime.jsonl", b"e3d.mac", b"E3D.MAC"),
                (self.batch / "round-2.json", b'"round": 2', b'"round": 1'),
                (self.batch / "round-2.json", b'"exit": 0', b'"exit": 1'),
                (self.batch / "inputs.json", b'"repeat": 20', b'"repeat": 19'),
                (self.locations[20] / "diff_ams7999_0001.json", b"242", b"241")]:
            with self.subTest(path=path, field=old):
                original = path.read_bytes()
                self.assertIn(old, original)
                path.write_bytes(original.replace(old,new))
                try:
                    with self.assertRaises((ValueError, OSError)):
                        self.collect()
                    self.assertFalse((self.folder / "x5/create").exists())
                    self.assertEqual(before, self.manifest.read_bytes())
                finally:
                    path.write_bytes(original)
        (self.batch / "round-20.json").unlink()
        with self.assertRaises((OSError, ValueError)):
            self.collect()

    def test_create_batch_rejects_token_replay_pid_reuse_and_swapped_attributes(self):
        first, second = self.locations[1], self.locations[2]
        pid = next(second.glob("runner-*.pid"))
        trace = second / "runtime.jsonl"
        macro = second / "e3d.mac"
        log = second / "e3d.log"
        ops = second / "project.ops.json"
        original = {p: p.read_bytes() for p in (pid, trace, macro, log, ops)}
        first_token = next(first.glob("runner-*.pid")).stem[7:].encode()
        second_token = pid.stem[7:].encode()
        try:
            for path in (macro, log):
                path.write_bytes(original[path].replace(second_token, first_token))
            with self.assertRaisesRegex(ValueError, "duplicate token"):
                self.collect()
            for path in (macro, log):
                path.write_bytes(original[path])
            pid.write_bytes(next(first.glob("runner-*.pid")).read_bytes())
            trace.write_bytes((first / trace.name).read_bytes())
            with self.assertRaisesRegex(ValueError, "reused runtime"):
                self.collect()
            pid.write_bytes(original[pid])
            trace.write_bytes(original[trace])
            doc = g.load(ops)
            attrs = doc["ops"][0]["attrs"]
            doc["ops"][0]["attrs"] = dict(reversed(list(attrs.items())))
            ops.write_text(json.dumps(doc), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "commit"):
                self.collect()
        finally:
            for path, content in original.items():
                path.write_bytes(content)
        self.assertFalse((self.folder / "x5/create").exists())

    def test_wrong_preflight_even_after_rehashing_the_entire_batch(self):
        source = self.batch / "inputs.json"
        inputs = g.load(source)
        inputs["preflight"]["read.log"] = "f"*64
        source.write_text(json.dumps(inputs), encoding="utf8")
        for n in self.rows:
            path = self.batch / f"round-{n}.json"
            record = g.load(path)
            record["inputs_sha256"] = self.sha(source).upper()
            path.write_text(json.dumps(record), encoding="utf8")
        with self.assertRaisesRegex(ValueError, "preflight"):
            self.collect()
        self.assertFalse((self.folder / "x5/create").exists())

    def test_missing_or_relabelled_proof_cannot_downgrade_a_collection(self):
        result = self.collect()
        bad = dict(self.rows[1], **result["rounds"]["1"])
        del bad["x5_create_sha256"]
        before = self.manifest.read_bytes()
        with self.assertRaisesRegex(ValueError, "round"):
            g.candidate.record(self.folder, bad)
        self.assertEqual(before, self.manifest.read_bytes())
        g.candidate.record(self.folder, dict(self.rows[1], **result["rounds"]["1"]))
        with self.assertRaisesRegex(ValueError, "X5 round"):
            g.candidate.record(self.folder, self.rows[2])
        path = self.folder / result["rounds"]["20"]["runtime_log"]["file"]
        path.write_bytes(path.read_bytes()+b" ")
        with self.assertRaises(ValueError):
            g.candidate.inspect(self.folder)

    def test_variant_is_independent_of_the_twenty_scored_creations(self):
        import struct
        import write_x5_seed as seed
        from test_write_first_save import PhysicalEvidence
        from write_session_pages import PAGE

        # All twenty formal creations succeed and remain unchanged.
        scored = self.collect()
        self.assertEqual(scored["passed"], 20)
        formal = self.folder / "x5/create"
        independent = self.cases.root / "preparation"
        shutil.copytree(self.batch, independent)
        info = g.load(independent / "inputs.json")
        info["prepare_variant"] = True
        (independent / "inputs.json").write_text(json.dumps(info), encoding="utf8")
        for n in self.rows:
            path = independent / f"round-{n}.json"
            doc = g.load(path)
            doc["inputs_sha256"] = self.sha(independent / "inputs.json").upper()
            path.write_text(json.dumps(doc), encoding="utf8")
        preflight = self.folder / "preflight"
        with self.assertRaisesRegex(ValueError, "no independent"):
            seed.prepare(independent, preflight)
        with self.assertRaisesRegex(ValueError, "wrong X5 preparation"):
            seed.prepare(self.batch, preflight)
        folder = independent / "live/x5-v2"
        value = 21028729
        branch = g.load(folder / "e3d-v2-branch.json")
        branch["attributes"][-1]["value"] = value
        (folder / "e3d-v2-branch.json").write_text(json.dumps(branch), encoding="utf8")
        diff = g.load(folder / "diff_ams7999_0001.json")
        diff["summary"]["pass"] = False
        diff["summary"]["scopes"]["record"].update(diffs=1, unexempted=1)
        diff["content"]["record"].update(diff_count=1, unexempted_count=1, diffs=[
            dict(key="explicit:CACHID", refno="24383/101743", noun="BRAN", exempt=False,
                 a=[3072,value], b=[3072,1])])
        (folder / "diff_ams7999_0001.json").write_text(json.dumps(diff), encoding="utf8")
        path = independent / "round-1.json"
        doc = g.load(path)
        doc["exit"] = 1
        path.write_text(json.dumps(doc), encoding="utf8")
        project = independent / "first-1/e3d/AvevaMarineSample"
        (project / "ams000").mkdir(parents=True)
        for name in ("ams000/amssys", "ams000/amscom", "evarsAvevaMarineSample.bat"):
            (project / name).write_bytes(name.encode())
        original = project / "ams000/ams7999_0001"
        raw, _, _ = PhysicalEvidence().x5()
        for page, number in ((10,243),(4,242)):
            struct.pack_into(">I",raw,page*PAGE+12,number)
        struct.pack_into(">2I",raw,10*PAGE+0x7F0,242,0)
        struct.pack_into(">I",raw,7*PAGE+60+28,value)
        original.write_bytes(raw)
        token = f"{5001:032x}"
        # This is a separate test source. Never use its run token as a scored run.
        for name in ("e3d.mac", "e3d.log"):
            path = folder / name
            path.write_bytes(path.read_bytes().replace(token.encode(), b"e"*32))
        (folder / f"runner-{token}.pid").rename(folder / ("runner-"+"e"*32+".pid"))
        binding = independent / "first-1/native-seed.json"
        self.write(binding, dict(round=1, token="e"*32, database=self.sha(original),
                                 project=seed.project_identity(project)))
        pin = seed.prepare(independent, preflight)
        self.assertEqual((pin["session"],pin["cache"],pin["round"]), (243,value,1))
        self.assertNotEqual(pin["batch"],scored["rounds"]["1"]["x5_create_sha256"])
        self.assertEqual(pin["preparation_tokens"], ["e"*32] + [f"{n+5000:032x}" for n in range(2, 21)])
        self.assertTrue(formal.is_dir())
        seed.verify_source(project, pin)
        for field, changed in (("cache",1), ("session",244), ("branch","24383/101744"),
                               ("database","0"*64), ("project","1"*64)):
            with self.subTest(field=field), self.assertRaises(ValueError):
                seed.verify_source(project, dict(pin, **{field:changed}))
        struct.pack_into(">I",raw,7*PAGE+60+28,1)
        original.write_bytes(raw)
        with self.assertRaisesRegex(ValueError, "physical"):
            seed.verify_source(project, dict(pin, database=self.sha(original),
                                             project=seed.project_identity(project)))
        self.assertEqual(g.candidate.inspect(self.folder)["status"],"BLOCKED")

    def test_frozen_preparation_preflight_cannot_be_reused(self):
        import write_g1_create
        _, checked = g.candidate.inspect_with_policy(self.folder)
        context = g.x5_inputs(self.folder, checked.g1, checked.pins)
        prepared = g.document_hash({name: {"sha256": item["sha256"]} for name, item in context[0].items()})
        variant = dict(checked.inputs["x5_variant"], preflight=prepared)
        with self.assertRaisesRegex(ValueError, "preparation preflight"):
            write_g1_create.collect(self.folder, self.batch, *context, variant=variant)
        self.assertFalse((self.folder / "x5/create").exists())

    def test_prepare_baseline_binds_the_first_matching_original(self):
        import struct
        import write_x5_seed as seed
        from test_write_first_save import PhysicalEvidence
        from write_session_pages import PAGE

        data = g.load(self.batch / "inputs.json")
        data["prepare_variant"] = True
        (self.batch / "inputs.json").write_text(json.dumps(data), encoding="utf8")
        for n in self.rows:
            p = self.batch / f"round-{n}.json"
            record = g.load(p)
            record["inputs_sha256"] = self.sha(self.batch / "inputs.json").upper()
            p.write_text(json.dumps(record), encoding="utf8")
        project = self.batch / "first-0/e3d/AvevaMarineSample"
        (project / "ams000").mkdir(parents=True)
        for name in ("ams000/amssys", "ams000/amscom", "evarsAvevaMarineSample.bat"):
            (project / name).write_bytes(name.encode())
        db = project / "ams000/ams7999_0001"
        raw, _, _ = PhysicalEvidence().x5()
        for page, n in ((10, 243), (4, 242)):
            struct.pack_into(">I", raw, page*PAGE+12, n)
        struct.pack_into(">2I", raw, 10*PAGE+0x7F0, 242, 0)
        db.write_bytes(raw)
        binding = self.batch / "first-0/native-seed.json"
        meta = dict(round=1, token=f"{5001:032x}", database=self.sha(db),
                    project=seed.project_identity(project))
        self.write(binding, meta)
        proof = self.folder / "preflight"
        self.assertEqual(seed.prepare(self.batch, proof, baseline=True), seed.snapshot(project))
        for key, value in (("round", 2), ("token", "e"*32), ("database", "a"*64), ("project", "b"*64)):
            binding.write_text(json.dumps(dict(meta, **{key: value})), encoding="utf8")
            with self.subTest(key=key), self.assertRaises(ValueError):
                seed.prepare(self.batch, proof, baseline=True)
        binding.write_text(json.dumps(meta), encoding="utf8")
        marker = db.with_name(".ams7999_0001.e3dio-pending")
        marker.touch()
        with self.assertRaisesRegex(ValueError, "unresolved"):
            seed.snapshot(project)
        marker.unlink()
        self.assertEqual(seed.prepare(self.batch, proof, baseline=True)["cache"], 1)

    def test_mismatching_cache_is_retained_as_a_real_failure(self):
        path = self.locations[2]
        def change(name, fn):
            obj = g.load(name)
            fn(obj)
            name.write_text(json.dumps(obj), encoding="utf8")
        def difference(obj):
            obj["summary"]["pass"] = False
            obj["summary"]["scopes"]["record"].update(diffs=1, unexempted=1)
            obj["content"]["record"].update(diff_count=1, unexempted_count=1, diffs=[
                dict(key="explicit:CACHID", refno="24383/101743", noun="BRAN", exempt=False,
                     a=[3072,21028729], b=[3072,1])])
        change(path / "e3d-v2-branch.json", lambda obj: obj["attributes"][-1].update(value=21028729))
        with self.assertRaises(ValueError):
            self.collect()
        change(self.batch / "round-2.json", lambda obj: obj.update(exit=1))
        change(path / "diff_ams7999_0001.json", difference)
        summary = self.collect()
        self.assertEqual(summary["passed"], 19)
        row = dict(self.rows[2], **summary["rounds"]["2"])
        self.assertEqual(g.candidate.record(self.folder, row)["cases"][row["case"]], "FAIL")
