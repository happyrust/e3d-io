"""Reject shared evidence corruption even when exports are byte-identical."""

import argparse
from pathlib import Path
from compare_turn import check, files
from test_equipment import exercise


def test(root, end):
    def changes(reject, _):
        def both(stage, file):
            return [f"{side}/{stage}/{file}" for side in ("native", "writer")]

        for step in ("turn", "return"):
            for key in (
                "old_direction",
                "new_direction",
                "orientation_deg",
                "old_orientation_deg",
            ):
                reject(
                    [
                        f"{step}/preview.json",
                        f"{step}/commit.json",
                        f"{step}/recovery.json",
                    ],
                    lambda d: d.get("primary", d)["rotation"].update({key: [0, 0, 0]}),
                )
            reject(
                [f"{step}/ops.json"],
                lambda d: d.update(end="tail" if end == "head" else "head"),
            )
            reject(
                [f"{step}/recovery.json"], lambda d: d["peers"][0]["targets"].reverse()
            )
            reject([f"{step}/hashes.json"], lambda d: d["preview"].reverse())
            reject([f"{step}/design.json"], lambda d: d.update(session_a=1))
            reject(both(step, "pipe.rvm"), (b"/B1/E1", b"/B1/E3"))
            reject(
                both(step, "check.log"),
                (b"NO DATA INCONSISTENCIES", b"D400 SHORT TUBE"),
            )
            reject(both(step, "attributes.log"), (b"Cref Nulref", b"Cref =24384/26732"))
            reject(both(step, "attributes.log"), (b"Arrive 1", b"Arrive 2"))
            reject(both(step, "attributes.log"), (b"Ppbore 65mm", b"Ppbore 50mm"))
            reject(both(step, "attributes.log"), (b"Deldsg FALSE", b"Deldsg unset"))
            reject([f"{step}/refused.json"], None)
        reject(
            both("turn", "attributes.log"),
            (b"Y is U and Z is E 34 N", b"Y is U and Z is S 3.6 E"),
        )
        reject(
            both("return", "attributes.log"),
            (b"Y is U and Z is S 3.6 E", b"Y is U and Z is E 34 N"),
        )
        reject(
            both("turn", "attributes.log"),
            (b"NOZZLE 8 of SUBEQUIPMENT", b"NOZZLE 7 of SUBEQUIPMENT"),
        )
        reject(
            ["writer/return/57717.json"], lambda d: d["entries"][0].__setitem__(4, 7)
        )
        reject(
            ["turn/commit.json"],
            lambda d: d["adjacent_move"].update(refno="24384/26733"),
        )

    exercise(root, files, lambda p: check(p, end), changes, end + " round trip")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--end", choices=("head", "tail"), required=True)
    args = parser.parse_args()
    test(args.root, args.end)
