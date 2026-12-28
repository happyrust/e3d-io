"""Synthetic inputs exercise only the offline inventory."""
import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import check_write_readiness as readiness


class Readiness(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name).resolve()
        self.project = self.base / "AvevaMarineSample"
        self.db = self.project / "ams000"
        self.db.mkdir(parents=True)
        self.a = self.base / "primary"
        self.b = self.base / "secondary"
        self.bin = self.base / "bin"
        for folder in (self.a, self.b, self.bin):
            folder.mkdir()
            for name in (readiness.BINARIES if folder == self.bin else readiness.PROGRAMS):
                (folder / name).write_text(folder.name if name == "core.dll" else name)
        self.runner = self.base / "never-run.cmd"
        self.runner.write_text("exit /b 99")
        setup = self.project / "evarsAvevaMarineSample.bat"
        setup.write_text("synthetic")
        mock = patch.object(readiness, "EVARS", readiness.digest(setup))
        mock.start()
        self.addCleanup(mock.stop)
        for name in ("amssys", "amscom"):
            (self.db / name).write_bytes(name.encode())
        for n, number in readiness.EXPECTED.items():
            self.store(n, number)
        self.params = dict(active=0, runner=self.runner, runner_sha256=readiness.digest(self.runner),
                           dumps=self.base, reports=self.base)

    def store(self, n, number):
        data = bytearray(8 * readiness.PAGE)
        struct.pack_into(">14I", data, 0, 0, 2, n, 1, 1, 0, 0, 0, 0, 0, 7, 1, 4, 512)
        struct.pack_into(">9I", data, 7*readiness.PAGE, 3, 3, 1, number, 0, 7, 1, 6, 1)
        (self.db / f"ams{n}_0001").write_bytes(data)

    def run_check(self, **overrides):
        return readiness.inspect_pair(self.a, self.b, self.project, self.bin, **dict(self.params, **overrides))

    def test_read_only_and_no_automatic_approval(self):
        def state():
            return {p: hashlib.sha256(p.read_bytes()).hexdigest() for p in self.base.rglob("*") if p.is_file()}
        before = state()
        with patch("subprocess.run", side_effect=AssertionError("process launched")), \
                patch.object(readiness, "seed", side_effect=["a"*64, "b"*64]):
            result = self.run_check()
        self.assertEqual(result["status"], "INSPECTED")
        self.assertEqual(result["native_preflight"], "NOT_RUN")
        self.assertFalse(result["native_started"])
        self.assertFalse(result["production_accepted"])
        self.assertEqual(state(), before)

    def test_missing_preparations_do_not_block_collecting_them(self):
        self.store(7997, 531)
        phases = self.run_check()["phase_blockers"]
        self.assertEqual(phases["move_setup"], ["7997"])
        self.assertEqual(phases["x5_variant"], ["variant"])
        self.assertEqual(phases["x5_baseline"], ["baseline"])
        self.assertEqual(phases["x5_prepare"], [])
        self.assertEqual(phases["read_preflight"], [])

    def test_reject_untrusted_launch_or_busy_session(self):
        for opts, field in ((dict(active=1), "processes"), (dict(active=False), "processes"),
                            (dict(active=None), "processes"), (dict(runner=None), "runner"),
                            (dict(runner_sha256="a"*64), "runner"), (dict(runner_sha256=None), "runner"),
                            (dict(reports=None), "wer_archive"), (dict(dumps=None), "des_dumps")):
            with self.subTest(opts=opts):
                result = self.run_check(**opts)
                self.assertEqual(result["status"], "BLOCKED")
                self.assertTrue(all(field in keys for keys in result["phase_blockers"].values()))

    def test_bad_database_and_pending_publication(self):
        db = self.db / "ams7999_0001"
        before = db.read_bytes()
        marker = db.with_name("." + db.name + ".e3dio-pending")
        marker.touch()
        self.assertIn("7999", self.run_check()["blockers"])
        marker.unlink()
        for raw in (before[:-1], bytes(len(before)), (self.db / "ams8000_0001").read_bytes()):
            db.write_bytes(raw)
            self.assertIn("7999", self.run_check()["blockers"])
            self.assertEqual(db.read_bytes(), raw)

    def test_changed_evars_duplicate_core_and_missing_program(self):
        (self.project / "evarsAvevaMarineSample.bat").write_text("new")
        (self.b / "core.dll").write_bytes((self.a / "core.dll").read_bytes())
        (self.bin / "e3d-write.exe").unlink()
        self.assertTrue({"evars", "environments", "e3d-write.exe"} <= self.run_check()["blockers"].keys())

    def test_pin_must_match_the_actual_start(self):
        path = self.base / "bad.json"
        path.write_text("{}")
        result = self.run_check(variant=(self.project, path), baseline=(self.project, path))
        self.assertIn("variant", result["blockers"])
        self.assertIn("baseline", result["blockers"])
        self.assertEqual(result["phase_blockers"]["x5_prepare"], [])

    def test_no_linked_runner_or_untrusted_paths(self):
        alias = self.base / "alias.cmd"
        alias.hardlink_to(self.runner)
        self.assertIn("runner", self.run_check()["blockers"])
        with self.assertRaises(ValueError):
            readiness.local(self.base / ".." / self.base.name)
        with self.assertRaises(ValueError):
            readiness.local(Path("relative"))
        if readiness.os.name == "nt":
            with self.assertRaises(ValueError):
                readiness.local(Path("C:/Windows"))

    def test_duplicate_preparation_and_wrong_runner_identity(self):
        with patch.object(readiness, "seed", return_value="d"*64):
            result = self.run_check()
        self.assertIn("variant", result["blockers"])
        self.assertEqual(result["phase_blockers"]["x5_prepare"], [])
        exe = self.a / "des.exe"
        result = self.run_check(runner=exe, runner_sha256=readiness.digest(exe))
        self.assertIn("runner", result["blockers"])

    def test_executable_mismatch_and_missing_core(self):
        (self.b / "des.exe").write_bytes(b"wrong executable")
        (self.a / "core.dll").unlink()
        blockers = self.run_check()["blockers"]
        self.assertIn("des.exe", blockers)
        self.assertIn("primary/core.dll", blockers)
        self.assertNotIn("environments", blockers)

    def test_valid_baseline_rejects_substitution_and_pending_marker(self):
        import json
        from test_write_first_save import PhysicalEvidence

        path = self.base / "prepared" / "AvevaMarineSample"
        (path / "ams000").mkdir(parents=True)
        for name in ("evarsAvevaMarineSample.bat", "ams000/amscom", "ams000/amssys"):
            (path / name).write_bytes((self.project / name).read_bytes())
        raw, _, _ = PhysicalEvidence().x5()
        for page, number in ((10, 243), (4, 242)):
            struct.pack_into(">I", raw, page * readiness.PAGE + 12, number)
        struct.pack_into(">2I", raw, 10 * readiness.PAGE + 0x7F0, 242, 0)
        db = path / "ams000/ams7999_0001"
        db.write_bytes(raw)
        pin = self.base / "start.json"
        pin.write_text(json.dumps(readiness.snapshot(path)), encoding="utf8")
        result = self.run_check(baseline=(path, pin))
        self.assertEqual(result["phase_blockers"]["x5_baseline"], [])
        self.assertEqual(result["seeds"]["baseline"], readiness.digest(db))
        marker = db.with_name("." + db.name + ".e3dio-pending")
        marker.touch()
        self.assertIn("baseline", self.run_check(baseline=(path, pin))["blockers"])
        marker.unlink()
        raw[-1] ^= 1
        db.write_bytes(raw)
        self.assertIn("baseline", self.run_check(baseline=(path, pin))["blockers"])

    def test_live_project_and_move_require_different_input_groups(self):
        self.store(8000, 1215)
        self.store(7997, 532)
        result = self.run_check()
        self.assertEqual(result["phase_blockers"]["move_setup"], ["7997", "8000"])
        self.assertEqual(result["phase_blockers"]["read_preflight"], [])
        self.assertFalse(result["isolation_verified"])
        self.assertFalse(result["licence_checked"])

    def test_file_reused_for_unrelated_roles_is_not_an_installation(self):
        for dest, src, label in (
            (self.a/"Core3D.dll", self.a/"core.dll", "environments"),
            (self.b/"core.dll", self.a/"des.exe", "environments"),
            (self.bin/"e3d-write.exe", self.bin/"e3d-descriptor.exe", "binaries"),
            (self.bin/"e3d-descriptor.exe", self.b/"Core3D.dll", "binaries"),
        ):
            with self.subTest(label=label), patch.object(readiness, "seed", side_effect=["a"*64, "b"*64]):
                old = dest.read_bytes()
                try:
                    dest.write_bytes(src.read_bytes())
                    result = self.run_check()
                    self.assertEqual(result["status"], "BLOCKED")
                    self.assertIn(label, result["phase_blockers"]["read_preflight"])
                finally:
                    dest.write_bytes(old)

    def test_other_pending_files_also_block_a_project_copy(self):
        for name in (".ams7998_0001.e3dio-pending", ".AMS1112_0001.E3DIO-PENDING"):
            with self.subTest(name=name), patch.object(readiness, "seed", side_effect=["a"*64, "b"*64]):
                marker = self.db / name
                marker.write_text("manual review")
                try:
                    result = self.run_check()
                    self.assertEqual(result["status"], "BLOCKED")
                    self.assertIn("project", result["phase_blockers"]["read_preflight"])
                    self.assertEqual(marker.read_text(), "manual review")
                finally:
                    marker.unlink()

    def test_regular_project_files_and_an_unrelated_hard_link(self):
        extra = self.db/"unscored"
        extra.write_bytes(b"ok")
        self.assertNotIn("project", self.run_check()["blockers"])
        (self.base/"alias").hardlink_to(extra)
        self.assertIn("project", self.run_check()["blockers"])

    def test_runner_hash_is_checked_against_independent_input(self):
        known = {n: readiness.digest(self.a/n) for n in readiness.PROGRAMS}
        with patch.object(readiness, "RUNTIMES", {"one": known}), \
                patch.object(readiness, "windows_state", return_value=(0, self.base, self.base)), \
                patch("subprocess.run", side_effect=AssertionError("runner executed")):
            result = readiness.launch_check(self.a, self.runner, self.params["runner_sha256"], self.project)
            self.assertEqual(result["status"], "INSPECTED")
            self.assertFalse(result["native_started"])
            self.assertFalse(result["production_accepted"])
            for wrong in (None, "1"*64, "xyz"):
                with self.assertRaises(ValueError):
                    readiness.launch_check(self.a, self.runner, wrong, self.project)
            with self.assertRaises(ValueError):
                readiness.launch_check(self.a, self.a/"des.exe", known["des.exe"], self.project)
            with self.assertRaises(ValueError):
                readiness.launch_check(self.b, self.runner, self.params["runner_sha256"], self.project)
            for state in [(1,self.base,self.base), (False,self.base,self.base), (None,self.base,self.base),
                          (0,None,self.base), (0,self.base,None), (0,self.base,self.runner)]:
                with patch.object(readiness, "windows_state", return_value=state), self.assertRaises(ValueError):
                    readiness.launch_check(self.a, self.runner, self.params["runner_sha256"], self.project)
            self.runner.write_text("exit 97")
            with self.assertRaises(ValueError):
                readiness.launch_check(self.a, self.runner, self.params["runner_sha256"], self.project)

    def test_launch_refuses_pending_and_unreviewed_project_settings(self):
        known = {n: readiness.digest(self.a / n) for n in readiness.PROGRAMS}
        with patch.object(readiness, "RUNTIMES", {"one": known}), \
                patch.object(readiness, "windows_state", return_value=(0, self.base, self.base)), \
                patch("subprocess.run", side_effect=AssertionError("launcher executed")):
            marker = self.db / ".ams7998_0001.e3dio-pending"
            marker.touch()
            with self.assertRaises(ValueError):
                readiness.launch_check(self.a, self.runner, self.params["runner_sha256"], self.project)
            marker.unlink()
            (self.project / "evarsAvevaMarineSample.bat").write_bytes(b"unexpected")
            with self.assertRaises(ValueError):
                readiness.launch_check(self.a, self.runner, self.params["runner_sha256"], self.project)

    def test_pinned_file_sets_are_role_specific(self):
        expected = {name: {key: readiness.digest(folder / key) for key in readiness.PROGRAMS}
                    for name, folder in (("primary", self.a), ("secondary", self.b))}
        self.assertNotIn("primary/version", self.run_check(expected_programs=expected)["blockers"])
        (self.a/"core.dll").write_bytes(b"different release")
        report = self.run_check(expected_programs=expected)
        self.assertTrue(all("primary/version" in keys for keys in report["phase_blockers"].values()))

    def test_variant_must_retain_the_preparation_rounds(self):
        import json
        pin = self.base/"variant.json"
        data = {"database":"f"*64}
        pin.write_text(json.dumps(data))
        with patch.object(readiness, "validate_inputs"), patch.object(readiness, "verify_source"):
            result = self.run_check(variant=(self.project, pin))
            self.assertIn("variant", result["phase_blockers"]["x5_variant"])
            self.assertEqual(result["phase_blockers"]["x5_prepare"], [])
