"""Exercise the offline extended equipment verifier on a disposable evidence copy."""
import argparse
import json
from pathlib import Path
import shutil
import tempfile

from verify_primitive_evidence import audit, checked, read, require


def exercise(source):
    expected = audit(source)
    require(expected["strict"] == 5, "the control must pass strict comparison")
    temp = checked(Path(tempfile.gettempdir()).resolve())
    if temp.drive:
        require(temp.drive.upper() != "C:", "use a non-system test directory")
    with tempfile.TemporaryDirectory(dir=temp) as folder:
        root = Path(folder)
        for file in source.rglob("*"):
            if not file.is_file():
                continue
            relative = file.relative_to(source)
            if ("AvevaMarineSample" in relative.parts or file.suffix not in (".log", ".mac", ".json", ".jsonl", ".err")
                    or file.name.startswith("plan-")):
                continue
            dest = root / relative
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(checked(file), dest)
        require(audit(root) == expected, "relocated control")
        rejected = []

        def reject(name, paths, edit=None):
            original = {root / path: (root / path).read_bytes() for path in paths}
            try:
                for path, content in original.items():
                    if edit is None:
                        path.unlink()
                    elif path.suffix == ".json":
                        data = read(path)
                        edit(data)
                        require(data != json.loads(content), f"ineffective change {name}")
                        path.write_text(json.dumps(data), encoding="utf-8")
                    else:
                        changed = edit(content)
                        require(changed != content, f"ineffective change {name}")
                        path.write_bytes(changed)
                try:
                    result = audit(root)
                except (ValueError, OSError, KeyError, IndexError, TypeError):
                    rejected.append(name)
                    return
                raise AssertionError(f"accepted {name}: {result}")
            finally:
                for path, content in original.items():
                    path.write_bytes(content)

        def replace_field(name, value):
            return lambda obj: next(a for a in obj["attributes"] if a["name"] == name).update(value=value)

        p = "primitives/"
        reject("missing step", [p + "results.json"], lambda rows: rows.pop())
        reject("stale preview", [p + "resize/preview.json"], lambda data: data["source"].update(session=1220))
        reject("wrong receipt", [p + "rotate/commit.json"], lambda data: data.update(session=1226))
        reject("missing backup", [p + "position/verified.json"], lambda data: data.update(backup_valid=False))
        reject("replay", [p + "create/verified.json"], lambda data: data.update(replay_allowed=True))
        reject("runtime changed", [p + "inputs.json"], lambda data: data[5].update(Hash="0" * 64))
        reject("missing scope", [p + "create/diff.json"], lambda data: data["summary"]["scopes"].pop("page1"))
        reject("wrong table", [p + "create/diff.json"],
               lambda data: data["content"]["table"]["compared"].pop())
        reject("different base", [p + "resize/diff.json"], lambda data: data["content"].update(base_session=1219))
        reject("contradictory verdict", [p + "remove/diff.json"], lambda data: data["summary"].update({"pass": False}))
        reject("wrong input", [p + "rotate/diff.json"], lambda data: data.update(input_a=data["input_b"]))
        reject("wrong previous page", [p + "readback/native-sessions.json"],
               lambda data: data["sessions"][0].update(previous_page=1))
        reject("exit session", [p + "readback/writer-sessions.json"],
               lambda data: data["sessions"][2].update(reason=15))
        reject("wrong continuation", [p + "readback/native-rotate.json"], replace_field("DESC", "CHECK-create"))
        reject("missing history", [p + "history/native-create-SNOU.json"])
        reject("mislabelled history", [p + "history/writer-position-RTOR.json"],
               lambda data: data.update(selected_session_number=1225))
        for step, shape, attr, value in [
            ("resize", "BOX", "XLEN", 40), ("rotate", "CYLI", "ORI", [0, 0, 0]),
            ("position", "CONE", "POS", [0, 0, 0]), ("rotate", "DISH", "HEIG", 41),
        ]:
            copies = [p + step + "/" + side + "-" + shape + ".json" for side in ("writer", "native")]
            copies += [p + "history/" + side + "-" + step + "-" + shape + ".json" for side in ("writer", "native")]
            reject("both sides " + attr, copies, replace_field(attr, value))
        reject("wrong removal", [p + "remove/native-PYRA.err"], lambda raw: raw.replace(b"RefNo(", b"RefNo(9"))
        reject("no native save", ["native/primitives-remove/run.mac"], lambda raw: raw.replace(b"SAVEWORK", b"Q REFNO"))
        reject("altered native orientation", ["native/primitives-rotate/run.mac"],
               lambda raw: raw.replace(b"Y IS W", b"Y IS E"))
        reject("wrong readback direction", ["native/primitives-resume-position/attributes.log"],
               lambda raw: raw.replace(b"Position E 300mm", b"Position W 300mm"))
        reject("wrong native noun", ["writer/primitives-resume-rotate/attributes.log"],
               lambda raw: raw.replace(b"Type CYLI", b"Type CONE"))
        reject("failed native run", ["writer/primitives-resume-create/runtime.jsonl"],
               lambda raw: raw + b'{"exit":125}\n')
        reject("missing marker", ["native/primitives-resume-rotate/attributes.log"],
               lambda raw: raw.replace(b"PRIMITIVES-", b"WRONG-"))
        log, = (root / "primitives/resize").glob("*/journal.jsonl")
        reject("truncated journal", [log.relative_to(root)], lambda raw: raw[:-1])
        require(audit(root) == expected, "restored control")
        return {"control": expected, "rejected": rejected, "count": len(rejected)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    print(json.dumps(exercise(parser.parse_args().root), indent=2))
