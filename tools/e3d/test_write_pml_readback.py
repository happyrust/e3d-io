"""Offline regressions only: constructed TTY lines can never certify a native run."""

import copy
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

import check_pml_readback as check
import pml_route as route
from compare_equipment import BRANCH, OWNERS, PIPE, position
from write_evidence import load
from write_runtime_evidence import check_launch

TOKEN = "a" * 32
SESSIONS = {"8000": 1215, "7997": 532}
HISTORY = Path(__file__).resolve().parents[2] / "docs/evidence/assets/2026-10-05-s6b/regression"


def sample_log(case):
    # Deliberately contain no runtime receipt. Test only text and field comparison.
    _, targets, labels, _ = route.scenario(case)
    expected = route.route(case, load(check.FIXTURE))
    refs = [route.PIPE_ID, route.BRANCH_ID, *route.BENDS, *targets]
    names = [PIPE, BRANCH, *(BRANCH + f"/E{i}" for i in range(1, 5)), *labels]
    lookup = dict(zip(refs, names, strict=True))
    lookup.update(
        {
            None: "Nulref",
            route.SPEC: "/UAC1",
            route.TUBE: route.TUBE_NAME,
            route.ELBOW: route.ELBOW_NAME,
            route.ZONE: "/1RX03-MSUP",
            "24381/57707": OWNERS[0],
            "24381/57798": OWNERS[1],
        }
    )
    lines = [
        f"E3DIO-READ-BEGIN {TOKEN}",
        "Number ProjAMS",
        "Name 1516,FL",
        "Description Sample",
        "Message Example",
        "ID ProjAMS",
        "MDB: /ALL",
    ]
    for key, ref, title in (("8000", route.BRANCH_ID, "BRANCH " + BRANCH), ("7997", targets[0], labels[0])):
        lines.extend(
            [
                "DATABASE " + key,
                title,
                "Ref =" + ref,
                "Dbname " + ("MASTER/DESIN" if key == "8000" else "MASTER/HVAC"),
                f"Db {'MASTER/DESIN' if key == '8000' else 'MASTER/HVAC'}, number {key}",
                "",
                f"Last saved session number {SESSIONS[key]}",
                f"Session {SESSIONS[key]}:",
                " Date: 14:30  1 Oct 2026 User: example Description: synthetic parser input",
            ]
        )
    directions = iter(("S 34 E", "U", "S", "D", "N", "D", "W 3.6 S", "U", "N 34 W", "E 3.6 N"))
    orientations = iter(
        ("Y is U and Z is E 34 N", "Y is D and Z is W", "Y is D and Z is E", "Y is U and Z is S 3.6 E")
    )
    for i, ref in enumerate(refs):
        name = lookup[ref]
        select = name if i < 6 else "=" + ref
        row = expected[ref]
        title = (["PIPE", "BRANCH"] + ["ELBOW"] * 4)[i] + " " + name if i < 6 else name
        owner = lookup[row["OWNER"]]
        lines.extend(["ELEMENT " + select, title, "Ref =" + ref, "Owner " + owner, "Attributes"])
        fields = ["Type " + row["TYPE"], "Name " + name, "Owner " + owner]
        if i < 6:
            fields.append("Deldsg FALSE")
        if i < 2:
            fields.append("Pspec /UAC1")
        if i == 1:
            fields.extend(
                [
                    "Href " + labels[0],
                    "Tref " + labels[1],
                    "Hposition " + position(row["HPOS"]),
                    "Tposition " + position(row["TPOS"]),
                    "Hbore 65mm",
                    "Tbore 65mm",
                    "Hconnect FBD",
                    "Tconnect FBD",
                    "Hdirection N 34 W",
                    "Tdirection E 3.6 N",
                    "Hstube " + route.TUBE_NAME,
                ]
            )
        if i >= 2:
            fields.append("Cref " + lookup[row["CREF"]])
        if 2 <= i < 6:
            fields.extend(
                [
                    "Orientation " + next(orientations),
                    "Position " + position(row["POS"]),
                    "Arrive " + str(row["ARRI"]),
                    "Leave " + str(row["LEAV"]),
                    "Spref " + route.ELBOW_NAME,
                    "Lstube " + route.TUBE_NAME,
                ]
            )
        count = ([79, 107] + [60] * 4 + [23] * len(targets))[i]
        lines += fields + [f"Unused{j} unset" for j in range(count - len(fields))]
        if i < 2:
            noun = "BRAN" if not i else "ELBO"
            lines += [
                "Members",
                *(f" {j} {noun} {j} " + lookup[member] for j, member in enumerate(row["MEMBERS"], 1)),
                "",
            ]
        elif i < 8:
            for n in range(1, 3 if i < 6 else 2):
                lines += [
                    "Pposition " + position(row[f"P{n}_POS"]),
                    "Pdirection " + next(directions),
                    "Ppbore 65mm",
                    "Ppconnect " + ("BWD" if i < 6 else "FBD"),
                ]
    lines.append("CHECK-BEGIN")
    for title, identity in [
        ("BRANCH " + BRANCH, "BRANCH " + BRANCH),
        *zip(labels, ["NOZZLE =" + v for v in targets], strict=True),
    ]:
        lines.extend([title, "Date 1 Oct 2026", identity, "END", "*--* NO DATA INCONSISTENCIES *--*"])
    lines.append("E3DIO-READ-END " + TOKEN)
    return ("\r\n".join(lines) + "\r\n").encode("utf-8-sig")


def evidence(case):
    expected = route.route(case, load(check.FIXTURE))
    return dict(
        case=case,
        expected=expected,
        records=copy.deepcopy(expected),
        sessions=SESSIONS,
        session_details={
            k: dict(date="2026-10-01T14:30:27", user="example", comment="synthetic parser input")
            for k in SESSIONS
        },
        operation_id="synthetic",
        token=TOKEN,
    )


class Readback(unittest.TestCase):
    def test_all_nine_layouts_and_manual_provenance(self):
        for case in check.ORDER:
            with self.subTest(case=case):
                data = check.verify_log(evidence(case), sample_log(case), TOKEN)
                self.assertEqual(
                    (data["comparison"], data["pml"], data["production_accepted"]),
                    ("MATCH", "UNVERIFIED", False),
                )
                self.assertEqual(len(data["comparisons"]), 107 if case == "create" else 110)
                self.assertFalse(data["replay_allowed"])

    def test_physical_return_disconnects_previous_replacement(self):
        for case in route.EDITS:
            old = route.scenario(case)[3]["new"]
            undo = evidence(case + "-return")["expected"]
            self.assertIn(old, undo)
            self.assertIsNone(undo[old]["CREF"])
            self.assertEqual(undo[route.BRANCH_ID], evidence("create")["expected"][route.BRANCH_ID])

    def test_queries_do_not_contain_edits_or_unchecked_input(self):
        for case in check.ORDER:
            template = route.macro(case, TOKEN)
            self.assertEqual(template.count("Q SESSION"), 2)
            self.assertEqual(template.count("CHECK CE"), 3 if case == "create" else 4)
            self.assertNotRegex(template, r"(?i)SAVEWORK|DELETE|NEW |CONN PT|RECONNECT|MODIFY")
            self.assertEqual(template.count("@DIR@"), 1)
        for token in ("", TOKEN + "\nSAVEWORK", "0" * 33):
            with self.assertRaises(ValueError):
                route.macro("create", token)
        with self.assertRaises(ValueError):
            check.render("head", TOKEN, Path("D:/Test/$X"))
        with self.assertRaises(ValueError):
            route.macro("create\nSAVEWORK", TOKEN)

    def test_reject_partial_stale_duplicate_or_wrong_database(self):
        raw = sample_log("tail")
        for before, after in (
            (TOKEN.encode(), b"1" * 32),
            (b"E3DIO-READ-END", b"ABORT"),
            (b"ID ProjAMS", b"ID ProjTES"),
            (b"MDB: /ALL", b"MDB: /ABC"),
            (b"number 8000", b"number 7997"),
            (b"number 1215", b"number 1214"),
            (b"Session 532:", b"Session 531:"),
            (b"Ref =24384/26733", b"Ref =24384/26734"),
            (b"Type PIPE", b"Type PIPE\r\nType PIPE"),
            (b"Unused0 unset", b"nAmE /OTHER"),
            (b"Unused0 unset", b"(45,135) FAIL"),
            (b"Unused0 unset", b"PML-ERR"),
            (b"Pdirection U", b"Pdirection N 34 S"),
            (b"Ppbore 65mm", b"Ppbore 65in"),
            (b"Position E", b"Position NaN"),
            (b"Deldsg FALSE", b"Deldsg TRUE"),
            (b"Ppconnect BWD\r\n", b""),
            (b" 2 ELBO 2", b" 1 ELBO 1"),
            (b"CHECK-BEGIN", b"CHECK-BEGIN\r\nCHECK-BEGIN"),
            (b"NO DATA INCONSISTENCIES", b"D400"),
            (b"END\r\n*--*", b"END\r\nD410\r\n*--*"),
        ):
            with self.subTest(before=before, after=after):
                self.assertIn(before, raw)
                with self.assertRaises((ValueError, KeyError)):
                    check.verify_log(evidence("tail"), raw.replace(before, after, 1), TOKEN)

    def test_wrong_values_name_specific_fields(self):
        raw = sample_log("tail")
        for before, after, field in (
            (b"Hbore 65mm", b"Hbore 64mm", "HBOR"),
            (b"Tconnect FBD", b"Tconnect BWD", "TCON"),
            (b"Ppconnect BWD", b"Ppconnect FBD", "P1_CON"),
            (b"Orientation Y is U", b"Orientation Y is D", "ORI"),
            (b"Pdirection U", b"Pdirection D", "P2_DIR"),
            (b"Position E 7528", b"Position E 7529", "POS"),
            (b"Tref NOZZLE 3", b"Tref NOZZLE 1", "TREF"),
            (b"Cref /IO-EQUIP-065/B1", b"Cref Nulref", "CREF"),
            (b" 1 ELBO 1 /IO-EQUIP-065/B1/E1", b" 1 ELBO 1 /IO-EQUIP-065/B1/E2", "MEMBERS"),
        ):
            with self.subTest(field=field):
                self.assertIn(before, raw)
                result = check.verify_log(evidence("tail"), raw.replace(before, after, 1), TOKEN)
                self.assertEqual(result["comparison"], "DIFFERENT")
                self.assertEqual([r["field"] for r in result["comparisons"] if not r["matched"]], [field])

    def test_disk_is_not_replaced_by_expected_values(self):
        data = evidence("head")
        data["records"][route.BRANCH_ID]["HREF"] = route.TARGETS[0]
        result = check.verify_log(data, sample_log("head"), TOKEN)
        (wrong,) = [r for r in result["comparisons"] if not r["matched"]]
        self.assertEqual(wrong["field"], "HREF")
        self.assertNotEqual(wrong["disk"], wrong["actual"])

    def test_reject_wrong_invocation_and_cross_stage_logs(self):
        with self.assertRaises(ValueError):
            check.verify_log(evidence("head"), sample_log("head"), "b" * 32)
        with self.assertRaises(ValueError):
            check.verify_log(evidence("tail"), sample_log("tail-return"), TOKEN)

    def test_refuse_wrong_ops_before_reading_data(self):
        for k, v in (("end", "tail"), ("new", "24381/57711"), ("extra", True)):
            with self.assertRaises(ValueError):
                check.expectations("head", {**route.scenario("head")[3], k: v})

    def test_session_and_module_provenance(self):
        module = next(iter(check.RUNTIMES.values()))
        trace = [
            {"pid": 55, "macro": "run.mac"},
            {"module": "core.dll", "sha256": module["core.dll"]},
            {"module": "Core3D.dll", "sha256": module["Core3D.dll"]},
            {"exit": 0},
        ]
        for pid, key in ((b"56", "core.dll"), (b"55", "Core3D.dll")):
            with self.assertRaises(ValueError):
                check_launch(
                    b"\n".join(json.dumps(r).encode() for r in trace),
                    pid,
                    module[key],
                    module["Core3D.dll"],
                    macro="run.mac",
                )

    def test_reject_read_changes_except_monotone_expng(self):
        before = {k: dict(expng=2, sha256_except_expng="3" * 64) for k in check.DBS}
        check.check_states(dict(state=before), {k: {**v, "expng": 3} for k, v in before.items()})
        for key, val in (("expng", 1), ("expng", True), ("sha256_except_expng", "4" * 64)):
            with self.assertRaises(ValueError):
                check.check_states(dict(state=before), {**before, "7997": {**before["7997"], key: val}})

    def test_reject_malformed_zip_and_no_extraction(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            with zipfile.ZipFile(folder / "post-write.zip", "x") as z:
                z.writestr("../rogue", b"no")
            with self.assertRaises(ValueError):
                check.rebuild(folder, folder, {}, folder, {})
            self.assertEqual(len(list(folder.iterdir())), 1)

    def test_archived_native_box_units_and_text(self):
        logs = HISTORY / "tty-logs"
        ops = HISTORY / "tty-ops"
        raw = (logs / "10_box.log").read_text(encoding="utf-8-sig").splitlines()
        request = load(ops / "10_box.json")["ops"][0]
        rename, zone = load(ops / "80_text.json")["ops"]
        self.assertEqual(
            raw[1:5],
            [
                "BOX " + rename["name"],
                "Ref " + rename["refno"],
                "Type " + request["noun"],
                "Owner " + request["owner"],
            ],
        )
        self.assertEqual(
            route.xyz(raw[5].removeprefix("Position ")), list(map(float, request["attrs"]["POS"].split()))
        )
        for axis, text in zip("XYZ", raw[6:9], strict=True):
            self.assertEqual(
                route.number_mm(text.removeprefix(axis + "length ")), float(request["attrs"][axis + "LEN"])
            )
        self.assertIn(
            "Description " + zone["attrs"]["DESC"],
            (logs / "81_zone_desc.log").read_text(encoding="utf-8-sig").splitlines(),
        )

    def test_summary_distinguishes_offline_and_live_failures(self):
        with tempfile.TemporaryDirectory() as td:
            dest = Path(td)
            data = evidence("head")
            data.update(
                disk="PASS", pml="NOT_RUN", comparisons=route.compare(data["expected"], data["records"])
            )
            check.record_batch(dest, [data])
            summary = load(dest / "summary.json")
            self.assertEqual(summary["pml"], "NOT_RUN")
            self.assertFalse(summary["complete_sequence"])
            self.assertEqual(summary["fields"], 110)
        with tempfile.TemporaryDirectory() as td:
            dest = Path(td)
            raw = sample_log("head").replace(b"Hbore 65mm", b"Hbore 60mm")
            result = check.verify_log(data, raw, TOKEN)
            with self.assertRaises(ValueError):
                check.record_batch(dest, [result])
            result.update(pml="FAIL", provenance="guarded-reopen", pid=42)
            check.record_batch(dest, [result])
            summary = load(dest / "summary.json")
            self.assertEqual(summary["pml"], "FAIL")
            self.assertEqual(summary["cases"][0]["mismatches"][0]["field"], "HBOR")

    def test_real_session_line_format(self):
        lines = (HISTORY / "tty-logs/70_sessions.log").read_text(encoding="utf-8-sig").splitlines()
        raw = sample_log("create").decode("utf-8-sig").splitlines()
        start = raw.index("DATABASE 8000")
        stop = raw.index("DATABASE 7997")
        raw[start + 3 : stop] = lines[2:-1]
        data = evidence("create")
        data["sessions"] = {**SESSIONS, "8000": 656}
        data["session_details"]["8000"] = dict(
            date="2026-10-05T21:49:00", user="e3dio", comment="e3d-io 写路径门：中文 NAME / DESC / 会话注释"
        )
        self.assertEqual(check.verify_log(data, "\n".join(raw).encode(), TOKEN)["comparison"], "MATCH")

    def test_precision_and_scalar_types(self):
        self.assertFalse(route.equal(1, True, "LEAV"))
        self.assertFalse(route.equal([0, 0, 0], [0, 0, 0.001], "POS"))
        self.assertTrue(route.equal([0, 0, 0], [0, 0, 0.000001], "POS"))
        self.assertFalse(route.equal([0, 0, 0], [0, 0, 0.000001], "HDIR"))


if __name__ == "__main__":
    unittest.main()
