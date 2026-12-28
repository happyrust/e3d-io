"""Offline tests for the ordinary TTY entry and the existing-session PML handoff."""

from contextlib import nullcontext, redirect_stderr, redirect_stdout
from io import StringIO
import os
from pathlib import Path, PureWindowsPath
import tempfile
import unittest
from unittest.mock import patch

import check_pml_tty as tty
from test_write_pml_readback import TOKEN, evidence, sample_log

PROJECT = PureWindowsPath("D:/isolated/AvevaMarineSample")
PROGRAM = PureWindowsPath("D:/isolated/read-001/run.mac")
BANNER = f"=== E3D TTY project=AMS mdb=/ALL macro={PROGRAM.as_posix()} ==="
RECEIPT = [
    f"E3D project root: {PROJECT}",
    f"E3D project evars: {PROJECT / tty.EVAR}",
    "PMLUI set to E:\\runtime\\PMLUI\\",
    BANNER,
    "detached pid=104",
    "detached pid=104 exit=0",
    "=== E3D TTY EXIT CODE: 0 ===",
]


def console(lines=RECEIPT):
    return ("\r\n".join(lines) + "\r\n").encode("ascii")


class Driver(unittest.TestCase):
    def test_ordinary_wer_exception_is_specific_to_the_system_archive(self):
        system = Path("C:/ProgramData/Microsoft/Windows/WER/ReportArchive")
        with (
            patch.object(tty, "check_entry", return_value={}),
            patch.object(tty, "windows_state") as state,
            patch.object(Path, "is_dir", return_value=True),
            patch.dict(os.environ, {"SystemDrive": "C:"}),
        ):
            state.return_value = (1, system, None)
            self.assertIn("wer_archive", tty.inspect_host(None, None)["blockers"])
            report = tty.inspect_host(None, None, allow_system_wer=True)
            self.assertEqual(set(report["blockers"]), {"processes", "des_dumps"})
            self.assertEqual(report["report_archive"], str(system))
            for path in (None, Path("C:/other"), Path("C:/ProgramData/other/ReportArchive")):
                state.return_value = (0, path, None)
                self.assertIn(
                    "wer_archive", tty.inspect_host(None, None, allow_system_wer=True)["blockers"]
                )

    def test_com_is_limited_to_the_observed_login_slots(self):
        original = bytes(120 * 2048)
        now = bytearray(original)
        for p, i in [(52, 12), (52, 18), (89, 49), (119, 57)]:
            now[p * 2048 + 4 * i] = 31
        self.assertEqual(tty.check_communication(original, now), {"52": [12, 18], "89": [49], "119": [57]})
        self.assertEqual(tty.check_communication(original, original), {})
        for p, i in [(0, 0), (52, 11), (52, 19), (89, 51), (119, 56), (118, 57)]:
            other = now.copy()
            other[p * 2048 + 4 * i] = 1
            with self.assertRaises(ValueError):
                tty.check_communication(original, other)
        with self.assertRaises(ValueError):
            tty.check_communication(original, now[:-1])

    def test_no_wer_exception_for_absent_directory(self):
        path = Path("C:/ProgramData/Microsoft/Windows/WER/ReportArchive")
        with (
            patch.object(tty, "check_entry", return_value={}),
            patch.object(tty, "windows_state", return_value=(0, path, None)),
            patch.object(Path, "is_dir", return_value=False),
        ):
            self.assertIn("wer_archive", tty.inspect_host(None, None, allow_system_wer=True)["blockers"])

    def test_waited_for_the_same_design(self):
        self.assertEqual(tty.check_exit(console(), 0, PROJECT, PROGRAM), 104)
        for value in (1, 124, False):
            with self.assertRaises(ValueError):
                tty.check_exit(console(), value, PROJECT, PROGRAM)

    def test_neither_outer_success_nor_duplicate_markers_are_proof(self):
        for i in (0, 1, 3, 4, 5, 6):
            for change in ([], [RECEIPT[i]] * 2, [RECEIPT[i], " " + RECEIPT[i].lower()]):
                with self.subTest(i=i, change=change), self.assertRaises(ValueError):
                    tty.check_exit(console(RECEIPT[:i] + change + RECEIPT[i + 1 :]), 0, PROJECT, PROGRAM)

    def test_extra_exit_with_irregular_spacing_is_not_ignored(self):
        for line in (
            "detached   pid=501 exit=1",
            "=== E3D  TTY EXIT CODE: 22 ===",
            "  E3D project root : D:\\other",
            "detached PID = 77",
        ):
            with self.subTest(line=line), self.assertRaises(ValueError):
                tty.check_exit(console([*RECEIPT, line]), 0, PROJECT, PROGRAM)

    def test_reject_wrong_binding_or_exit(self):
        for old, new in (
            (b"D:\\isolated", b"D:\\original"),
            (b"evarsAvevaMarineSample", b"custom_evars"),
            (b"project=AMS", b"project=TES"),
            (b"/ALL", b"/OTHER"),
            (b"run.mac", b"other.mac"),
            (b"104 exit=0", b"105 exit=0"),
            (b"104 exit=0", b"104 exit=1"),
            (b"CODE: 0", b"CODE: 1"),
            (b"104", b"0"),
        ):
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                tty.check_exit(console().replace(old, new), 0, PROJECT, PROGRAM)

    def test_reject_reordered_driver_transcript(self):
        for a, b in ((0, 1), (1, 3), (3, 4), (4, 5), (5, 6)):
            lines = RECEIPT.copy()
            lines[a], lines[b] = lines[b], lines[a]
            with self.subTest(a=a, b=b), self.assertRaises(ValueError):
                tty.check_exit(console(lines), 0, PROJECT, PROGRAM)

    def test_batch_paths_cannot_contain_commands_or_devices(self):
        self.assertEqual(tty.batch_path(PROGRAM), str(PROGRAM))
        for text in (
            "C:\\x",
            "D:relative",
            "\\\\server\\share",
            "D:\\a\\..\\q",
            "D:\\bad.\\q",
            "D:\\bad name",
            "D:\\%TEMP%",
            "D:\\x&echo",
            "D:\\x\nEXIT",
            "D:\\CON.mac",
        ):
            with self.subTest(text=text), self.assertRaises(ValueError):
                tty.batch_path(text)


class Isolated(unittest.TestCase):
    def setUp(self):
        cleanup = tempfile.TemporaryDirectory(prefix="e3dio-pml-")
        self.addCleanup(cleanup.cleanup)
        self.base = Path(cleanup.name)
        self.project = self.base / "AvevaMarineSample"
        self.project.mkdir()
        (self.project / tty.EVAR).write_bytes(b"test setup")
        self.install = self.base / "runtime"
        self.install.mkdir()
        self.program = self.base / ("read-" + TOKEN) / "run.mac"
        self.program.parent.mkdir()
        self.program.write_bytes(b"dummy")
        self.enterContext(patch.object(tty, "EVARS", tty.digest(self.project / tty.EVAR)))
        self.enterContext(patch.dict(os.environ, {"TEMP": str(self.base.parent)}))
        if os.name != "nt":
            self.enterContext(patch.object(tty, "batch_path", str))

    def test_child_does_not_inherit_old_ams_and_output_paths(self):
        with patch.dict(
            os.environ,
            {
                "AMS000": "C:\\original",
                "L3_E3D_LAUNCH_MODE": "attached",
                "L3_E3D_CONSOLE_MODE": "show",
                "AVEVA_DESIGN_PLOTS": "C:\\plots",
                "AVEVA_DESIGN_REP_DIR": "C:\\reports",
                "AVEVA_DESIGN_INSTALLED_DIR": "C:\\old",
                "L3_E3D_PROJECT_EVAR": "C:\\old.bat",
            },
        ):
            env = tty.environment(self.project, self.install, self.program)
            self.assertEqual(os.environ["AMS000"], "C:\\original")
        self.assertEqual(env["L3_E3D_MDB"], "/ALL")
        self.assertEqual(env["L3_E3D_PROJECT"], "AMS")
        self.assertEqual(Path(env["L3_E3D_PROJECTS_DIR"]), self.base)
        self.assertEqual(Path(env["L3_E3D_PROJECT_EVAR"]), self.project / tty.EVAR)
        self.assertEqual(Path(env["AMS000"]), self.project / "ams000")
        self.assertEqual(Path(env["AVEVA_DESIGN_INSTALLED_DIR"]), self.install)
        self.assertEqual(Path(env["L3_E3D_PID_FILE"]), self.program.parent / "tty.pid")
        for name in ("L3_E3D_LAUNCH_MODE", "L3_E3D_CONSOLE_MODE"):
            self.assertNotIn(name, env)
        self.assertEqual(env["TEMP"], env["TMP"])
        self.assertEqual(env["TEMP"], env["TMPDIR"])
        for name in (
            "TEMP",
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "AVEVA_APPLICATION_DATA",
            "AVEVA_DESIGN_USER",
            "AVEVA_DESIGN_WORK",
            "AVEVA_DESIGN_DFLTS",
            "AVEVA_DESIGN_LOG",
            "AVEVA_DESIGN_ABA_LOG",
            "AVEVA_DESIGN_PLOTS",
            "AVEVA_DESIGN_REP_DIR",
            "PDMSLOG",
            "PDMSUSER",
            "PDMSWK",
            "PSModuleAnalysisCachePath",
        ):
            with self.subTest(name=name):
                self.assertTrue(Path(env[name].rstrip("\\")).is_relative_to(self.program.parent))

    def test_mandatory_dictionary_is_not_linked_and_private_files_are_read_only(self):
        source = self.base / "source"
        (source / "ams000").mkdir(parents=True)
        (self.project / "ams000").mkdir()
        original = source / tty.DICTIONARY
        original.write_bytes(bytes(169984))
        p = self.project / "ams000/amssys"
        p.write_bytes(b"original system content")
        self.enterContext(patch.object(tty, "FILES", ("ams000/amssys",)))
        self.enterContext(patch.object(tty, "DICTIONARY_PIN", tty.digest(original)))
        self.enterContext(patch.object(tty, "windows_design_processes", return_value=0))
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            with tty.query_inputs(source, self.project):
                self.assertFalse(original.samefile(self.project / tty.DICTIONARY))
                self.assertEqual(p.stat().st_mode & 0o200, 0)
                self.assertNotEqual(original.stat().st_mode & 0o200, 0)
                raise RuntimeError("interrupted")
        self.assertFalse((self.project / tty.DICTIONARY).exists())
        self.assertNotEqual(p.stat().st_mode & 0o200, 0)
        self.assertEqual(p.read_bytes(), b"original system content")
        self.assertEqual(original.read_bytes(), bytes(169984))
        original.write_bytes(b"B" * 169984)
        with self.assertRaises(ValueError), tty.query_inputs(source, self.project):
            self.fail("substituted dictionary accepted")

    def test_no_original_project_or_unexpected_override(self):
        other = self.base / "original" / self.project.name
        other.mkdir(parents=True)
        (other / tty.EVAR).write_bytes(b"test setup")
        with self.assertRaises(ValueError):
            tty.environment(other, self.install, self.program)
        (self.base / "custom_evars.bat").touch()
        with self.assertRaises(ValueError):
            tty.environment(self.project, self.install, self.program)

    def test_process_environment_rejects_control_characters_without_echoing_input(self):
        with patch.dict(os.environ, {"L3_E3D_LOGIN": "private&echo"}), self.assertRaises(ValueError) as exc:
            tty.environment(self.project, self.install, self.program)
        self.assertNotIn("private", str(exc.exception))

    def test_no_process_when_host_is_blocked_or_changed(self):
        with (
            patch.object(tty, "inspect_host", return_value={"blockers": {"processes": "busy"}}),
            patch.object(tty.subprocess, "run") as start,
        ):
            for errors in ({"wer_archive": "not isolated"}, {}):
                with self.assertRaises(ValueError):
                    tty.launch(
                        self.install,
                        self.base / "entry.bat",
                        self.project,
                        self.program,
                        b"dummy",
                        {"blockers": errors},
                    )
            start.assert_not_called()

    def test_no_process_with_reused_log_or_changed_macro(self):
        host = {"blockers": {}}
        with (
            patch.object(tty, "inspect_host", return_value=host),
            patch.object(tty.subprocess, "run") as start,
        ):
            with self.assertRaises(ValueError):
                tty.launch(
                    self.install, self.base / "entry.bat", self.project, self.program, b"wrong", host
                )
            (self.program.parent / "attributes.log").write_bytes(b"stale")
            with self.assertRaises(ValueError):
                tty.launch(
                    self.install, self.base / "entry.bat", self.project, self.program, b"dummy", host
                )
            start.assert_not_called()


class ExistingSession(unittest.TestCase):
    def setUp(self):
        cleanup = tempfile.TemporaryDirectory()
        self.addCleanup(cleanup.cleanup)
        self.root = Path(cleanup.name)
        self.bundle = self.root / "archive"
        self.bundle.mkdir()
        self.ev = evidence("create")
        self.ev.update(disk="PASS", databases={"8000": "a" * 64, "7997": "b" * 64})
        self.enterContext(patch.object(tty.cli, "disk_inputs", return_value=({"create": self.ev}, {})))
        self.launch = self.enterContext(patch.object(tty.subprocess, "run", side_effect=AssertionError))
        self.prepared = self.root / "prepared"

    def invoke(self, *args):
        with redirect_stdout(StringIO()), redirect_stderr(StringIO()):
            try:
                return tty.main([*map(str, args), "--bundle", str(self.bundle)])
            except SystemExit as error:
                return error.code

    def prepare(self):
        self.assertEqual(self.invoke("prepare", "--out", self.prepared), 0)
        return tty.cli.load(self.prepared / "request.json")

    def compare(self, log, dest="compared"):
        return self.invoke("compare", "--prepared", self.prepared, "--log", log, "--out", self.root / dest)

    def test_handoff_does_not_close_or_write_the_current_session(self):
        request = self.prepare()
        text = (self.prepared / "readback.mac").read_text("ascii")
        self.assertEqual(text.splitlines()[-1], "ALPHA LOG END")
        self.assertNotRegex(text, r"(?i)FINISH|SAVEWORK|DELETE|MODIFY|RECONNECT|NEW | OVER\b")
        self.assertEqual(text.count(request["token"]), 2)
        self.assertNotEqual(request["token"], TOKEN)
        self.assertIn((self.prepared / "attributes.log").as_posix(), text)
        self.assertEqual(text.count("Q SESSION"), 2)
        self.assertEqual(text.count("Q ATT"), 8)
        self.assertEqual(text.count("CHECK CE"), 3)
        self.assertFalse((self.prepared / "attributes.log").exists())
        self.assertEqual(self.invoke("prepare", "--out", self.prepared), 2)
        self.launch.assert_not_called()

    def test_prepared_files_belong_to_this_path_and_case(self):
        ticket = self.prepare()
        log = self.root / "received.log"
        log.write_bytes(sample_log("create").replace(TOKEN.encode(), ticket["token"].encode()))
        other = self.root / "moved"
        other.mkdir()
        for name in ("request.json", "readback.mac"):
            (other / name).write_bytes((self.prepared / name).read_bytes())
        self.prepared = other
        self.assertEqual(self.compare(log), 2)
        self.assertFalse((self.root / "compared").exists())

    def test_new_marker_each_time_and_no_old_logs(self):
        req = self.prepare()
        log = self.root / "old.log"
        log.write_bytes(sample_log("create"))
        self.assertEqual(self.compare(log), 2)
        self.assertFalse((self.root / "compared/result.json").exists())
        self.prepared = self.root / "second"
        self.assertNotEqual(self.prepare()["token"], req["token"])

    def test_manual_match_stays_separate_from_driver_and_guarded_results(self):
        request = self.prepare()
        log = self.root / "received.log"
        log.write_bytes(sample_log("create").replace(TOKEN.encode(), request["token"].encode()))
        self.assertEqual(self.compare(log), 2)
        result = tty.cli.load(self.root / "compared/result.json")
        self.assertEqual(result["comparison"], "MATCH")
        self.assertEqual(result["pml"], "UNVERIFIED")
        self.assertFalse(result["g1_accepted"] or result["production_accepted"] or result["native_started"])
        self.assertEqual(len(result["comparisons"]), 107)
        self.assertIn("写后磁盘实读", (self.root / "compared/index.html").read_text("utf8"))
        self.launch.assert_not_called()

    def test_manual_difference_identifies_request_disk_and_measured_value(self):
        token = self.prepare()["token"].encode()
        log = self.prepared / "attributes.log"
        log.write_bytes(
            sample_log("create").replace(TOKEN.encode(), token).replace(b"Hbore 65mm", b"Hbore 64mm")
        )
        self.assertEqual(self.compare(log), 1)
        result = tty.cli.load(self.root / "compared/result.json")
        self.assertEqual(result["comparison"], "DIFFERENT")
        (difference,) = [row for row in result["comparisons"] if not row["matched"]]
        self.assertEqual((difference["refno"], difference["field"]), ("24384/26732", "HBOR"))
        self.assertEqual([difference[k] for k in ("expected", "disk", "actual")], [65, 65, 64])

    def test_bad_options_and_output_paths_do_not_create_a_handoff(self):
        for args in (
            ("compare",),
            ("prepare", "--entry", "example.bat"),
            ("run",),
            ("prepare", "--log", "unused"),
            ("prepare", "--case", "other"),
            ("prepare", "--case", "all"),
            ("prepare", "--allow-system-wer"),
        ):
            self.assertEqual(self.invoke(*args, "--out", self.prepared), 2)
        self.assertFalse(self.prepared.exists())
        self.assertEqual(self.invoke("prepare", "--out", self.bundle / "inside"), 2)
        self.assertFalse((self.bundle / "inside").exists())
        invalid = self.root / "$unsafe"
        self.assertEqual(self.invoke("prepare", "--out", invalid), 2)
        self.assertFalse(invalid.exists())
        self.launch.assert_not_called()

    def test_session_stamp_and_truncated_log_do_not_produce_field_matches(self):
        token = self.prepare()["token"].encode()
        log = self.prepared / "attributes.log"
        body = sample_log("create").replace(TOKEN.encode(), token)
        for changed in (
            body[:-40],
            body.replace(b"Date: 14:30", b"Date: 14:31", 1),
            body.replace(b"number 532", b"number 533", 1),
            body + body,
            b"X" * (1024 * 1024 + 1),
        ):
            log.write_bytes(changed)
            self.assertEqual(
                self.invoke("compare", "--prepared", self.prepared, "--out", self.root / "compared"), 2
            )
            self.assertFalse((self.root / "compared").exists())

    def test_driver_blocked_without_copy_or_native_start(self):
        folder = self.root / "driver"
        entry = self.root / "launcher" / "entry.bat"
        entry.parent.mkdir()
        entry.touch()
        host = {"blockers": {"wer_archive": "non-system drive required"}}
        if os.name != "nt":
            self.skipTest("BAT is Windows-only")
        with patch.object(tty, "inspect_host", return_value=host), patch.object(tty, "workspace") as copy:
            self.assertEqual(
                self.invoke(
                    "run",
                    "--source",
                    self.bundle,
                    "--entry",
                    entry,
                    "--install",
                    self.bundle,
                    "--schema",
                    self.bundle,
                    "--bin",
                    self.bundle,
                    "--out",
                    folder,
                ),
                2,
            )
            copy.assert_not_called()
        self.launch.assert_not_called()
        result = tty.cli.load(folder / "result.json")
        self.assertEqual(result["blockers"], host["blockers"])
        self.assertIs(result["native_started"], False)
        self.assertEqual((result["pml"], result["disk"]), ("NOT_RUN", "NOT_RUN"))
        self.assertFalse((folder / "attributes.log").exists())
        self.assertNotIn("FINISH", (folder / "readback.mac").read_text("ascii"))

    @unittest.skipUnless(os.name == "nt", "The BAT driver is Windows-only")
    def test_ordinary_driver_requires_the_new_log_as_well_as_the_exit(self):
        self.ev.update(
            state={k: dict(expng=1, sha256_except_expng="5" * 64) for k in tty.DESIGN},
            comparisons=tty.cli.compare(self.ev["expected"], self.ev["records"]),
        )
        entry = self.root / "driver" / "entry.bat"
        entry.parent.mkdir()
        entry.touch()
        project = self.root / "private" / "AvevaMarineSample"
        project.mkdir(parents=True)
        self.enterContext(patch.object(tty, "inspect_host", return_value={"blockers": {}}))
        self.enterContext(patch.object(tty, "workspace", return_value=nullcontext(project)))
        self.enterContext(patch.object(tty, "rebuild"))
        self.enterContext(patch.object(tty, "query_inputs", return_value=nullcontext()))
        (project / "ams000").mkdir()
        (project / tty.DICTIONARY).write_bytes(b"private dictionary")
        self.enterContext(patch.object(tty, "DICTIONARY_PIN", tty.digest(project / tty.DICTIONARY)))
        self.enterContext(patch.object(tty.cli, "verify_disk_again"))
        self.enterContext(patch.object(tty.cli, "confirmed", return_value=self.ev))
        self.enterContext(patch.object(tty, "FILES", tuple(tty.DESIGN.values())))
        self.enterContext(patch.object(tty, "identity", return_value=self.ev["state"]["8000"]))
        self.enterContext(patch.object(tty, "environment", return_value={}))
        for mode, rc in (("match", 0), ("different", 1), ("missing", 2), ("old", 2), ("bad-exit", 2)):
            out = self.root / mode

            def driver(cmd, *, cwd, env, **kwargs):
                program = cwd / "run.mac"
                self.assertEqual(cmd[-2:], [str(entry), program.as_posix()])
                text = program.read_text("ascii")
                self.assertTrue(text.endswith("ALPHA LOG END\nFINISH\n"))
                self.assertNotIn("SAVEWORK", text)
                token = text.split("E3DIO-READ-BEGIN ")[1].splitlines()[0]
                log = sample_log("create")
                if mode != "old":
                    log = log.replace(TOKEN.encode(), token.encode())
                if mode == "different":
                    log = log.replace(b"Cref /IO-EQUIP-065/B1", b"Cref Nulref", 1)
                if mode != "missing":
                    (cwd / "attributes.log").write_bytes(log)
                received = console().replace(str(PROJECT).encode(), str(project).encode())
                received = received.replace(PROGRAM.as_posix().encode(), program.as_posix().encode())
                if mode == "bad-exit":
                    received = received.replace(b"104 exit=0", b"104 exit=1")
                return tty.subprocess.CompletedProcess(cmd, 0, received)

            self.launch.side_effect = driver
            with self.subTest(mode=mode):
                self.assertEqual(
                    self.invoke(
                        "run",
                        "--source",
                        self.bundle,
                        "--entry",
                        entry,
                        "--install",
                        self.bundle,
                        "--schema",
                        self.bundle,
                        "--bin",
                        self.bundle,
                        "--out",
                        out,
                    ),
                    rc,
                )
                result = tty.cli.load(out / "result.json")
                self.assertFalse(result["g1_accepted"] or result["production_accepted"])
                if rc == 2:
                    self.assertNotIn("comparison", result)
                    self.assertEqual(result["status"], "BLOCKED")
                else:
                    self.assertEqual(result["pid"], 104)
                    self.assertEqual(result["comparison"], "DIFFERENT" if rc else "MATCH")
                    self.assertEqual(result["pml"], "READ")
                    if rc:
                        (diff,) = [v for v in result["comparisons"] if not v["matched"]]
                        self.assertEqual((diff["field"], diff["refno"]), ("CREF", "24381/57710"))

    def test_temporary_session_checks_both_files_and_never_starts_a_process(self):
        self.ev["state"] = {k: dict(expng=2, sha256_except_expng="3" * 64) for k in tty.DESIGN}
        project = self.root / "private" / "AvevaMarineSample"
        project.mkdir(parents=True)
        self.enterContext(patch.object(tty, "workspace", return_value=nullcontext(project)))
        self.enterContext(patch.object(tty, "rebuild"))
        self.enterContext(patch.object(tty, "query_inputs", return_value=nullcontext()))
        (project / "ams000").mkdir()
        (project / tty.DICTIONARY).write_bytes(b"private dictionary")
        self.enterContext(patch.object(tty, "DICTIONARY_PIN", tty.digest(project / tty.DICTIONARY)))
        self.enterContext(patch.object(tty.cli, "verify_disk_again"))
        self.enterContext(patch.object(tty.cli, "confirmed", return_value=self.ev))
        self.enterContext(patch.object(tty, "FILES", tuple(tty.DESIGN.values())))
        self.enterContext(patch.object(tty, "design_processes", return_value=0))

        for mode in ("good", "changed", "cancel", "busy"):
            prepared = self.root / ("query-" + mode)
            self.prepared = prepared
            req = self.prepare()
            out = self.root / ("result-" + mode)

            def operator(prompt):
                self.assertIn(str(project), prompt)
                self.assertIn((prepared / "readback.mac").as_posix(), prompt)
                if mode == "cancel":
                    raise EOFError("closed")
                (prepared / "attributes.log").write_bytes(
                    sample_log("create").replace(TOKEN.encode(), req["token"].encode())
                )
                return ""

            def after(db):
                changed = mode == "changed" and db.name == "ams7997_0001"
                return dict(expng=3, sha256_except_expng=("4" if changed else "3") * 64)

            with (
                self.subTest(mode=mode),
                patch("builtins.input", side_effect=operator),
                patch.object(tty, "identity", side_effect=after),
                patch.object(tty, "design_processes", side_effect=[0, int(mode == "busy")]),
            ):
                self.assertEqual(
                    self.invoke(
                        "session",
                        "--prepared",
                        prepared,
                        "--out",
                        out,
                        "--source",
                        self.bundle,
                        "--bin",
                        self.bundle,
                        "--schema",
                        self.bundle,
                    ),
                    2,
                )
            if mode == "good":
                result = tty.cli.load(out / "result.json")
                self.assertEqual(result["pml"], "UNVERIFIED")
                self.assertEqual(result["comparison"], "MATCH")
                states = tty.cli.load(out / "states.json")
                self.assertEqual(states["after"]["7997"]["expng"], 3)
            else:
                self.assertFalse((out / "result.json").exists())
        self.launch.assert_not_called()

    @unittest.skipUnless(os.name == "nt", "The BAT driver is Windows-only")
    def test_sequence_reuses_dependencies_and_stops_at_first_difference(self):
        from argparse import Namespace

        files = self.bundle / "ams000"
        files.mkdir()
        original = files / "amscom"
        original.write_bytes(b"baseline")
        entry = self.bundle / "entry.bat"
        entry.touch()
        args = Namespace(
            source=self.bundle,
            bundle=self.bundle,
            install=self.bundle,
            bin=self.bundle,
            entry=entry,
            schema=self.bundle,
            out=self.root / "observations",
            allow_system_wer=True,
        )
        cases = {c: dict(token=f"{i:032x}", operation_id=c) for i, c in enumerate(tty.cli.ORDER)}
        host = {"blockers": {}}
        project = self.root / "private" / "AvevaMarineSample"
        (project / "ams000").mkdir(parents=True)
        com = project / tty.COMMUNICATION
        com.write_bytes(b"baseline")
        observed = []

        def step(arg, ev, pins, shared):
            self.assertEqual(shared, project)
            self.assertEqual(com.read_bytes(), b"baseline")
            self.assertFalse((project.parent / "custom_evars.bat").exists())
            for name in tty.DESIGN.values():
                self.assertFalse((project / name).exists())
                (project / name).write_bytes(bytes(2048))
            observed.append(arg.case)
            arg.out.mkdir()
            (project.parent / "custom_evars.bat").write_bytes(tty.CUSTOM_EVARS)
            com.write_bytes(b"login")
            tty.cli.save(
                arg.out / "states.json",
                dict(
                    dependencies={tty.COMMUNICATION: {"after": tty.digest(com)}},
                    after={n: tty.identity(project / v) for n, v in tty.DESIGN.items()},
                ),
            )
            tty.cli.save(arg.out / "host.json", host)
            changed = arg.case == "tail"
            tty.cli.save(
                arg.out / "result.json",
                dict(
                    case=arg.case,
                    status="COMPARED",
                    native_started=True,
                    operation_id=arg.case,
                    comparisons=[dict(matched=not changed)],
                    token=("b" if changed else "a") * 32,
                    comparison="DIFFERENT" if changed else "MATCH",
                ),
            )
            return int(changed)

        with (
            patch.object(tty, "inspect_host", return_value=host),
            patch.object(tty, "workspace", return_value=nullcontext(project)),
            patch.object(tty, "design_processes", return_value=0),
            patch.object(tty, "run_entry", side_effect=step),
            redirect_stdout(StringIO()),
        ):
            self.assertEqual(tty.run_sequence(args, cases, {tty.COMMUNICATION: tty.digest(original)}), 1)
        self.assertEqual(observed, ["create", "tail"])
        self.assertEqual(original.read_bytes(), b"baseline")
        summary = tty.cli.load(args.out / "summary.json")
        self.assertEqual(summary["comparison"], "DIFFERENT")
        self.assertEqual(summary["not_run"], list(tty.cli.ORDER[2:]))
        self.assertEqual((summary["fields"], summary["differences"]), (2, 1))
        self.assertFalse(summary["production_accepted"] or summary["g1_accepted"])
        self.launch.assert_not_called()

    def test_changed_program_or_different_operation_cannot_score(self):
        token = self.prepare()["token"].encode()
        log = self.root / "received.log"
        log.write_bytes(sample_log("create").replace(TOKEN.encode(), token))
        self.ev["operation_id"] = "other-save"
        self.assertEqual(self.compare(log), 2)
        self.ev["operation_id"] = "synthetic"
        with (self.prepared / "readback.mac").open("ab") as stream:
            stream.write(b"FINISH\n")
        self.assertEqual(self.compare(log), 2)
        self.assertFalse((self.root / "compared/result.json").exists())


if __name__ == "__main__":
    unittest.main()
