"""Negative controls for the offline project snapshot and the isolated Design reader."""

import copy
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import check_full_mdb as native
import write_full_mdb as full
import check_pml_tty as tty


def example():
    rows = []
    for db in range(1, 72):
        rows.append(
            dict(
                project="AMS",
                name=f"*MASTER/DB{db}",
                dbno=db,
                file_number=db,
                declared_project=None,
                styp=1 if db <= 29 else 2,
                header_dbno=db,
                path=f"ams{db}_0001",
            )
        )
    return dict(
        project="AMS",
        declaration=dict(
            complete=True,
            problems=[],
            named_matches=1,
            dbset_entries=0,
            undecoded=0,
            curd_entries=71,
            decoded=71,
        ),
        databases=rows,
        bound=71,
        unbound=0,
        problems=[],
        header_mismatches=[],
        resolver=dict(problems=[], pins=71),
        design_databases=29,
        sites=[dict(ordinal=i) for i in range(1, 40)],
    )


class Binding(unittest.TestCase):
    def test_missing_and_duplicate_members_fail(self):
        b = example()
        self.assertEqual(len(full.members(b)), 71)
        for key, value in (
            ("bound", 70),
            ("unbound", 1),
            ("sites", []),
            ("design_databases", 28),
            ("header_mismatches", [1]),
        ):
            with self.subTest(key=key), self.assertRaises(ValueError):
                full.members(dict(b, **{key: value}))
        duplicate = copy.deepcopy(b)
        duplicate["databases"][-1] = duplicate["databases"][0]
        with self.assertRaises(ValueError):
            full.members(duplicate)
        for key, value in (("path", None), ("styp", 3), ("header_dbno", 0), ("project", "OTHER")):
            f = copy.deepcopy(b)
            f["databases"][0][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                full.members(f)

    def test_order_is_not_sorted(self):
        a, b = example(), example()
        b["databases"].reverse()
        self.assertNotEqual(full.members(a), full.members(b))

    def test_incomplete_metadata_is_not_a_pass(self):
        for key, value in (
            ("complete", False),
            ("undecoded", 1),
            ("named_matches", 2),
            ("dbset_entries", 1),
            ("problems", ["unresolved"]),
        ):
            b = example()
            b["declaration"][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                full.members(b)

    def test_invalid_ref_never_becomes_a_macro(self):
        for token in ("abc", "1/2\nSAVEWORK", "=1/2", "0/0"):
            with self.assertRaises(ValueError):
                native.query_sites([dict(site=token)])

    def test_driver_cannot_substitute_original_name(self):
        p = Path("D:/example/AvevaMarineSample")
        m = p.parent / "read-123/run.mac"
        lines = [
            f"E3D project root: {p}",
            f"E3D project evars: {p / tty.EVAR}",
            f"=== E3D TTY project=AMS mdb=/E3DIO macro={m.as_posix()} ===",
            "detached pid=2",
            "detached pid=2 exit=0",
            "=== E3D TTY EXIT CODE: 0 ===",
        ]
        self.assertEqual(native.receipt(lines, 0, p, m), 2)
        with self.assertRaises(ValueError):
            tty.check_exit("\n".join(lines).encode(), 0, p, m)
        with self.assertRaises(ValueError):
            native.receipt(lines, 1, p, m)
        lines[2] = lines[2].replace("/E3DIO", "/ALL")
        with self.assertRaises(ValueError):
            native.receipt(lines, 0, p, m)

    def test_no_overwrite(self):
        with TemporaryDirectory() as tmp:
            src = Path(tmp).resolve() / "source"
            dst = src.parent / "destination"
            src.write_bytes(b"data")
            dst.write_bytes(b"preserve")
            with self.assertRaises(FileExistsError):
                full.copy_one(src, dst, "invalid")
            self.assertEqual(dst.read_bytes(), b"preserve")

    def test_reference_output_is_required_before_projection(self):
        lines = ["ELEMENT /IO-EQUIP-065"] + [":SCHrefHole unset"] * 594 + ["CHECK-BEGIN"]
        raw = "\n".join(lines).encode()
        for data in (raw, raw.replace(b"unset", b"tampered", 1), b"", raw + raw):
            with self.assertRaises(ValueError):
                native.full_route(data, 3)
        with self.assertRaises(ValueError):
            native.full_route(raw, 4)

    def test_reject_missing_and_wrong_site(self):
        sites = [dict(site="14195/2", name=None, ordinal=2, dbno=6003)]
        lines = [
            "AT 14195/2",
            "SITE 2 of WORLD /*",
            "Ref =14195/2",
            "Name SITE 2 of WORLD /*",
            "Db MASTER/SCBDESI, number 6003",
            "",
            "Last saved session number 2",
            "Session 2:",
            " Date: 12:00 28 Dec 2026 User: e3dio Description: Current model rebuilt by e3d-io",
        ]
        members = [dict(styp=1, name="*MASTER/SCBDESI", dbno=6003)]
        native.check_sites(lines, sites, members)
        with self.assertRaises(ValueError):
            native.check_sites(lines, sites, [dict(members[0], name="*MASTER/WRONG")])
        for i in (0, 2, 3, 4, 6, 7, 8):
            candidate = lines.copy()
            candidate[i] = "wrong"
            with self.subTest(i=i), self.assertRaises(ValueError):
                native.check_sites(candidate, sites, members)


if __name__ == "__main__":
    unittest.main()
