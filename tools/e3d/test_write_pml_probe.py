"""Four-file PML admission: filesystem and reader tests never start a TTY."""

import argparse
from contextlib import ExitStack
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import check_pml_readback as cli
import pml_probe as probe
import pml_snapshot as snapshot
from pml_return import SAMPLE_FILES


def fixture(parent):
    project = parent / "AvevaMarineSample"
    (project / "ams000").mkdir(parents=True)
    for name in SAMPLE_FILES:
        data = bytes(2048) if "7999" in name else name.encode()
        (project / name).write_bytes(data)
    pins = {n: cli.digest(project / n) for n in SAMPLE_FILES}
    return project, pins


class Probe(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.source, self.pins = fixture(self.base)
        ev = patch.object(snapshot, "EVARS", self.pins[snapshot.EVAR])
        ev.start()
        self.addCleanup(ev.stop)
        self.element = dict(
            noun_name="PIPE",
            selected_session_number=242,
            refno=dict(display="24383/66458"),
            attributes=[dict(name="NAME", value="/1WCC1135")],
        )

    def test_no_source_copy_beyond_four_independent_inputs(self):
        (self.source / "ams000" / "ams8000_0001").write_text("not for the probe")
        with snapshot.workspace(self.source, self.pins, probe_only=True) as project:
            probe.probe_files(project, self.pins)
            self.assertEqual(len(SAMPLE_FILES), 4)
            self.assertEqual(set(SAMPLE_FILES), set(snapshot.PROBE_FILES))
            for name in SAMPLE_FILES:
                self.assertFalse((project / name).samefile(self.source / name))
            self.assertFalse((project / "ams000/ams8000_0001").exists())
        self.assertFalse(project.parent.exists())

    def test_pending_recovery_blocked_before_copy(self):
        (self.source / "ams000/.ams7999_0001.e3dio-pending").touch()
        with self.assertRaisesRegex(ValueError, "pending"):
            with snapshot.workspace(self.source, self.pins, probe_only=True):
                self.fail("should not be copied")

    def test_changed_source_even_after_exception(self):
        with self.assertRaisesRegex(ValueError, "source changed"):
            with snapshot.workspace(self.source, self.pins, probe_only=True) as project:
                (self.source / "ams000/amscom").write_bytes(b"changed")
                raise RuntimeError("interrupted")
        self.assertFalse(project.parent.exists())

    def test_wrong_pin_or_missing_input(self):
        with self.assertRaisesRegex(ValueError, "wrong baseline"):
            with snapshot.workspace(self.source, {**self.pins, "ams000/amscom": "0" * 64}, probe_only=True):
                self.fail("wrong source")
        (self.source / "ams000/amssys").unlink()
        with self.assertRaises(OSError):
            with snapshot.workspace(self.source, self.pins, probe_only=True):
                self.fail("incomplete source")

    def test_refuse_modified_or_unplanned_file_in_private_source(self):
        with snapshot.workspace(self.source, self.pins, probe_only=True) as project:
            (project / "ams000/amscom").write_bytes(b"wrong")
            with self.assertRaisesRegex(ValueError, "changed preflight"):
                probe.probe_files(project, self.pins)
            (project / "ams000/unexpected").touch()
            with self.assertRaisesRegex(ValueError, "unexpected"):
                probe.probe_files(project, self.pins)

    def test_real_element_contract(self):
        probe.check_element(self.element)
        for key, value in [
            ("noun_name", "BRAN"),
            ("selected_session_number", 241),
            ("refno", dict(display="24383/66459")),
            ("attributes", []),
            ("attributes", [dict(name="NAME", value="/OTHER")]),
            ("attributes", self.element["attributes"] * 2),
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                probe.check_element({**self.element, key: value})

    def test_admission_is_explicit_and_mutually_exclusive(self):
        self.assertEqual(probe.preflight_choice(False, None, None), "missing")
        self.assertEqual(probe.preflight_choice(False, "p", "q"), "supplied")
        self.assertEqual(probe.preflight_choice(True, None, None, True), "auto")
        for args in [
            (True, None, None, False),
            (False, "p", None, False),
            (False, None, "q", False),
            (True, "p", "q", True),
            (True, "p", None, True),
            (False, None, None, True),
        ]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                probe.preflight_choice(*args)

    def test_copy_refuses_mutation_and_counter_rollback(self):
        with snapshot.workspace(self.source, self.pins, probe_only=True) as project:
            db = project / "ams000/ams7999_0001"
            original = self.source / "ams000/ams7999_0001"
            data = bytearray(db.read_bytes())
            data[383] = 2
            db.write_bytes(data)
            self.assertEqual(probe.check_copy(self.source, project, self.pins)["after"]["expng"], 2)
            with self.assertRaisesRegex(ValueError, "changed the 7999"):
                probe.check_copy(project, self.source, self.pins)
            data[385] = 1
            db.write_bytes(data)
            with self.assertRaisesRegex(ValueError, "changed the 7999"):
                probe.check_copy(self.source, project, self.pins)
            db.write_bytes(original.read_bytes())
            (project / "ams000/amssys").write_bytes(b"modified")
            with self.assertRaisesRegex(ValueError, "changed TTY input"):
                probe.check_copy(self.source, project, self.pins)

    def test_reader_must_be_pinned_before_execution(self):
        reader = self.base / "e3d-descriptor.exe"
        reader.write_bytes(b"not a real program")
        with patch.object(probe.subprocess, "run") as command:
            with self.assertRaisesRegex(ValueError, "recorded descriptor"):
                probe.inspect_probe(self.source, self.base, self.base, "0" * 64, self.pins)
            command.assert_not_called()

    def test_preflight_failure_stops_before_any_business_open(self):
        args = argparse.Namespace(
            command="capture",
            auto_preflight=True,
            isolated_crash_reporting=True,
            case="create",
            preflight=None,
            preflight_project=None,
            source=self.source,
            bin=self.base,
            schema=self.base,
            bundle=self.base / "bundle",
            runner=self.base / "test.cmd",
            install=self.base / "install",
            out=self.base / "out",
        )
        args.bundle.mkdir()
        args.install.mkdir()
        args.runner.write_text("not a real launcher")
        for leaf in ("e3d-write.exe", "e3d-descriptor.exe", "pml_points.exe"):
            (self.base / leaf).write_text(leaf)
        for leaf in ("des.exe", "core.dll", "Core3D.dll"):
            (args.install / leaf).write_text(leaf)
        ev = {
            "reader_sha256": cli.digest(self.base / "e3d-descriptor.exe"),
            "points_sha256": cli.digest(self.base / "pml_points.exe"),
        }
        runtime = {leaf: cli.digest(args.install / leaf) for leaf in ("des.exe", "core.dll", "Core3D.dll")}
        with ExitStack() as tests:
            tests.enter_context(patch.dict(os.environ, {"E3DIO_G1_RUNNER_SHA256": cli.digest(args.runner)}))
            for name, result in [
                ("disk_inputs", ({"create": ev}, self.pins)),
                ("fresh", args.out),
                ("windows_state", (0, self.base, self.base)),
                ("check_windows", {}),
                ("inventory", self.pins),
            ]:
                tests.enter_context(patch.object(cli, name, return_value=result))
            tests.enter_context(patch.object(cli, "RUNTIMES", {"primary": runtime}))
            tests.enter_context(patch.object(cli, "guarded_probe", side_effect=ValueError("preflight refused")))
            launch = tests.enter_context(patch.object(cli, "capture"))
            workspace = tests.enter_context(patch.object(cli, "workspace"))
            exec_call = tests.enter_context(patch.object(subprocess, "run"))
            if os.name == "nt":
                with self.assertRaisesRegex(ValueError, "preflight refused"):
                    cli.batch(args)
            else:
                with self.assertRaisesRegex(ValueError, "Windows"):
                    cli.batch(args)
            launch.assert_not_called()
            workspace.assert_not_called()
            exec_call.assert_not_called()
            self.assertFalse((args.out / "return.zip").exists())

    @unittest.skipUnless(os.name == "nt", "The native wrapper requires Windows paths")
    def test_guarded_probe_is_private_and_failure_does_not_export_the_project(self):
        args = argparse.Namespace(
            source=self.source,
            bin=self.base,
            schema=self.base,
            install=self.base,
            runner=self.base / "reviewed.cmd",
        )
        out = self.base / "diagnostics"
        out.mkdir()
        runtime = {"core.dll": "a" * 64}
        host = {"runtime_files": runtime}
        script = probe.HERE / "test_x5_runtime.ps1"

        def stop(command, **options):
            self.assertEqual(command[command.index("-File") + 1], str(script))
            self.assertIn("-IsolatedCrashReporting", command)
            private = Path(command[command.index("-Project") + 1])
            destination = Path(command[command.index("-Scratch") + 1])
            self.assertEqual(private.parent, options["cwd"])
            self.assertEqual(destination, private.parent / "tty")
            self.assertNotEqual(private, self.source)
            self.assertFalse(destination.exists())
            probe.probe_files(private, self.pins)
            destination.mkdir()
            (destination / "read.log").write_bytes(b"deliberately incomplete test")
            (destination / "not-evidence").write_bytes(b"private")
            return subprocess.CompletedProcess(command, 2)

        with ExitStack() as mocks:
            mocks.enter_context(patch.object(snapshot, "design_processes", return_value=0))
            mocks.enter_context(patch.object(probe, "launch_check", return_value=host))
            mocks.enter_context(patch.object(probe, "inspect_probe", return_value={"pml": "NOT_RUN"}))
            mocks.enter_context(patch.object(probe.shutil, "which", return_value=str(self.base / "shell.exe")))
            command = mocks.enter_context(patch.object(probe.subprocess, "run", side_effect=stop))
            with self.assertRaisesRegex(ValueError, "no business capture"):
                with ExitStack() as stack:
                    probe.guarded_probe(stack, args, self.pins, "b" * 64, runtime, "c" * 64, out)
            self.assertEqual(command.call_count, 1)
            dest = Path(command.call_args.kwargs["cwd"])
            self.assertFalse(dest.exists())
            self.assertEqual(
                {p.name for p in out.iterdir()}, {"probe.json", "preflight-console.log", "failed-read.log"}
            )
            self.assertEqual((out / "failed-read.log").read_bytes(), b"deliberately incomplete test")

    def test_empty_or_extra_arguments_must_fail_before_native_setup(self):
        for args in [
            dict(auto_preflight=True, isolated_crash_reporting=False, preflight=None, preflight_project=None),
            dict(
                auto_preflight=True,
                isolated_crash_reporting=True,
                preflight=self.base,
                preflight_project=self.base,
            ),
            dict(
                auto_preflight=False,
                isolated_crash_reporting=False,
                preflight=self.base,
                preflight_project=None,
            ),
        ]:
            with self.subTest(args=args), patch.object(cli, "windows_state") as check:
                with self.assertRaises(ValueError):
                    cli.batch(argparse.Namespace(command="capture", **args))
                check.assert_not_called()
