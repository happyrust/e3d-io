"""Reject false first-save claims without accessing paths from the captured JSON."""

from pathlib import Path
import argparse
import json
import shutil
import tempfile
from recheck_equipment_move import check_first_save_inputs, verify
from unittest.mock import patch
from verify_equipment_move_evidence import checked, read, require


def check_preflight(result, reference, first_save_sha256=None, archive=None):
    events = read(result / "comparison.json")["events"]
    files = read(reference / "preview.json")["dependencies"]["files"]
    original = {k: v["sha256"] for k, v in files.items()}
    tables = [{"newest": e["session"], "sessions": [e["native"]]} for e in events]

    def probe(inputs, candidates):
        with patch("recheck_equipment_move.run", side_effect=[(0, t) for t in candidates]):
            return check_first_save_inputs(None, inputs, archive or reference / "first-save", reference,
                                           first_save_sha256=first_save_sha256)

    require(probe(original, tables) == events[0]["native"], "first-save control failed")
    bad_files = dict(original)
    bad_files[next(iter(original))] = "0" * 64
    wrong_pair = [dict(t, sessions=[e["current"]]) for t, e in zip(tables, events)]
    rejected = 0
    for inputs, candidates in [
        (bad_files, tables),
        (dict(original, unexpected="0" * 64), tables),
        ({}, tables),
        (original, wrong_pair),
        (original, [dict(tables[0], newest=526), tables[1]]),
        (original, [tables[0], dict(tables[1], sessions=[])]),
        (original, [dict(tables[0], sessions=tables[0]["sessions"] * 2), tables[1]]),
    ]:
        try:
            probe(inputs, candidates)
        except ValueError:
            rejected += 1
        else:
            raise ValueError("accepted mismatched archive or source before publication")
    print(f"PASS {rejected} invalid capture inputs rejected, control unchanged")


def test(result, reference, first_save_sha256=None, archive=None):
    check_preflight(result, reference, first_save_sha256, archive)
    def recheck(path):
        return verify(path, reference, first_save_sha256=first_save_sha256, archive=archive)

    baseline = recheck(result)
    require(
        baseline["strict"] == 2 and baseline["fresh_native"] is False,
        "expected a verified first-save control",
    )
    count = 0
    with tempfile.TemporaryDirectory(prefix="move-first-save-") as tmp:
        copy = Path(tmp)
        for src in result.rglob("*"):
            if src.suffix not in (".json", ".jsonl") or not src.is_file():
                continue
            require(src.stat().st_size < 2**22, "unexpected file")
            dest = copy / src.relative_to(result)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(checked(src), dest)
        require(recheck(copy) == baseline, "copy mismatch")
        rows = read(copy / "peer.json")["content"]["table"]["compared"]
        i = next(j for j, r in enumerate(rows) if r["table"] == "CLAIM")
        cases = [
            ("peer.json", ["content", "table", "compared", i, "entries_b"], rows[i]["entries_b"] + 1),
            ("comparison.json", ["fresh_native"], True),
            ("comparison.json", ["archive_stage"], "after-save"),
            ("comparison.json", ["events", 0, "native", "page"], 9),
            ("comparison.json", ["events", 1, "current", "previous_page"], 8),
            ("comparison.json", ["events", 1, "published_sha256"], "e" * 64),
            ("comparison.json", ["events", 0, "original_page"], 12),
            ("comparison.json", ["events", 0, "exit"], 2),
            ("comparison.json", ["input_count"], 0),
            ("comparison.json", ["rules"], "0" * 64),
            ("preview.json", ["equipment"], "24381/57646"),
            ("commit.json", ["databases", 0, "session"], 3),
            ("recovery.json", ["finalised"], False),
            ("peer.json", ["content", "base_session"], 9),
            ("design.json", ["summary", "pass"], False),
            ("peer.json", ["content", "table", "compared"], []),
            ("design.json", ["session_page_a"], 9),
        ]
        for name, keys, new in cases:
            path = copy / name
            raw = path.read_bytes()
            data = read(path)
            dest = data
            for key in keys[:-1]:
                dest = dest[key]
            require(dest[keys[-1]] != new, "ineffective mutation")
            dest[keys[-1]] = new
            path.write_text(json.dumps(data), encoding="utf-8")
            try:
                recheck(copy)
            except (ValueError, KeyError, IndexError, TypeError, OSError):
                count += 1
            else:
                raise ValueError(f"accepted {name}: {keys}")
            finally:
                path.write_bytes(raw)
        require(recheck(copy) == baseline, "control changed")
    print(f"PASS {count} invalid first-save comparisons rejected, control unchanged")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", type=Path, required=True)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--first-save-sha256")
    parser.add_argument("--archive", type=Path)
    options = parser.parse_args()
    test(options.results.absolute(), options.reference.absolute(), options.first_save_sha256,
         options.archive.absolute() if options.archive else None)
