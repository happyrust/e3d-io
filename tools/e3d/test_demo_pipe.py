"""Exercise the offline comparison on disposable copies of a verified run."""
import argparse
import math
import shutil
import struct
import tempfile
from pathlib import Path

from compare_demo_pipe import PIPES, compare, comparison_files


def check(root, shape="Straight"):
    native = root / "native"
    writer = root / "writer"
    elbow = shape == "Elbow"
    compare(native, writer, shape)
    valve = shape == "Valve"
    files = comparison_files(shape)
    with tempfile.TemporaryDirectory() as directory:
        reference = Path(directory) / "native"
        scratch = Path(directory) / "writer"
        for src, dest in ((native, reference), (writer, scratch)):
            (dest / "export").mkdir(parents=True)
            for name in files:
                shutil.copyfile(src / name, dest / name)
        compare(reference, scratch, shape)
        rejected = 0

        def reject(name, old, new, expected, *, both=False):
            nonlocal rejected
            paths = [scratch / name]
            if both:
                paths.append(reference / name)
            originals = {path: path.read_bytes() for path in paths}
            for path, data in originals.items():
                if old not in data:
                    raise AssertionError(f"Missing test input {old!r}")
                path.write_bytes(data.replace(old, new, 1))
            try:
                compare(reference, scratch, shape)
            except ValueError as exc:
                if expected not in str(exc):
                    raise
                print("rejected:", exc)
                rejected += 1
            else:
                raise AssertionError(f"Accepted {expected}")
            finally:
                for path, data in originals.items():
                    path.write_bytes(data)

        log = "export/attributes.log"
        reject(log, b"Deldsg FALSE", b"Deldsg unset", "Q ATT line")
        reject(log, b"PIPE-EXPORTED", b"", "Incomplete")
        reject("BRAN.json", b"50000", b"51000", "descriptors differ")
        rvm = "export/pipe.rvm"
        reject(rvm, b"TUBE 1", b"TUBE 2", "Wrong tube owner")
        note = b"IO valve" if valve else b"IO demo"
        reject(rvm, note, b"XX" + note[2:], "outside the export timestamp")

        def change_float(old, new, expected):
            reject(rvm, struct.pack(">f", old), struct.pack(">f", new), expected)

        if valve:
            change_float(888.88, 800, "length")
            change_float(50.44444, 50.44, "world endpoints")
        else:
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
        if valve:
            # Identical bad exports must fail even when byte comparison alone would pass.
            data = (scratch / log).read_bytes()
            gasket = data[data.index(b"G1-START"):data.index(b"F2-START")]
            reject(log, gasket, b"", "Missing or duplicate G1-START", both=True)
            reject(log, b" 4 VALV 1 /IO-V-065/B1/V1", b"", "member order", both=True)
            reject(rvm, b"/B1/G2", b"/B1/G1", "member order", both=True)
            reject("spamap.json", b"502450", b"502451", "SPAMAP", both=True)
            reject(log, b" 2 GASK 1", b" 2 GASK 2", "member order")
            reject(log, b"F3-START", b"F1-START", "duplicate")
            reject(log, b"Pposition E 51003.2mm", b"Pposition E 51003.0mm", "G1 ports")
            reject(log, b"Pposition E 52108mm", b"Pposition E 52118mm", "V1 ports")
            reject(log, b"Pdirection E", b"Pdirection W", "F1 ports")
            reject(log, b"Ppconnect GBH", b"Ppconnect BWD", "G1 ports")
            reject(log, b"Lstube Nulref", b"Lstube /UAC1/CPP00124:P,65", "F1 attributes")
            reject(log, b"Arrive 2", b"Arrive 1", "F1 attributes")
            reject(log, b"LDVJ22BNN0", b"LDVJ22XXX0", "V1 attributes")
            reject("V1.json", b"844877", b"844878", "descriptors differ")
            reject("F4.json", b"841607", b"841608", "descriptors differ")
            reject("G2.json", b"842231", b"842232", "descriptors differ")
            reject("spamap.json", b"518918", b"518920", "SPAMAP")
            reject("spamap.json", b"1300500000", b"1300500001", "SPAMAP")
            reject(rvm, b"/B1/G1", b"/B1/G2", "member order")
            reject(rvm, b"/B1/F4", b"/B1/F2", "member order")
            change_float(63.12, 63, "length")
            change_float(64.8, 65, "length")
            change_float(52.0756, 52.07, "world endpoints")
            change_float(99.6, math.nan, "Non-finite")
            change_float(885.68, 880, "length")
        if elbow or valve:
            reject("export/check.log", b"CHECK-DONE", b"C540", "diagnostic")
        if elbow:
            reject("spamap.json", b"539050", b"539051", "SPAMAP")
        compare(reference, scratch, shape)
    print(f"PASS: {shape} control and {rejected} negative checks")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--shape", choices=PIPES, default="Straight", type=str.capitalize)
    args = parser.parse_args()
    check(args.root, args.shape)
