"""Reject missing and mismatched evidence from the combined AMS project."""

import argparse
import json
import shutil
import tempfile
from pathlib import Path

from compare_combined import check, files
from compare_demo_pipe import require
from verify_pipe_evidence import value


def test(source, demos, extended):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in files(source):
            dest = root / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source / name, dest)
        control = check(root, demos, extended)
        count = 0

        def reject(name, change):
            nonlocal count
            file = root / name
            orig = file.read_bytes()
            if change is None:
                file.unlink()
            elif name.endswith(".json"):
                data = value(file)
                change(data)
                file.write_text(json.dumps(data), encoding="utf8")
            else:
                before, after = change
                require(before in orig, "absent test token")
                file.write_bytes(orig.replace(before, after, 1))
            try:
                check(root, demos, extended)
            except (OSError, ValueError, KeyError, IndexError):
                count += 1
            else:
                raise AssertionError("accepted damaged " + name)
            finally:
                file.write_bytes(orig)

        reject("database-check.json", lambda d: d["design"]["after"].update(expng=1))
        reject(
            "tee-recovery.json", lambda d: d["primary"]["local_targets"][0].update(actual_cref="24384/26749")
        )
        reject("nozzle-commit.json", lambda d: d["commit"]["written"].update(sesno=1215))
        reject("nozzle-recovery.json", lambda d: d["peers"][0]["targets"].pop())
        reject("tee-24384-26751.json", lambda d: d["databases"][0].update(entries=0))
        reject("recheck-Extended/attributes.log", (b"Ref =24384/26751", b"Ref =24384/26749"))
        reject("recheck-Extended/attributes.log", (b"Href /IO-TEE-65/B1/T1", b"Href Nulref"))
        reject("recheck-Nozzle/attributes.log", (b"Ref =24381/57710", b"Ref =24381/57713"))
        reject("recheck-Elbow/attributes.log", (b"PIPE-EXPORTED", b"ABORTED"))
        reject("recheck-Valve/check.log", (b"CHECK-DONE", b"CHECK-DONE\nA 10"))
        reject("recheck-Straight/pipe.rvm", None)
        reject("recheck-Extended/tee.rvm", (b"/IO-TEE-65", b"/IO-TEE-66"))
        require(check(root, demos, extended) == control, "test failed to restore controls")
        print(f"PASS {count} combined evidence refusals")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("root", "demos", "extended"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    test(args.root, args.demos, args.extended)
