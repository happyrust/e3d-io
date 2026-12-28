"""Non-native guard tests for RC2 local diagnostic scripts."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import check_managed_drift as drift
import verify_managed_pml as verify
import check_pml_readback as cli


class DiagnosticIsolation(unittest.TestCase):
    def test_native_saves_are_confined_to_fixed_operations(self):
        for n in range(243, 249):
            commands = drift.x5_commands(n)
            self.assertEqual(commands.count("SAVEWORK"), 1)
            self.assertEqual(commands[-1], "Q SESSION")
            self.assertEqual(commands[-5], "SAVEWORK")
        with self.assertRaises(KeyError):
            drift.x5_commands(249)
        for i, z in enumerate(["3916.8", "3866.8", "3941.8", "3966.8"]):
            commands = drift.move_commands(i)
            self.assertEqual(commands.count("SAVEWORK"), 1)
            self.assertIn(f"TPOS E 3114.392535356683 S 13150.270902140908 D {z}", commands)
            self.assertEqual(commands.count("Q SESSION"), 2)

    def test_no_reset_of_non_private_database(self):
        with TemporaryDirectory() as tmp:
            data = Path(tmp) / "ams000/ams7999_0001"
            data.parent.mkdir()
            data.write_bytes(b"keep")
            with self.assertRaises(ValueError):
                drift.replace_private(data, data, "wrong", Path(tmp))
            self.assertEqual(data.read_bytes(), b"keep")

    def test_auditor_rejects_rewritten_totals(self):
        r = dict(
            scope="ENTRY_TTY_ONLY",
            cases=[dict(case="create")],
            not_run=list(cli.ORDER[1:]),
            fields=107,
            differences=1,
            comparison="DIFFERENT",
        )
        batch = dict(
            r, format="ams-entry-batch/1", cases=["create"], g1_accepted=False, production_accepted=False
        )
        verify.check_batch(batch, r)
        for k, value in [
            ("differences", 0),
            ("not_run", []),
            ("fields", 987),
            ("g1_accepted", True),
            ("comparison", "MATCH"),
            ("cases", ["tail"]),
        ]:
            with self.subTest(k=k), self.assertRaises(ValueError):
                verify.check_batch({**batch, k: value}, r)

    def test_auditor_rejects_unrelated_request_and_dependency(self):
        with TemporaryDirectory() as tmp:
            d = Path(tmp)
            cli.save(
                d / "connection.json", {"dependencies": {"files": {"ACP\\input": {"sha256": "pinned"}}}}
            )
            cli.save(d / "request.json", {"kind": "reconnect_nozzle"})
            cli.save(d / "operation.json", {"kind": "create_pipe"})
            for value in ("pinned", "unrelated"):
                with self.assertRaises(ValueError):
                    verify.validate_source(d, {"publication": "in-place"}, {"ACP/input": value})
            (d / "request.json").write_bytes((d / "operation.json").read_bytes())
            verify.validate_source(d, {"publication": "in-place"}, {"ACP/input": "pinned"})
            with self.assertRaises(ValueError):
                verify.validate_source(d, {"publication": "in-place"}, {"ACP/input": "unrelated"})
