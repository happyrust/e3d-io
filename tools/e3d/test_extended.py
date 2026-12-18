"""Replay the saved E3D exports, then reject damaged copies without touching the originals."""

import argparse
import shutil
import struct
import tempfile
from pathlib import Path

from compare_extended import PIPES, compare, require


def check(root):
    compare(root)
    count = 0
    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp)
        for side in ("native", "writer"):
            (target / side / "export").mkdir(parents=True)
            for name in ("attributes.log", "check.log", *(case + ".rvm" for case in PIPES)):
                shutil.copyfile(root / side / "export" / name, target / side / "export" / name)

        def reject(name, before, after, both=True):
            nonlocal count
            paths = [
                target / side / "export" / name for side in (("writer", "native") if both else ("writer",))
            ]
            originals = [p.read_bytes() for p in paths]
            try:
                for path, data in zip(paths, originals):
                    require(before in data, f"missing test input {before}")
                    path.write_bytes(data.replace(before, after, 1))
                try:
                    compare(target)
                except (ValueError, IndexError, StopIteration, struct.error):
                    count += 1
                else:
                    raise AssertionError(f"accepted {name} modification {before}")
            finally:
                for path, data in zip(paths, originals):
                    path.write_bytes(data)

        for before, after in [
            (b"PIPE-EXPORTED", b"ABORTED"),
            (b"EXTENDED-BEGIN", b"EXTENDED-BEGIN\nEXTENDED-BEGIN"),
            (b"EXPORT dn50", b"EXPORT dn80"),
            (b"Ref =24384/26736", b"Ref =24384/26735"),
            (b"Spref /UAC1/CPR00270", b"Spref /UAC1/CPR00271"),
            (b"Lstube /UAC1/CPP00124", b"Lstube /UAC1/CPP00172"),
            (b" 1 REDU 1 ", b" 2 REDU 2 "),
            (b" 1 BRAN 1 /IO-TEE-65/B2", b" 1 BRAN 1 /IO-TEE-65/B1"),
            (b"Cref /IO-TEE-65/B2", b"Cref Nulref"),
            (b"Href /IO-TEE-65/B1/T1", b"Href Nulref"),
            (b"Ppbore 100mm", b"Ppbore 65mm"),
            (b"Pdirection U", b"Pdirection W"),
            (b"U 10076mm", b"U 10075mm"),
            (b"Owner /1RX03-MSUP", b"Owner /invalid"),
            (b"Description unset", b"Lock false"),
        ]:
            reject("attributes.log", before, after)
        reject("attributes.log", b"Description unset", b"Description changed", False)
        reject("check.log", b"CHECK-DONE", b"CHECK-DONE\nA 10")
        reject("check.log", b"C540", b"C999")
        reject("check.log", b"Date ", b"Date broken ")
        for case in PIPES:
            name = case + ".rvm"
            reject(name, b"\0\0\0H", b"\0\0\0Z")
            reject(name, b"/1RX03-MSUP", b"/1RX03-XXXX")
            reject(name, b"IO " + case.encode(), b"XX " + case.encode(), False)
        for case, value in (("reducer", 57), ("tee", 36.5), ("dn50", 2750), ("dn80", 5500), ("elbow80", 114)):
            reject(case + ".rvm", struct.pack(">f", value), struct.pack(">f", value + 1))
        for name in ("tee.rvm", "attributes.log", "check.log"):
            writer = target / "writer/export" / name
            original = writer.read_bytes()
            writer.unlink()
            for shared in (False, True):
                if shared:
                    writer.hardlink_to(target / "native/export" / name)
                try:
                    compare(target)
                except (OSError, ValueError):
                    count += 1
                else:
                    raise AssertionError(f"accepted absent/shared {name}")
            writer.unlink()
            writer.write_bytes(original)
        compare(target)
    print(f"PASS extended controls and {count} negative checks")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    check(parser.parse_args().root)
