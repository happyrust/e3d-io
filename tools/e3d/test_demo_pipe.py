"""Exercise the offline comparison on disposable copies of a verified run."""
import argparse
import math
import shutil
import struct
import tempfile
from pathlib import Path

from compare_demo_pipe import compare


def check(root, shape="Straight"):
    native = root / "native"
    writer = root / "writer"
    elbow = shape == "Elbow"
    compare(native, writer, shape)
    files = ["PIPE.json", "BRAN.json", "export/attributes.log", "export/pipe.rvm"]
    if elbow:
        files += ["ELBO.json", "export/check.log", "spamap.json"]
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        (scratch / "export").mkdir()
        for name in files:
            shutil.copyfile(writer / name, scratch / name)
        compare(native, scratch, shape)
        rejected = 0

        def reject(name, old, new, expected):
            nonlocal rejected
            path = scratch / name
            data = path.read_bytes()
            if old not in data:
                raise AssertionError(f"Missing test input {old!r}")
            path.write_bytes(data.replace(old, new, 1))
            try:
                compare(native, scratch, shape)
            except ValueError as exc:
                if expected not in str(exc):
                    raise
                print("rejected:", exc)
                rejected += 1
            else:
                raise AssertionError(f"Accepted {expected}")
            finally:
                path.write_bytes(data)

        log = "export/attributes.log"
        reject(log, b"Deldsg FALSE", b"Deldsg unset", "Q ATT line")
        reject(log, b"PIPE-EXPORTED", b"", "Incomplete")
        reject("BRAN.json", b"50000", b"51000", "descriptors differ")
        rvm = "export/pipe.rvm"
        reject(rvm, b"TUBE 1", b"TUBE 2", "Wrong tube owner")
        reject(rvm, b"IO demo", b"XX demo", "outside the export timestamp")

        def change_float(old, new, expected):
            reject(rvm, struct.pack(">f", old), struct.pack(">f", new), expected)

        change_float(3905 if elbow else 4000, 3999, "length")
        change_float(51.9525 if elbow else 52, 53, "world endpoints")
        reject(rvm, struct.pack(">4I", *b"PRIM"), struct.pack(">4I", *b"NONE"), "Wrong")
        reject(rvm, struct.pack(">4I", *b"END:"), b"", "offset")
        if elbow:
            change_float(1905, 2000, "length")
            change_float(95, 90, "elbow radii")
            change_float(math.pi / 2, math.pi / 4, "elbow sweep")
            change_float(53.905, 53.9, "elbow centre")
            reject(log, b"Pdirection W", b"Pdirection E", "elbow ports")
            reject(log, b"Arrive 1", b"Arrive 2", "Wrong ELBO")
            reject("ELBO.json", b"838941", b"838942", "descriptors differ")
            reject("export/check.log", b"CHECK-DONE", b"C540", "diagnostic")
            reject("spamap.json", b"539050", b"539051", "SPAMAP")
        compare(native, scratch, shape)
    print(f"PASS: {shape} control and {rejected} negative checks")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--shape", choices=("Straight", "Elbow"), default="Straight", type=str.capitalize)
    args = parser.parse_args()
    check(args.root, args.shape)
