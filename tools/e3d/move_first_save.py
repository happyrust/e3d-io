"""Retain the original two native AMS files before any export or continuation."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

from copy_project_compressed import check_path
from write_evidence import document_hash, load, require
from write_session_pages import allocation, descriptor, session, check_row
from write_history_pages import transition


PAIRS = ((7997, "peer", 525), (8000, "design", 1216))
CONTEXT = ("pins.json", "inputs.json", "native/move-0/runtime.jsonl",
           "native/move-0/tty.pid", "native/move-0/run.mac", "native/move-0/attributes.log")


def relative(dbno):
    return Path("AvevaMarineSample") / "ams000" / f"ams{dbno}_0001"


def regular(path):
    check_path(path)
    require(path.is_file() and path.stat().st_nlink == 1, f"missing or linked {path.name}")
    return path


def digest(path):
    with regular(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def physical(path, dbno, number, *, detailed=True):
    data = regular(path).read_bytes()
    head = session(data, descriptor(data, dbno), number)
    previous = session(data, head["previous_page"], number - 1)
    require(previous["end_page"] < head["page"], "overlapping original session")
    details = transition(data, dbno, head, previous) if detailed else {}
    if detailed:
        require(details["claim"]["session"] == number, "stale first-save target CLAIM")
    return dict(dbno=dbno, sha256=hashlib.sha256(data).hexdigest(), size=len(data), **details,
                head=head, prior_page=previous["page"],
                **allocation(data, previous["page"], head["page"]))


def context(root):
    return {name: digest(root / name) for name in CONTEXT}


def check_capture_window(root):
    require(not any(os.path.lexists(root / "native" / sub) for sub in ("export-0", "move-1")),
            "first-save capture must precede export and continuation")
    for n, _, _ in PAIRS:
        marker = relative(n).with_name(f".ams{n}_0001.e3dio-pending")
        require(not os.path.lexists(root / "native" / marker), "unresolved first-save participant")


def check_live_pair(root, rows):
    check_capture_window(root)
    for row, (n, _, _) in zip(rows, PAIRS, strict=True):
        require(digest(root / "native" / relative(n)) == row["sha256"],
                f"DB {n} changed before first export")
    check_capture_window(root)


def capture(root):
    from verify_equipment_move_evidence import move_log

    check_path(root)
    dst = root / "first-save"
    require(not os.path.lexists(dst), "first-save archive already exists")
    check_capture_window(root)
    before = context(root)
    pins = [row["Hash"].lower() for row in load(root / "pins.json")]
    require(len(pins) == 8 and all(len(pin) == 64 and set(pin) <= set("0123456789abcdef") for pin in pins),
            "wrong move runtime pins")
    move_log(root / "native/move-0", 0, pins, set())
    sources = {n: regular(root / "native" / relative(n)) for n, _, _ in PAIRS}
    require(shutil.disk_usage(root).free > sum(p.stat().st_size for p in sources.values()) + 128 * 2**20,
            "insufficient space for both original databases")
    original = {n: digest(p) for n, p in sources.items()}
    # Windows directory rename is no-replace. Publish only after both copies,
    # their source bytes and the evidence collected before the move agree.
    with tempfile.TemporaryDirectory(dir=root, prefix=".first-save-") as tmp:
        stage = Path(tmp) / "pair"
        (stage / relative(7997).parent).mkdir(parents=True)
        rows = []
        for n, _, number in PAIRS:
            target = stage / relative(n)
            with sources[n].open("rb") as src, target.open("xb") as out:
                shutil.copyfileobj(src, out, length=1024 * 1024)
                out.flush()
                os.fsync(out.fileno())
            row = physical(target, n, number)
            require(row["sha256"] == original[n], "changed or incomplete first-save copy")
            rows.append(row)
        require(before == context(root), "capture inputs changed")
        check_live_pair(root, rows)
        record = dict(format="ams-first-save/2", side="native", lift_mm=50,
                      context=before, databases=rows)
        with (stage / "capture.json").open("x", encoding="utf8", newline="\n") as f:
            json.dump(record, f, indent=2, ensure_ascii=False)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        identity = digest(stage / "capture.json")
        check_capture_window(root)
        stage.rename(dst)
    require(digest(dst / "capture.json") == identity, "first-save publication changed")
    for row, (n, _, _) in zip(rows, PAIRS, strict=True):
        require(digest(dst / relative(n)) == row["sha256"], "published first-save bytes changed")
    return identity


def receipt_rows(archive, reference, expected):
    check_path(archive)
    check_path(reference)
    receipt = archive / "capture.json"
    require(digest(receipt) == expected, "wrong first-save receipt digest")
    record = load(receipt)
    pin = reference / "first-save-pin.json"
    if os.path.lexists(pin):
        require(load(regular(pin)) == {"sha256": expected}, "first-save pin disagrees")
    require(record["format"] in ("ams-first-save/1", "ams-first-save/2") and record["side"] == "native"
            and type(record["lift_mm"]) is int and record["lift_mm"] == 50
            and record["context"] == context(reference), "wrong first-save provenance")
    events = load(regular(reference / "events.json"))
    require(type(events) is list, "missing first-save events")
    rows = record["databases"]
    require(type(rows) is list and len(rows) == len(PAIRS), "incomplete first-save pair")
    for row, (n, role, number) in zip(rows, PAIRS):
        require(("claim" in row) == (record["format"] == "ams-first-save/2"),
                "wrong first-save page evidence version")
        matches = [event for event in events if event["db"] == role and event["round"] == 0]
        require(len(matches) == 1, "missing or repeated first-save event")
        event = matches[0]
        require(type(event["round"]) is int and type(event["session"]) is int and event["session"] == number
                and type(event["lift"]) is int and event["lift"] == 50
                and event["first_save_sha256"] == expected, "wrong first-save event")
        require(row["dbno"] == n and row["head"]["sesno"] == number, "wrong archived database")
        require(type(row["head"]) is dict and set(row["head"]) ==
                {"sesno", "page", "previous_page", "index_root", "end_page"},
                "missing first-save session fields")
        check_row(event["native"], row["head"])
    require(digest(receipt) == expected, "first-save receipt changed")
    return rows


def verify(archive, reference, expected):
    recorded = receipt_rows(archive, reference, expected)
    actual = [physical(archive / relative(n), n, number, detailed="claim" in row)
              for row, (n, _, number) in zip(recorded, PAIRS, strict=True)]
    require(document_hash(recorded) == document_hash(actual)
            and digest(archive / "capture.json") == expected, "first-save bytes or page evidence changed")
    return actual


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("capture", "verify"))
    parser.add_argument("root", type=Path)
    parser.add_argument("--sha256")
    parser.add_argument("--archive", type=Path, help="detached first-save directory, for verification only")
    parser.add_argument("--before-export", action="store_true", help="also compare both live inputs")
    args = parser.parse_args()
    try:
        if args.action == "capture":
            require(args.sha256 is None and args.archive is None and not args.before_export,
                    "verification options are not valid at creation")
            print(capture(args.root.absolute()))
        else:
            require(args.sha256, "supply the original first-save SHA-256")
            root = args.root.absolute()
            archive = args.archive.absolute() if args.archive else root / "first-save"
            rows = verify(archive, root, args.sha256)
            if args.before_export:
                check_live_pair(root, rows)
            print(json.dumps(rows, indent=2))
    except (OSError, ValueError, KeyError, TypeError, IndexError, AttributeError, OverflowError) as e:
        print(f"UNJUDGED: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
