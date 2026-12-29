"""Exercise observable TTY failures without launching Design or deleting real projects."""

from contextlib import nullcontext, redirect_stdout
from io import StringIO
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from argparse import Namespace

import check_full_mdb as full
import check_pml_tty as tty
from test_write_pml_readback import TOKEN, evidence, sample_log
from test_write_pml_tty import PROJECT, PROGRAM, RECEIPT, console


class Guards(unittest.TestCase):
    def test_volume_suffix_requires_a_whole_number_not_a_backup_date(self):
        import write_full_mdb as mdb

        row = dict(project="AMS", name="*MASTER/HVAC", dbno=7997, styp=1, file_number=7997)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            db = root / "AvevaMarineSample" / "ams000" / "ams7997_0001"
            db.parent.mkdir(parents=True)
            db.touch()
            db.with_suffix(".backup-20260727").touch()
            self.assertEqual(mdb.check_member_path(root, row, db), db)
            for suffix in ("0002", "0004", "00001", "10000", "0000"):
                other = db.with_name("ams7997_" + suffix)
                other.touch()
                with self.subTest(suffix=suffix), self.assertRaisesRegex(ValueError, "multi-extent"):
                    mdb.check_member_path(root, row, db)
                other.unlink()

    def test_snapshot_errors_are_not_idle(self):
        import ctypes
        from unittest.mock import Mock
        import check_write_readiness as ready

        api = Mock()
        api.CreateToolhelp32Snapshot.return_value = 4

        def first(handle, ptr):
            ptr._obj.exe = "DES.EXE"
            return True

        api.Process32FirstW.side_effect = first
        api.Process32NextW.return_value = False
        with (
            patch.object(ctypes, "WinDLL", return_value=api, create=True),
            patch.object(ctypes, "get_last_error", return_value=18, create=True) as error,
        ):
            self.assertEqual(ready.design_processes(), 1)
            self.assertFalse(ready.design_idle())
            error.return_value = 5
            self.assertIsNone(ready.design_processes())
            api.Process32FirstW.side_effect = None
            api.Process32FirstW.return_value = False
            self.assertIsNone(ready.design_processes())
            self.assertEqual(api.CloseHandle.call_count, 4)
            api.CreateToolhelp32Snapshot.return_value = ctypes.c_void_p(-1).value
            self.assertFalse(ready.design_idle())
            self.assertEqual(api.CloseHandle.call_count, 4)

    def test_never_clean_when_process_enumeration_failed(self):
        for count in (None, False, 1, -1, 0):
            with self.subTest(count=count), tempfile.TemporaryDirectory(prefix="e3dio-state-") as folder:
                with (
                    patch.object(tty, "design_processes", return_value=count),
                    patch.object(full.shutil, "rmtree") as rm,
                ):
                    if type(count) is int and count == 0:
                        full.safe_clear(Path(folder))
                        rm.assert_called_once()
                    else:
                        with self.assertRaises(ValueError):
                            full.safe_clear(Path(folder))
                        rm.assert_not_called()

    def test_consistent_but_wrong_database_labels(self):
        for case in tty.cli.ORDER:
            original = sample_log(case)
            for name in (b"MASTER/DESIN", b"MASTER/HVAC"):
                with self.subTest(case=case, db=name):
                    self.assertEqual(original.count(name), 2)
                    bad = original.replace(name, b"OTHER/WRONG")
                    with self.assertRaises(ValueError):
                        tty.cli.verify_log(evidence(case), bad, TOKEN)

    def test_copy_profiles_are_independent_and_match_each_preimage(self):
        import verify_managed_pml as managed
        from pml_managed import PROTOCOL

        main = {
            case: dict(
                protocol=PROTOCOL,
                publication="in-place",
                previous_hashes={"8000": str(i)},
                sessions={"8000": i},
                records={"name": case},
                token=f"main-{i}",
                operation_id=f"op-{i}",
            )
            for i, case in enumerate(tty.cli.ORDER)
        }
        copies = {
            case: dict(
                row, publication="copy", token="c-" + row["token"], operation_id="c-" + row["operation_id"]
            )
            for case, row in main.items()
        }
        pins = {"name": "fixture"}
        with patch.object(tty.cli, "disk_inputs", side_effect=lambda f, c: ({c: copies[c]}, pins)):
            self.assertEqual(managed.copy_inputs(Path("unused"), main), (copies, pins))
            original = copies["tail"]
            for key, value in (
                ("previous_hashes", {}),
                ("sessions", {}),
                ("records", {}),
                ("publication", "in-place"),
                ("token", main["head"]["token"]),
                ("operation_id", main["create"]["operation_id"]),
            ):
                copies["tail"] = dict(original, **{key: value})
                with self.subTest(key=key), self.assertRaises(ValueError):
                    managed.copy_inputs(Path("unused"), main)

    def test_batch_preflight_refusal_writes_summary_without_work(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            inputs = home / "in"
            inputs.mkdir()
            (inputs / "entry.bat").touch()
            args = Namespace(
                source=inputs,
                bin=inputs,
                schema=inputs,
                bundle=inputs,
                install=inputs,
                entry=inputs / "entry.bat",
                out=home / "out",
                allow_system_wer=False,
            )
            with (
                patch.object(tty, "inspect_host", return_value={"blockers": {"processes": "unknown"}}),
                patch.object(tty, "workspace") as copy,
                redirect_stdout(StringIO()),
            ):
                self.assertEqual(
                    tty.run_sequence(args, dict.fromkeys(tty.cli.ORDER, {"token": TOKEN}), {}), 2
                )
                copy.assert_not_called()
            result = tty.cli.load(args.out / "summary.json")
            self.assertEqual(
                (result["fields"], result["cases"], result["not_run"]), (0, [], list(tty.cli.ORDER))
            )
            self.assertIsNone(result["blocked_case"])
            self.assertEqual(result["comparison"], "BLOCKED")

    def test_wrong_file_or_project_is_not_the_declared_route(self):
        from pml_route import check_binding

        rows = [
            dict(dbno=n, file_number=n, project="AMS", styp=1, name="*MASTER/" + kind)
            for n, kind in ((8000, "DESIN"), (7997, "HVAC"))
        ]
        check_binding(rows)
        for field, value in (
            ("dbno", 8001),
            ("file_number", 8001),
            ("project", "APS"),
            ("styp", 2),
            ("name", "*MASTER/HVAC"),
        ):
            with self.assertRaises(ValueError):
                check_binding([{**rows[0], field: value}, rows[1]])
        with self.assertRaises(ValueError):
            check_binding(rows + rows[:1])

    def test_blocked_copy_does_not_hide_completed_in_place_batch(self):
        import run_managed_pml as runner

        with tempfile.TemporaryDirectory() as name:
            out = Path(name).resolve()
            args = Namespace(active_case=None, active_mode="copy", stage="readback")
            for mode in ("tty", "copy-tty"):
                (out / mode).mkdir()
            tty.cli.save(out / "tty/summary.json", dict(comparison="MATCH", fields=987))
            tty.cli.save(
                out / "copy-tty/summary.json",
                dict(
                    comparison="BLOCKED",
                    blocked_case="tail",
                    cases=["create"],
                    not_run=list(tty.cli.ORDER[2:]),
                ),
            )
            runner.blocked_summary(args, out, tty.cli.ORDER, "busy")
            report = tty.cli.load(out / "summary.json")
            self.assertEqual(report["batches"]["in-place"]["fields"], 987)
            self.assertEqual(report["blocked_case"], "tail")
            self.assertEqual(len(report["batches"]["copy"]["not_run"]), 7)
            self.assertFalse(report["replay_allowed"])

    def test_aps_transcript_is_not_ams_or_a_controlled_run(self):
        project = PROJECT.with_name("AvevaPlantSample")
        transcript = [
            s.replace("AvevaMarineSample", "AvevaPlantSample")
            .replace("project=AMS", "project=APS")
            .replace("mdb=/ALL", "mdb=/E3DIO")
            for s in RECEIPT
        ]
        raw = console(transcript)
        tty.driver_receipt(raw, 0, project, PROGRAM, project_code="APS", mdb="/E3DIO")
        for kw in ({}, dict(mdb="/E3DIO"), dict(project_code="APS")):
            with self.assertRaises(ValueError):
                tty.driver_receipt(raw, 0, project, PROGRAM, **kw)

    def test_only_validate_complete_transcript_before_redacting(self):
        lines = [s.replace("mdb=/ALL", "mdb=/E3DIO") for s in RECEIPT]
        stdout = console([*lines, "private data not part of receipt"])
        saved = tty.driver_receipt(stdout, 0, PROJECT, PROGRAM, mdb="/E3DIO")
        self.assertEqual(len(saved["lines"]), 6)
        self.assertNotIn("private", str(saved))
        for extra in ("  detached pid=14 exit=1", "=== E3D  TTY EXIT CODE: 1 ==="):
            with self.assertRaises(ValueError):
                tty.driver_receipt(console([*lines, extra]), 0, PROJECT, PROGRAM, mdb="/E3DIO")

    def test_batch_accounts_for_second_step_blocked_and_unrun_tail(self):
        with tempfile.TemporaryDirectory() as name:
            home = Path(name)
            src = home / "source"
            src.mkdir()
            (src / "entry.bat").touch()
            args = Namespace(
                source=src,
                bin=src,
                schema=src,
                bundle=src,
                install=src,
                entry=src / "entry.bat",
                out=home / "out",
                allow_system_wer=False,
            )
            cases = {c: dict(token=f"{i:032x}", operation_id=c) for i, c in enumerate(tty.cli.ORDER)}
            host = {"blockers": {}}

            def step(a, ev, pins, shared):
                a.out.mkdir()
                tty.cli.save(a.out / "host.json", host)
                if a.case == "create":
                    tty.cli.save(
                        a.out / "result.json",
                        dict(
                            case=a.case,
                            operation_id=a.case,
                            native_started=True,
                            status="COMPARED",
                            comparison="MATCH",
                            token="d" * 32,
                            comparisons=[dict(matched=True)] * 107,
                        ),
                    )
                    return 0
                self.assertEqual(a.case, "tail")
                tty.cli.save(
                    a.out / "result.json",
                    dict(case=a.case, status="BLOCKED", reason="busy", pml="NOT_RUN", native_started=False),
                )
                return 2

            with (
                patch.object(tty, "inspect_host", return_value=host),
                patch.object(tty, "workspace", return_value=nullcontext(home / "project")),
                patch.object(tty, "run_entry", side_effect=step),
                patch.object(tty, "reset_query_copy"),
                redirect_stdout(StringIO()),
            ):
                self.assertEqual(tty.run_sequence(args, cases, {}), 2)
            report = tty.cli.load(args.out / "summary.json")
            self.assertEqual(report["comparison"], "BLOCKED")
            self.assertEqual(report["blocked_case"], "tail")
            self.assertEqual(report["cases"], ["create"])
            self.assertEqual(report["not_run"], list(tty.cli.ORDER[2:]))
            self.assertEqual(report["fields"], 107)
            self.assertIn("busy", report["reason"])


class Snapshot(unittest.TestCase):
    def test_property_is_not_padd_and_only_known_unavailable_status_is_separate(self):
        rows = [
            "CMPWORLD /WEIGHT-CMPW",
            "Ref =15200/2",
            "Name /WEIGHT-CMPW",
            "Db MASTER/PROP, number 7008",
            "",
            "Last saved session number 2",
            "Session 2:",
            " Date: 12:00 28 Dec 2026 User: e3dio Description: Current model rebuilt by e3d-io",
        ]
        hidden = ["PADD-ERROR (2,107)   Undefined reference =15934/3 (DB number 7742)"] * 3
        draw = ["Ref =15934/3", "Name /TT/Update_Project_Libraries", "Dbname MPROJECT/APPUPDPADD"]
        self.assertEqual(full.check_dependencies(rows + draw)["PADD"], "MATCH")
        self.assertEqual(full.check_dependencies(rows + hidden)["PADD"], "NOT_VISIBLE_IN_DESIGN")
        for bad in [
            rows + draw[:2],
            rows + hidden[:1] + draw[1:],
            rows + draw[:2] + ["Dbname OTHER"],
            rows[:3] + ["Db OTHER, number 7008"] + rows[4:] + draw,
        ]:
            with self.assertRaises(ValueError):
                full.check_dependencies(bad)

    def test_claim_stage_must_preserve_predecessor_and_end_unowned(self):
        from check_claim_lifecycle import validate, STEPS
        from copy import deepcopy

        rows = {}
        for i, phase in enumerate((*STEPS, "reopened")):
            rows[phase] = {}
            for db in ("7997", "8000"):
                acquired = i == 1 and db == "7997"
                rows[phase][db] = dict(
                    sesno=2 + int(i >= 2),
                    page=20 if i >= 2 else 10,
                    previous_page=10,
                    end_page=10 + int(acquired) if i < 2 else 20 + int(i > 2),
                    claim=dict(owner=4 if acquired or i == 2 else 0, session=3 if i >= 2 else 1),
                )
        validate(rows)
        for phase, key in [("claimed", "end_page"), ("released", "previous_page"), ("reopened", "page")]:
            bad = deepcopy(rows)
            bad[phase]["7997"][key] = 0
            with self.assertRaises(ValueError):
                validate(bad)
        rows["reopened"]["7997"]["claim"]["owner"] = 4
        with self.assertRaises(ValueError):
            validate(rows)

    def test_claim_capture_is_fixed_and_reopen_is_read_only(self):
        import check_claim_lifecycle as claims

        write = claims.program(Path("D:/probe"), TOKEN)
        self.assertEqual(write.count(b"SAVEWORK"), 1)
        self.assertLess(write.index(b"CLAIM CE"), write.index(b"SAVEWORK"))
        self.assertLess(write.index(b"SAVEWORK"), write.index(b"UNCLAIM ALL"))
        reopen = claims.program(Path("D:/probe"), TOKEN, True)
        for forbidden in (b"SAVEWORK", b"CLAIM CE", b"UNCLAIM"):
            self.assertNotIn(forbidden, reopen)
        self.assertIn(b"CHECK CE", reopen)

    def test_dynamic_flat_members_and_order_not_sample_counts(self):
        import write_full_mdb as model
        from test_write_full_mdb import example

        b = example()
        b.update(project="APS", bound=2, design_databases=1, sites=[])
        b["declaration"].update(curd_entries=2, decoded=2)
        b["resolver"]["pins"] = 2
        b["databases"] = [
            dict(b["databases"][50], project="ACP", file_number=2),
            dict(b["databases"][1], project="APS", file_number=31),
        ]
        actual = model.members(b, project="APS", fixed=False)
        self.assertEqual([x["dbno"] for x in actual], [51, 2])
        self.assertEqual([x["file_number"] for x in actual], [2, 31])
        for key, value in (("header_dbno", 5), ("file_number", 0), ("styp", 17), ("dbno", True)):
            first = b["databases"][0]
            b["databases"][0] = dict(first, **{key: value})
            with self.assertRaises(ValueError):
                model.members(b, project="APS", fixed=False)
            b["databases"][0] = first

    def test_dynamic_deferred_order_and_unbound_rejection(self):
        import write_full_mdb as model

        row = dict(
            dbno=7121, name="*MASTER/TEST", project="ACP", file_number=3, styp=1, declared_project="ACP"
        )
        self.assertEqual(model.member_key(row), ("ACP", 3))
        for k, v in (("dbno", -1), ("file_number", False), ("project", "X/Y"), ("styp", 17)):
            with self.assertRaises(ValueError):
                model.member_key({**row, k: v})


if __name__ == "__main__":
    unittest.main()
