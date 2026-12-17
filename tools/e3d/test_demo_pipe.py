"""Exercise the offline comparison on disposable copies of a verified run."""
import argparse
import shutil
import struct
import tempfile
from pathlib import Path

from compare_demo_pipe import compare


def check(root):
    native = root / "native"
    writer = root / "writer"
    compare(native, writer)
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        (scratch / "export").mkdir()
        for name in ("PIPE.json", "BRAN.json", "export/attributes.log", "export/pipe.rvm"):
            shutil.copyfile(writer / name, scratch / name)
        compare(native, scratch)

        def reject(name, old, new, expected):
            path = scratch / name
            data = path.read_bytes()
            if old not in data:
                raise AssertionError(f"Missing test input {old!r}")
            path.write_bytes(data.replace(old, new, 1))
            try:
                compare(native, scratch)
            except ValueError as exc:
                if expected not in str(exc):
                    raise
                print("rejected:", exc)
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
        reject(rvm, struct.pack(">f", 4000), struct.pack(">f", 3999), "length")
        reject(rvm, struct.pack(">f", 52), struct.pack(">f", 53), "world endpoints")
        reject(rvm, struct.pack(">4I", *b"PRIM"), struct.pack(">4I", *b"NONE"), "one tube")
        reject(rvm, struct.pack(">4I", *b"END:"), b"", "offset")
        compare(native, scratch)
    print("PASS: positive control and nine negative checks")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    check(parser.parse_args().root)
