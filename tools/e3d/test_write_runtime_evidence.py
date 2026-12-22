"""Exercise the same raw launcher records as test_write_runtime_evidence.ps1."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from verify_equipment_move_evidence import runtime as move_runtime
from verify_x5_sessions import check_runtime as x5_runtime
from write_g1_policy import check_runtime as g1_runtime


class RuntimeEvidence(unittest.TestCase):
    def test_common_runtime_cases(self):
        controls = json.loads(Path(__file__).with_name("write_runtime_cases.json").read_text(encoding="utf8"))
        core, core3d = controls["core"], controls["core3d"]
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp).resolve()
            trace, pid = folder / "runtime.jsonl", folder / "runner.pid"
            (folder / "attributes.log").write_bytes(b"")
            (folder / "run.mac").write_bytes(b"test")
            for name, case in controls["cases"].items():
                raw = controls["source"]
                if "replace" in case:
                    before, after = case["replace"]
                    self.assertEqual(raw.count(before), 1, name)
                    raw = raw.replace(before, after)
                trace.write_bytes(raw.encode("utf16" if case.get("utf16") == "trace" else "utf8"))
                pid.write_bytes(case.get("pid", "321").encode("utf16" if case.get("utf16") == "pid" else "utf8"))
                (folder / "tty.pid").write_bytes(pid.read_bytes())
                row = {"runtime_sha256": hashlib.sha256(trace.read_bytes()).hexdigest().upper(),
                       "pid_sha256": hashlib.sha256(pid.read_bytes()).hexdigest().upper()}
                checks = [
                    (g1_runtime, (trace, pid, {"core": core, "core3d": core3d}), (321, "run.mac")),
                    (x5_runtime, (folder, row, {"core.dll": core, "core3d.dll": core3d}), 321),
                    (move_runtime, (folder, {4: core, 5: core3d}, set()), []),
                ]
                for check, args, expected in checks:
                    with self.subTest(case=name, entry=check.__module__):
                        if case["ok"]:
                            self.assertEqual(check(*args), expected)
                        else:
                            with self.assertRaises(ValueError):
                                check(*args)

    def test_pid_recycling_requires_a_different_macro_in_move(self):
        controls = json.loads(Path(__file__).with_name("write_runtime_cases.json").read_text(encoding="utf8"))
        pins = {4: controls["core"], 5: controls["core3d"]}
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp).resolve()
            (folder / "runtime.jsonl").write_bytes(controls["source"].encode())
            (folder / "tty.pid").write_bytes(b"321")
            (folder / "attributes.log").write_bytes(b"")
            macro = folder / "run.mac"
            seen = set()
            macro.write_bytes(b"first")
            move_runtime(folder, pins, seen)
            with self.assertRaisesRegex(ValueError, "duplicate capture process"):
                move_runtime(folder, pins, seen)
            macro.write_bytes(b"second")
            move_runtime(folder, pins, seen)
            self.assertEqual(len(seen), 2)
