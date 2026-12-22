"""Reject missing, exchanged or internally inconsistent E3D move captures."""

import argparse
import copy
import json
from pathlib import Path
import tempfile
import shutil
from verify_equipment_move_evidence import audit, checked, read, require


def test(root):
    baseline = audit(root)
    preview = read(root / "preview.json")
    folder = Path("state") / preview["operation_id"]
    count = 0
    # Never follow any absolute path in the report, and never mutate the input.
    with tempfile.TemporaryDirectory(prefix="move-proof-") as tmp:
        work = Path(tmp)
        for path in root.rglob("*"):
            if not path.is_file() or path.suffix.lower() not in (
                ".json",
                ".jsonl",
                ".log",
                ".pid",
                ".mac",
                ".rvm",
            ):
                continue
            rel = path.relative_to(root)
            if len(rel.parts) > 1 and rel.parts[1] in (
                "AvevaMarineSample",
                "SCB",
                "AvevaCatalogue",
            ):
                continue
            require(path.stat().st_size < 8 * 1024 * 1024, "oversized evidence")
            dest = work / rel
            dest.parent.mkdir(exist_ok=True, parents=True)
            shutil.copyfile(checked(path), dest)
        require(audit(work) == baseline, "copy disagrees")

        def reject(paths, transform):
            nonlocal count
            targets = [work / p for p in paths]
            before = [p.read_bytes() for p in targets]
            try:
                for f, data in zip(targets, before):
                    changed = transform(data)
                    require(changed != data, "mutation did nothing")
                    if changed is None:
                        f.unlink()
                    else:
                        f.write_bytes(changed)
                try:
                    audit(work)
                except (
                    ValueError,
                    KeyError,
                    TypeError,
                    OSError,
                    IndexError,
                    AttributeError,
                    OverflowError,
                ):
                    count += 1
                    return
                raise ValueError(f"accepted invalid evidence at {paths}")
            finally:
                for f, data in zip(targets, before):
                    f.write_bytes(data)

        for path in (
            "peer-2.json",
            "native/export-3/pipe.rvm",
            "writer/export-1/check.log",
            "writer/move-3/runtime.jsonl",
            "native/export-1/historical-57737.json",
            "writer/export-0/map-57801.json",
            folder / "journal.jsonl",
            folder / Path(preview["plan"].replace("\\", "/")).name,
        ):
            reject([path], lambda _: None)

        def edit(path, keys, val):
            def change(data):
                obj = json.loads(data)
                target = obj
                for k in keys[:-1]:
                    target = target[k]
                require(
                    type(target[keys[-1]]) is not type(val) or target[keys[-1]] != val,
                    "mutation would not change value",
                )
                target[keys[-1]] = copy.deepcopy(val)
                return json.dumps(obj).encode()

            reject([path], change)

        edit("recovery.json", ["finalised"], False)
        edit("commit.json", ["databases", 1, "sha256"], "a" * 64)
        edit("events.json", [0, "session"], 91)
        edit("events.json", [3, "native", "previous_page"], 0)
        # Even a plausible session number cannot excuse a dangling or
        # misreported previous-page pointer.
        events = read(work / "events.json")
        idx = next(
            i for i, e in enumerate(events) if e["db"] == "peer" and e["round"] == 0
        )
        first = events[idx]
        edit(
            "events.json",
            [idx, "writer", "previous_page"],
            first["writer"]["previous_page"] - 1,
        )
        edit(
            "events.json",
            [idx, "native", "previous_page"],
            first["native"]["previous_page"] - 1,
        )
        edit("events.json", [idx, "native", "end_page"], first["native"]["page"] - 1)
        edit("events.json", [idx, "writer", "end_page"], first["writer"]["page"] + 1)
        edit("events.json", [idx, "strict"], False if first["strict"] == 0 else True)
        edit("peer-0.json", ["content", "base_session"], 0)
        for change in baseline["previous_page_differences"]:
            if change["dbno"] != 7997:
                continue
            path = f"peer-{change['session'] - 525}.json"
            diff = read(work / path)
            index = next(
                i for i, d in enumerate(diff["session"]["diffs"]) if d["word"] == 1
            )
            edit(path, ["session", "diffs", index, "a"], change["writer"])
            edit(path, ["session", "diffs", index, "b"], change["native"])
            edit(path, ["session", "diffs", index, "word"], True)

            def mask(data):
                d = json.loads(data)
                d["session"]["unexempted"].remove(1)
                d["summary"]["scopes"]["session"]["unexempted"] -= 1
                d["summary"]["pass"] = all(
                    not x["unexempted"] for x in d["summary"]["scopes"].values()
                )
                return json.dumps(d).encode()

            reject([path], mask)
        edit("peer-0.json", ["summary", "scopes", "record", "diffs"], 1000)
        edit("design-0.json", ["content", "table", "compared"], [])
        rows = read(root / "peer-0.json")["content"]["table"]["compared"]
        i = next(j for j, r in enumerate(rows) if r["table"] == "CLAIM")
        edit("peer-0.json", ["content", "table", "compared", i, "entries_b"], rows[i]["entries_b"] + 1)
        edit(
            "native/export-2/spatial.json",
            ["databases", 0, "branch", "tube", "waiting"],
            5,
        )
        edit("writer/export-3/57801.json", ["selected_session_number"], 1)
        edit("writer/export-2/map-57801.json", ["entries"], [])
        edit(
            "native/export-0/states.json", ["after", 0, "sha256_except_expng"], "d" * 64
        )
        reject([folder / "journal.jsonl"], lambda b: b[:-2])
        reject(["native/move-0/run.mac"], lambda b: b.replace(b"SAVEWORK", b"NO-SAVE"))
        reject(
            ["writer/move-2/runtime.jsonl"],
            lambda b: b.replace(b"core.dll", b"altered.dll"),
        )
        reject(
            [f"{side}/export-1/check.log" for side in ("native", "writer")],
            lambda b: b.replace(b"NO DATA INCONSISTENCIES", b"D400 SHORT TUBE"),
        )
        reject(
            [f"{side}/export-2/attributes.log" for side in ("native", "writer")],
            lambda b: b.replace(b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"),
        )
        reject(
            [f"{side}/export-0/pipe.rvm" for side in ("native", "writer")],
            lambda b: b[: len(b) // 2],
        )
        reject(
            [f"{side}/export-3/57737.json" for side in ("native", "writer")],
            lambda b: b.replace(b"596.16", b"696.16"),
        )
        reject(
            ["native/move-0/runtime.jsonl"],
            lambda b: b.replace(b'"pid":', b'"pid":0,"pid":', 1),
        )
        reject(
            [folder / "journal.jsonl"],
            lambda b: b.replace(b'"item":', b'"item":{},"item":', 1),
        )
        require(audit(work) == baseline, "unexpected residual edit")
    print(f"PASS {count} bad evidence sets rejected, control unchanged")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    test(parser.parse_args().root)
