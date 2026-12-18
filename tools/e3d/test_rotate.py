"""Check that the turn, old connection and native short-run control are independently verified."""

import argparse
from pathlib import Path

from compare_rotate import OLD, check, files
from test_equipment import exercise


def test(source):
    def changes(reject, _both):
        def exports(name):
            return [f"{s}/verified-export/{name}" for s in ("native", "writer")]

        for change in [
            (b"Tdirection N 34 W", b"Tdirection E 3.6 N"),
            (b"Ref =24381/57717", b"Ref =24381/57801"),
            (b"Tref NOZZLE 8", b"Tref NOZZLE 7"),
            (b"Pdirection S 34 E", b"Pdirection W 3.6 S"),
            (b"D 4918.8mm", b"D 4917.8mm"),
            (b"Deldsg FALSE", b"Deldsg unset"),
            (b"PIPE-EXPORTED", b"FAILED"),
        ]:
            reject(exports("attributes.log"), change)

        def elbow(raw):
            start, mark, rest = raw.partition(b"ELEMENT /IO-EQUIP-065/B1/E4")
            return start + mark + rest.replace(b"Y is U and Z is E 34 N", b"Y is U and Z is S 3.6 E", 1)

        reject(exports("attributes.log"), elbow)

        def old(raw):
            start, mark, rest = raw.partition(b"ELEMENT =24381/57802")
            return start + mark + rest.replace(b"Cref Nulref", b"Cref /IO-EQUIP-065/B1", 1)

        reject(exports("attributes.log"), old)
        reject(exports("check.log"), (b"NOZZLE =24381/57717", b"NOZZLE =24381/57801"))
        reject(exports("check.log"), (b"NO DATA INCONSISTENCIES", b"D400 SHORT TUBE"))
        reject(exports("pipe.rvm"), (b"/B1/E4", b"/B1/E3"))
        reject(["writer/verified-export/pipe.rvm"], None)
        reject(["native/change/attributes.log"], None)
        for name in ("old_direction", "new_direction", "old_orientation_deg", "orientation_deg"):
            reject(["preview.json", "commit.json"], lambda d: d["rotation"].update({name: [0, 0, 0]}))
        reject(["recovery.json"], lambda d: d["primary"].pop("rotation"))
        reject(["recovery.json"], lambda d: d["peers"][0]["targets"].reverse())
        reject(["recovery.json"], lambda d: d["primary"].update(actual_sha256="0" * 64))
        reject(["commit.json"], lambda d: d["adjacent_move"].update(refno="24384/26736"))
        reject(["repeat.json"], lambda d: d.update(exit_code=0))
        reject(["integrity.json"], lambda d: d["after_preview"].reverse())
        reject(["writer/after-57717.json"], lambda d: d["entries"][0].__setitem__(4, 999))
        reject(["design.json"], lambda d: d.update(session_a=1216))
        reject(["writer/spatial.json"], lambda d: d["databases"][0].update(entries=8))
        reject(["short-state.json"], lambda d: d["before"].reverse())
        reject(["short-state.json"], lambda d: d["original_after"].reverse())
        reject(["short-input.json"], lambda d: d.update(new=OLD))
        reject(["short-check.log"], (b"D400", b"NONE"))
        reject(["short.json"], lambda d: d.update(error={"message": "busy"}))

    exercise(source, files, check, changes, "rotated nozzle")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    test(parser.parse_args().source)
