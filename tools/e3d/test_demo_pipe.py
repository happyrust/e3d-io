"""Exercise the offline comparison on disposable copies of a verified run."""
import argparse
import json
import math
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from compare_demo_pipe import PIPES, compare, comparison_files


def check(root, shape="Straight"):
    native = root / "native"
    writer = root / "writer"
    elbow = shape == "Elbow"
    compare(native, writer, shape)
    valve = shape == "Valve"
    loop = shape == "Nozzle"
    files = comparison_files(shape)
    with tempfile.TemporaryDirectory() as directory:
        reference = Path(directory) / "native"
        scratch = Path(directory) / "writer"
        for src, dest in ((native, reference), (writer, scratch)):
            (dest / "export").mkdir(parents=True)
            for name in files:
                if name.startswith("export/"):
                    shutil.copyfile(src / name, dest / name)
        cli = [sys.executable, "-B", str(Path(__file__).with_name("compare_demo_pipe.py")),
               str(reference), str(scratch), "--shape", shape]
        tty = json.loads(subprocess.check_output([*cli, "--tty-only"]))
        if tty["scope"] != "E3D TTY" or tty["result"] != "PASS" or "identical_descriptor_attributes" in tty:
            raise AssertionError("Incorrect export-only verdict")
        for src, dest in ((native, reference), (writer, scratch)):
            for name in files:
                if not name.startswith("export/"):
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
            tty_path = Path(directory) / f"tty-{rejected}.json"
            try:
                compare(reference, scratch, shape, tty_report=tty_path)
            except ValueError as exc:
                if expected not in str(exc):
                    raise
                if name.startswith("export/") and tty_path.exists():
                    raise AssertionError(f"Invalid export accepted in {tty_path}")
                print("rejected:", exc)
                rejected += 1
            else:
                raise AssertionError(f"Accepted {expected}")
            finally:
                for path, data in originals.items():
                    path.write_bytes(data)

        if shape == "Straight":
            # A database-only failure must never hide or replace either verdict.
            branch = scratch / "BRAN.json"
            saved = branch.read_bytes()
            doc = json.loads(saved)
            cache, = [a for a in doc["attributes"] if a["name"] == "CACHID"]
            value = str(cache["value"]).encode()
            field = b'"value": '
            start = saved.index(field, saved.index(b'"name": "CACHID"')) + len(field)
            cache["value"] += 1
            changed = saved[:start] + str(cache["value"]).encode() + saved[start + len(value):]
            if json.loads(changed) != doc:
                raise AssertionError("Expected only CACHID to change")
            branch.write_bytes(changed)
            sidecar = Path(directory) / "tty.json"
            try:
                compare(reference, scratch, shape, tty_report=sidecar)
            except ValueError as exc:
                if "BRAN descriptors differ" not in str(exc):
                    raise
                report = json.loads(sidecar.read_bytes())
                if report != tty:
                    raise AssertionError("Incorrect TTY verdict")
                rejected += 1
            else:
                raise AssertionError("Accepted a differing cache ID")
            finally:
                branch.write_bytes(saved)
            prior = sidecar.read_bytes()
            try:
                compare(reference, scratch, shape, tty_report=sidecar)
            except FileExistsError:
                if sidecar.read_bytes() != prior:
                    raise AssertionError("Changed a previous TTY report")
            else:
                raise AssertionError("Reused a previous TTY report")

        log = "export/attributes.log"
        reject(log, b"Description unset", b"Description changed", "Q ATT line")
        reject(log, b"Deldsg FALSE", b"Deldsg unset", "Wrong PIPE Deldsg", both=True)
        reject(log, b"Ref =24384/26731", b"Ref =0/0", "Invalid PIPE reference", both=True)
        reject(log, b"Description unset", b"PML-ERR", "E3D error", both=True)
        reject(log, b"PIPE-EXPORTED", b"", "Incomplete")
        if loop:
            reject("BRAN.json", b"9765.34995", b"9765.34985", "descriptors differ")
        else:
            reject("BRAN.json", b"50000", b"51000", "descriptors differ")
        rvm = "export/pipe.rvm"
        reject(rvm, b"TUBE 1", b"TUBE 2", "Wrong tube owner")
        note = {"Nozzle": b"IO nozzle", "Valve": b"IO valve"}.get(shape, b"IO demo")
        reject(rvm, note, b"XX" + note[2:], "outside the export timestamp")

        def change_float(old, new, expected, *, both=False):
            reject(rvm, struct.pack(">f", old), struct.pack(">f", new), expected, both=both)

        if loop:
            change_float(888.88, 880, "length")
            change_float(9.51682186, 9.51, "world endpoints", both=True)
        elif valve:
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
        if loop:
            reject(log, b"Href NOZZLE 1", b"Href NOZZLE 4", "HREF", both=True)
            reject(log, b"Tref NOZZLE 4", b"Tref NOZZLE 1", "TREF", both=True)
            reject(log, b"Cref /IO-N-065/B1", b"Cref Nulref", "N1 CREF", both=True)
            reject(log, b"Ref =24381/57713", b"Ref =24381/57712", "N4 CREF", both=True)
            reject(log, b"Pposition E 9409.692832mm", b"Pposition E 9409.792832mm", "N4 ports", both=True)
            reject(log, b"Pposition E 9765.34995mm", b"Pposition E 9765.44995mm", "N1 ports", both=True)
            reject(log, b"Ppbore 65mm", b"Ppbore 50mm", "F1 ports")
            reject(log, b"Pdirection W 34 S", b"Pdirection E 34 N", "E1 ports")
            reject(log, b"Ppconnect GBH", b"Ppconnect FBH", "G1 ports")
            reject(log, b" 9 ELBO 2", b" 8 ELBO 1", "member order", both=True)
            reject(log, b"LDVJ22BNN0", b"LDVJ22XXX0", "V1 attributes", both=True)
            reject("BRAN.json", b"24381/57710", b"24381/57713", "BRAN HREF", both=True)
            reject("BRAN.json", b"24381/57713", b"24381/57710", "BRAN TREF", both=True)
            reject("N1.json", b"24384/26732", b"24384/26733", "N1 CREF", both=True)
            reject("N4.json", b"24384/26732", b"24384/26733", "N4 CREF", both=True)
            reject("spamap.json", b"4294926883", b"4294926884", "SPAMAP", both=True)
            reject("spamap.json", b"1399959587", b"1399959588", "SPAMAP")
            reject("export/check.log", b"NO DATA INCONSISTENCIES", b"A 10 HEAD REFERENCE NOT SET", "diagnostic", both=True)
            reject("export/check.log", b"NOZZLE =24381/57713", b"NOZZLE =24381/57710", "diagnostic")
            reject(rvm, b"/B1/E2", b"/B1/E1", "member order", both=True)
            reject(rvm, b"TUBE 6", b"TUBE 5", "member order", both=True)
            change_float(7.50294304, 7.60, "elbow centre", both=True)
            change_float(7.30480289, 7.31, "elbow centre", both=True)
            change_float(8.31786823, 8.33, "world endpoints", both=True)
            change_float(239, 230, "length")
            change_float(3905, 3910, "length")
            change_float(math.pi / 2, math.pi / 4, "elbow sweep")
        if elbow or valve or loop:
            reject("export/check.log", b"CHECK-DONE", b"C540", "diagnostic")
        if shape == "Straight":
            reject("spamap.json", b"540000", b"540001", "SPAMAP", both=True)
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
