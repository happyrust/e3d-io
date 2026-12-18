"""Check that matching damage on both sides cannot mask incorrect equipment or geometry."""

import argparse
import json
import shutil
import struct
import tempfile
from pathlib import Path

from compare_demo_pipe import require
from compare_equipment import check, files
from verify_pipe_evidence import value


def exercise(source, files, check, changes, label):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in files():
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source / name, path)
        result = check(root)
        count = 0

        def reject(names, change):
            nonlocal count
            saved = {root / name: (root / name).read_bytes() for name in names}
            try:
                for path, raw in saved.items():
                    if change is None:
                        path.unlink()
                    elif path.suffix == ".json":
                        data = value(path)
                        change(data)
                        path.write_text(json.dumps(data), encoding="utf8")
                    elif callable(change):
                        altered = change(raw)
                        require(altered != raw, "missing mutation target")
                        path.write_bytes(altered)
                    else:
                        before, after = change
                        require(before in raw, "missing mutation token")
                        path.write_bytes(raw.replace(before, after, 1))
                try:
                    check(root)
                except (ValueError, OSError, KeyError, IndexError, StopIteration, struct.error):
                    count += 1
                else:
                    raise AssertionError(f"accepted damaged {names} with {change!r}")
            finally:
                for path, raw in saved.items():
                    path.write_bytes(raw)

        def both(name):
            return [side + "/export/" + name for side in ("native", "writer")]

        changes(reject, both)
        require(check(root) == result, "mutation restoration failed")
        print(f"PASS {count} {label} evidence refusals")


def test(source):
    def changes(reject, both):
        for change in [
            (b"Ref =24381/57801", b"Ref =24381/57710"),
            (b"Owner /-RX-CCV-002RF", b"Owner /-RX-CCV-001RF"),
            (b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"),
            (b"Pdirection U", b"Pdirection D"),
            (b"Arrive 2", b"Arrive 1"),
            (b"Deldsg FALSE", b"Deldsg unset"),
            (b"PIPE-EXPORTED", b"ABORTED"),
        ]:
            reject(both("attributes.log"), change)
        reject(both("pipe.rvm"), (struct.pack(">f", 3905), struct.pack(">f", 3910)))
        reject(both("pipe.rvm"), (b"/B1/E3", b"/B1/E2"))
        reject(["writer/export/pipe.rvm"], None)
        reject(both("check.log"), (b"NO DATA INCONSISTENCIES", b"INCONSISTENCIES"))
        reject(["writer/recovery.json"], lambda d: d["peers"][0]["targets"].pop())
        reject(
            ["native/spatial.json"], lambda d: d["databases"][0]["branch"]["tube"].update(counterexamples=1)
        )
        reject(["writer/states.json"], lambda d: d["after"][1].update(sha256_except_expng="changed"))

    exercise(source, files, check, changes, "equipment")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    test(parser.parse_args().source)
