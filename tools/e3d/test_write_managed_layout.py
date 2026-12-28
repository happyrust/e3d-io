"""Finite local contract checks; no live Design or installed database is needed here."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import zipfile

import check_managed_drift as drift
import managed_cache_trials as trials
import managed_layout as layout
import managed_reopen as reopen
import verify_managed_drift as verify
from write_session_pages import PAGE


class Layout(unittest.TestCase):
    def test_predecessor_does_not_move_when_native_login_appends_claim(self):
        a = dict(
            page=20,
            previous_page=12,
            previous_end_page=15,
            end_page=23,
            sesno=67,
            order=["CLAIM"] * 3 + ["DATA", "INDEX", "CLAIM", "SPAMAP", "SESSION"] + ["CLAIM"] * 3,
        )
        b = dict(
            page=17,
            previous_page=12,
            previous_end_page=12,
            end_page=17,
            sesno=67,
            order=["DATA", "INDEX", "CLAIM", "SPAMAP", "SESSION"],
        )
        result = layout.divergence(a, b)
        self.assertEqual(result["page_delta"], 3)
        self.assertEqual(result["previous_delta"], 0)
        self.assertEqual(result["previous_tail_delta"], 3)
        self.assertEqual(result["appended_delta"], 0)
        self.assertEqual(result["current_tail_delta"], 3)
        self.assertEqual(result["first_type_change"][0], dict(page=13, stage="previous_tail", kind="CLAIM"))
        with self.assertRaises(ValueError):
            layout.divergence(a, dict(b, sesno=68))

    def test_different_index_sizes_can_cancel_a_claim_tail(self):
        a = dict(
            page=18,
            previous_page=12,
            previous_end_page=14,
            end_page=18,
            sesno=67,
            order=["CLAIM", "CLAIM", "DATA", "INDEX", "SPAMAP", "SESSION"],
        )
        b = dict(
            page=18,
            previous_page=12,
            previous_end_page=12,
            end_page=18,
            sesno=67,
            order=["DATA", "INDEX", "SPAMAP", "SPAMAP", "SPAMAP", "SESSION"],
        )
        r = layout.divergence(a, b)
        self.assertEqual((r["page_delta"], r["previous_tail_delta"], r["appended_delta"]), (0, 2, -2))

    def test_delta_rebuild_covers_overwrites_append_and_zero_pages(self):
        before = bytes(4 * PAGE)
        after = bytearray(before + bytes(2 * PAGE))
        after[3] = 80
        after[2 * PAGE] = 12
        with TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve()
            report = layout.capture_series(folder, before, after)
            self.assertEqual(report["changed"], [0, 2, 4, 5])
            self.assertEqual(layout.restore_delta(folder, "controls.zip", before, report), after)
            for key, value in (
                ("size", -1),
                ("changed", [0, 2, 5]),
                ("changed", [0, 0, 2, 4, 5]),
                ("changed", [False, 2, 4, 5]),
                ("changed", [0, 2, 4, 6]),
                ("sha256", "0" * 64),
            ):
                with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                    layout.restore_delta(folder, "controls.zip", before, dict(report, **{key: value}))
            with self.assertRaises(ValueError):
                layout.restore_delta(folder, "controls.zip", bytes([1]) * len(before), report)
            with zipfile.ZipFile(folder / "controls.zip", "w", compression=zipfile.ZIP_DEFLATED) as f:
                for i in report["changed"]:
                    f.writestr(f"{i}.page", after[i * PAGE : (i + 1) * PAGE] if i else bytes(10))
            report["delta_sha256"] = layout.sha((folder / "controls.zip").read_bytes())
            with self.assertRaises(ValueError):
                layout.restore_delta(folder, "controls.zip", before, report)

    def test_reject_aliases_and_incomplete_pages(self):
        for before, after in (
            (bytes(PAGE), bytes(PAGE)),
            (bytes(PAGE), bytes(1)),
            (bytes(PAGE * 2), bytes(PAGE)),
        ):
            with self.assertRaises(ValueError):
                layout.changed(before, after)

    def test_seed_order_input_and_modes(self):
        rows = [{"cache": [9, 1]}, {"cache": [4, 1]}, {"cache": [1, 1]}]
        self.assertEqual(verify.seed_names(rows), {"other": 1, "one": 3})
        data = dict(format="ams-diagnostic/2", mode="all", trials=3, geometry="both", x5=dict(create=rows))
        locations = list(verify.locations(data))
        self.assertEqual(len(locations), 31)
        self.assertEqual(len(set((name, db) for name, db, *_ in locations)), 31)
        self.assertEqual(len([place for place in locations if place[-1] == "aligned"]), 10)
        self.assertEqual(len([place for place in locations if place[-1] == "original"]), 10)
        self.assertEqual(len(list(verify.locations(dict(data, mode="move")))), 8)
        for val in ("fake", True):
            with self.assertRaises(ValueError):
                list(verify.locations(dict(data, geometry=val)))
        with self.assertRaises(ValueError):
            list(verify.locations(dict(data, trials=True)))


class Observation(unittest.TestCase):
    def test_mode_keeps_original_and_restores_tail(self):
        original = drift.x5_commands(246)
        aligned = drift.x5_commands(246, True)
        self.assertNotIn("TDIR S", original)
        self.assertLess(aligned.index("TDIR S"), aligned.index("NEW ELBO /V2-VERIFY-ELBO"))
        undo = drift.x5_commands(247, True)
        self.assertLess(undo.index("DELETE ELBO"), undo.index("TDIR W"))
        for n in (243, 244, 245, 248):
            self.assertEqual(drift.x5_commands(n), drift.x5_commands(n, True))

    def test_readback_never_saves(self):
        for n in (*range(243, 249), *range(1216, 1220)):
            body = reopen.read_program(Path("D:/query"), "a" * 32, n)
            self.assertNotIn(b"SAVEWORK", body.upper())
            self.assertIn(b"CHECK CE", body)
            self.assertEqual(body.count(b"Q SESSION"), 1 if n < 1000 else 2)
        with self.assertRaises(ValueError):
            reopen.read_program(Path("D:/query"), "a" * 32, 249)
        with self.assertRaises(ValueError):
            reopen.read_program(Path("D:/query"), "a\nSAVEWORK", 246)
        self.assertEqual(trials.program(Path("D:/query"), "a" * 32).count(b"SAVEWORK"), 7)

    def test_close_only_allows_counter_increment(self):
        state = {"db": dict(expng=100, sha256_except_expng="1" * 64)}
        reopen.check_read(state, {"db": dict(state["db"], expng=102)})
        for entry in (
            dict(expng=99),
            dict(expng=False),
            dict(expng=2**32),
            dict(sha256_except_expng="2" * 64),
        ):
            with self.assertRaises(ValueError):
                reopen.check_read(state, {"db": dict(state["db"], **entry)})

    def test_three_views_must_all_match(self):
        expected = {"f": dict(POS=[0.0, 0.0, 0.0])}
        changed = {"f": dict(POS=[0.0, 1.0, 0.0])}
        for a, b in ((expected, changed), (changed, expected), (changed, changed)):
            self.assertFalse(reopen.compare_three(expected, a, b)[0]["matched"])
        self.assertTrue(reopen.compare_three(expected, expected, expected)[0]["matched"])

    @staticmethod
    def log():
        return "\n".join(
            [
                "READ-BEGIN " + "a" * 32,
                "Number ProjAMS",
                "Name AMS",
                "Description Marine",
                "Message AMS",
                "ID ProjAMS",
                "MDB: /ALL",
                "BRANCH " + reopen.NAME,
                "Ref =" + reopen.X5,
                "Db MASTER/DESIGN, number 7999",
                "Last saved session number 245",
                "Session 245:",
                "Date: 11:04 28 Dec 2026 User: check Description: test",
                "Name " + reopen.NAME,
                "Description V2-EQUAL-INPUT",
                "Hposition E 10000mm N 9341.29mm D 4004.8mm",
                "Tposition E 13000mm N 9341.29mm D 4004.8mm",
                "Hdirection E",
                "Tdirection W",
                "Hbore 65mm",
                "Tbore 65mm",
                "Hconnect FBD",
                "Tconnect FBD",
                "Href Nulref",
                "Tref Nulref",
                "Hstube /UAC1/CPP00124:P,65",
                "Members unset",
                "CE-BEGIN",
                "BRANCH " + reopen.NAME,
                "A 10 HEAD REFERENCE NOT SET",
                "B 10 TAIL REFERENCE NOT SET",
                "C540 THIS BRANCH HAS NO COMPONENTS",
                "END",
                "CE-END",
                "READ-END " + "a" * 32,
            ]
        ).encode()

    def test_wrong_session_marker_and_duplicate_field_are_rejected(self):
        log = self.log()
        detail = dict(date="2026-12-28T11:04:05", user="check", comment="test")
        observed, errors = reopen.parse_x5(log, "a" * 32, 245, detail)
        self.assertEqual(errors, [])
        self.assertEqual(observed, reopen.expected_x5(245, False))
        for source, target in [
            (b"Session 245", b"Session 244"),
            (b"User: check", b"User: other"),
            (b"READ-END", b"READ-STOP"),
            (b"Href", b"Tref"),
            (b"Members unset", b"Members"),
            (b"CE-END", b"CE-BEGIN"),
            (b"BRANCH", b"PIPE"),
            (b"245", b"247"),
        ]:
            with self.subTest(value=source), self.assertRaises(ValueError):
                reopen.parse_x5(log.replace(source, target), "a" * 32, 245, detail)
        wrong = log.replace(b"13000mm", b"13001mm")
        result = reopen.x5_result(245, False, wrong, "a" * 32, detail, observed, dict(keys=[]))
        self.assertFalse(result["engineering"])
        self.assertFalse(result["matched"])
        extra = log.replace(b"C540 ", b"E710 BAD LEAVE GEOMETRY\nC540 ")
        result = reopen.x5_result(245, False, extra, "a" * 32, detail, observed, dict(keys=[]))
        self.assertFalse(result["engineering"])
        self.assertTrue(result["matched"])

    def test_layout_required_for_trial_inputs(self):
        self.assertEqual(len(trials.ACTIONS), 7)
        self.assertEqual(
            [edit for _, edit in trials.ACTIONS], [None, 12000, "W", 13000, 12000, 13000, 13000]
        )
        with self.assertRaises(ValueError):
            trials.inspect(b"CONTROL-BEGIN broken", "f" * 32, bytes(4096))

    def test_readback_cannot_be_accepted_for_the_wrong_geometry_mode(self):
        normal = reopen.expected_x5(246, False)
        turn = reopen.expected_x5(246, True)
        self.assertEqual(normal[reopen.X5]["TDIR"], [-1, 0, 0])
        self.assertEqual(turn[reopen.X5]["TDIR"], [0, -1, 0])
        self.assertEqual(reopen.expected_x5(247, True), reopen.expected_x5(247, False))
        errors = [i["field"] for i in reopen.compare_three(normal, turn, turn) if not i["matched"]]
        self.assertEqual(errors, ["TPOS", "TDIR"])

    def test_early_abort_with_a_missing_design_log(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve()
            with self.assertRaises(ValueError):
                verify.check_driver(folder, dict(token="a" * 32), {"a" * 32})
            with self.assertRaises(ValueError):
                verify.check_driver(folder, dict(token="a/../x"), set())

    def test_control_delta_rejects_a_missing_zero_append(self):
        before = bytes(PAGE * 2)
        after = before + bytes(PAGE)
        with TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve()
            report = layout.capture_series(folder, before, after)
            with self.assertRaises(ValueError):
                layout.restore_delta(folder, "controls.zip", before, dict(report, changed=[]))
            with self.assertRaises(ValueError):
                layout.reconstruct(folder, "../a", 7999, 243, before, report)

    def test_no_boolean_count(self):
        with self.assertRaises(ValueError):
            verify.same({"fields": True}, {"fields": 1}, "boolean count")


if __name__ == "__main__":
    unittest.main()
