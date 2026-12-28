"""Recheck the read-only part of S03 and the S04 history at session 1198.

A retained session is sufficient for reading. It cannot stand in for the
untouched database that S03 must edit, or for either binding's acceptance run.
"""
import argparse
import json
import mmap
import os
import re
import struct
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools/mission"), str(ROOT / "tools/e3d")]
from write_candidate import digest, local
from write_evidence import document_hash, load, obj, require
from write_history_pages import claim_path
from write_session_pages import PAGE, check_row, descriptor, session, split_allocation
from prepare_write_1214 import DB_HASH as LOCAL_MARINE


# The two original SDK goldens and the frozen Marine database are independent
# of the tested reader. The phase3 write fixture stops before session 1198.
GOLDENS = {
    "S03-write-transaction.json": "ddfa955a5738b0840fff98e69a7af8d613c0b0334fec8e37baf7d256b3d51234",
    "S04-session-changes.json": "924e32c5e81320466fa5d23c9755ab6d49e938ef1fddba55d70a682413a0fd48",
}
MARINE = "b866295a5ecca16c3114d508143ffeb34c7e6473eacb4b0b7bceb5bd14b3cd56"
END = 1198
LOCAL_EQUIPMENT = "ba4bc54924b3f36ba1293600600dfabbc9285f91c20e8c66239c44cac7e065d7"
MOVE_TARGETS = {"24381/57737": "EQUI", "24381/57710": "NOZZ", "24381/57801": "NOZZ"}


def check_reads(history, element, delta, steps, s03, s04):
    chain = history["sessions"]
    require(type(history["newest"]) is int and history["newest"] == 1214, "unexpected frozen head")
    require(history["db_num"] == 8000 and history["db_type"] == "DESI"
            and history["oldest"] == 1 and history["retained"] == 1214,
            "inconsistent Marine database or history length")
    numbers = [s["sesno"] for s in chain]
    require(all(type(n) is int for n in numbers) and numbers == list(range(1214, 0, -1)),
            "missing or repeated retained session")
    require(s03["receipt_sessions"] == [END, END + 1] and element["selected_session_number"] == END
            and element["refno"]["display"] == "24384/24873" and element["noun_name"] == "EQUI",
            "wrong S03 element or session")
    for key, value in (("NAME", "/1-CAM-043-BC"), ("POS", s03["old_snapshot_pos"])):
        values = [a["value"] for a in element["attributes"] if a["name"] == key]
        require(document_hash(values) == document_hash([value]), f"unexpected S03 {key}")

    def counts(row, start):
        require(row["from"]["sesno"] == start and row["to"]["sesno"] == start + 1,
                "wrong diff interval")
        tally = {k: row["tally"][k] for k in ("inserted", "modified", "deleted")}
        require(row["changes_total"] == sum(tally.values()), "inconsistent S04 total")
        return tally

    actual = {
        "session_numbers": [n for n in reversed(numbers) if n <= END],
        "change_counts": counts(delta, END - 1),
        "step_counts": [{"from": n, "to": n + 1, **counts(row, n)}
                        for n, row in enumerate(steps["steps"], END - 5)],
    }
    require(document_hash(actual) == document_hash(s04), "S04 history differs from original golden")
    return {"historical_session": END, "newest": numbers[0], "sessions": len(actual["session_numbers"]),
            "step_counts": actual["step_counts"], "s03_old_position": s03["old_snapshot_pos"],
            "s03_write": "NOT_RUN", "sdk_and_bindings": "NOT_RUN"}


def stable_database(path):
    marker = path.with_name("." + path.name + ".e3dio-pending")
    require(path.is_file() and path.stat().st_nlink == 1 and not os.path.lexists(marker)
            and all(not p.is_symlink() and not getattr(p, "is_junction", lambda: False)()
                    for p in (path, *path.parents)), "linked database or pending operation")


def retained_window(path, history, dbno, first, newest):
    """Follow the physical chain, including metadata saves, without manufacturing an older head."""
    stable_database(path)
    rows = history["sessions"]
    require(all(type(history[k]) is int for k in ("db_num", "newest", "retained", "oldest"))
            and history["db_num"] == dbno and history["db_type"] == "DESI"
            and history["newest"] == history["retained"] == len(rows) == newest
            and history["oldest"] == 1 and 1 < first <= newest
            and all(type(row["sesno"]) is int and row["sesno"] == newest-i for i, row in enumerate(rows)),
            "wrong database or missing retained history")
    result = []
    with path.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        page = descriptor(data, dbno)
        for row in rows[:newest-first+1]:
            current = session(data, page, row["sesno"])
            check_row(row, current)
            base, reason = struct.unpack_from(">2I", data, page * PAGE + 0x7f0)
            require(all(type(row["tail"][k]) is int and row["tail"][k] == v
                        for k, v in (("base_sesno", base), ("reason", reason))),
                    "session tail disagrees with the physical page")
            if result:
                result[-1].update(split_allocation(data, page, current["end_page"], result[-1]["page"]))
            result.append(dict(**current, base_session=base, reason=reason))
            page = current["previous_page"]
    stable_database(path)
    return list(reversed(result))


def intervening_edits(diff, rows):
    """An unchanged final value alone cannot rule out an edit followed by an undo."""
    require(len(diff["steps"]) == len(rows)-1, "incomplete equipment history")
    observed = []
    for i, step in enumerate(diff["steps"]):
        for side, row in zip(("from", "to"), rows[i:i+2]):
            require(all(type(step[side][key]) is int and step[side][key] == row[key]
                        for key in ("sesno", "page")), "wrong equipment interval")
        refs = [change["refno"] for change in step["changes"]]
        require(all(type(step[k]) is int and step[k] == len(refs)
                    for k in ("changes_total", "changes_listed"))
                and len(set(refs)) == len(refs) and not MOVE_TARGETS.keys() & set(refs)
                and all(isinstance(ref, str) and re.fullmatch(r"24381/[1-9][0-9]*", ref) for ref in refs)
                and all(change["kind"] == "modified" for change in step["changes"])
                and all(type(step["tally"][k]) is int and step["tally"][k] == expected
                        for k, expected in (("inserted", 0), ("deleted", 0), ("modified", len(refs)))),
                "incomplete changes or unexpected edit on the equipment route")
        observed.append(refs)
    return observed


def equipment_history(path, run):
    history = run("sessions", source=path)
    rows = retained_window(path, history, 7997, 523, 531)
    edits = intervening_edits(run("diff", "--from", "523", "--to", "531", "--steps", "on",
                                  source=path), rows)
    with path.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        for i, row in enumerate(rows):
            row["claim"] = claim_path(data, row, 7997)
            require(row["claim"]["owner"] == 0 and row["claim"]["session"] == 65,
                    "unexpected equipment CLAIM")
            if i:
                row["modified"] = edits[i-1]
    objects = {}
    for ref, noun in MOVE_TARGETS.items():
        attributes = []
        for number in (523, 531):
            element = run("extract", "--session", str(number), "--refno", ref,
                          "--schema", ROOT / "schema/e3d31", source=path)
            require(element["selected_session_number"] == number and element["refno"]["display"] == ref
                    and element["noun_name"] == noun, "wrong equipment or nozzle")
            attrs = element["attributes"]
            if noun == "NOZZ":
                reverse = [a["value"] for a in attrs if a["name"] == "CREF"]
                require(reverse == [{"display": "0/0", "word0": 0, "word1": 0}], "occupied nozzle")
            else:
                names = [a["value"] for a in attrs if a["name"] == "NAME"]
                require(names == ["/-RX-CCV-002ZK"], "wrong equipment name")
            attributes.append(document_hash(attrs))
        require(attributes[0] == attributes[1], "equipment or nozzle attributes changed")
        objects[ref] = attributes[0]
    return {"db_sha256": LOCAL_EQUIPMENT, "sessions": rows, "attribute_hashes": objects,
            "move_start_523": "NOT_RUN"}


def audit(reader, reader_sha256, db, golden, local_7997=None):
    reader, db, golden = map(local, (reader, db, golden))
    current = local_7997 is not None
    pins = {reader: reader_sha256.lower(), db: LOCAL_MARINE if current else MARINE,
            **{local(golden / name): sha for name, sha in GOLDENS.items()}}
    if current:
        local_7997 = local(local_7997)
        require(db.parent == local_7997.parent and db.name == "ams8000_0001"
                and local_7997.name == "ams7997_0001", "expected the paired local AMS databases")
        pins[local_7997] = LOCAL_EQUIPMENT
    require(len(pins) == (5 if current else 4), "duplicate input")

    def verify():
        stable_database(db)
        if current:
            stable_database(local_7997)
        for path, expected in pins.items():
            require(digest(path) == expected, f"changed or wrong input: {path.name}")

    def run(command, *args, source=db):
        raw = subprocess.check_output([reader, command, "--db", source, *args], timeout=120)
        return json.loads(raw, object_pairs_hook=obj)

    def schema_hash():
        pack = local(ROOT / "schema/e3d31")
        files = {p.relative_to(pack).as_posix(): digest(local(p)) for p in pack.rglob("*") if p.is_file()}
        require(files, "empty schema pack")
        return document_hash(files)

    verify()
    schema = schema_hash()
    history = run("sessions")
    result = check_reads(
        history,
        run("extract", "--session", str(END), "--refno", "24384/24873", "--schema", ROOT / "schema/e3d31"),
        run("diff", "--from", str(END - 1), "--to", str(END)),
        run("diff", "--from", str(END - 5), "--to", str(END), "--steps", "on"),
        *(load(golden / name) for name in GOLDENS),
    )
    if current:
        result.update(scope="LOCAL_ONLY", historical_acceptance="NOT_RUN", native_preflight="NOT_RUN",
                      production_accepted=False, equipment=equipment_history(local_7997, run),
                      physical_8000=retained_window(db, history, 8000, END, 1214))
    verify()
    require(schema_hash() == schema, "schema changed during probe")
    return {"format": "e3d-local-retained/1" if current else "e3d-sdk-retained-reads/1",
            "reader_sha256": pins[reader], "schema_sha256": schema,
            "db_sha256": pins[db], "goldens": GOLDENS, **result}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--reader-sha256", required=True)
    parser.add_argument("--db", type=Path, required=True)
    parser.add_argument("--local-7997", type=Path,
                        help="explicit local-only diagnostic for the pinned 531/1214 pair, not a G1 start")
    parser.add_argument("--golden", type=Path,
                        default=ROOT.parent / "e3d-model/docs/sdk-examples/conformance/golden")
    try:
        print(json.dumps(audit(**vars(parser.parse_args())), indent=2))
    except (OSError, KeyError, ValueError, TypeError, AttributeError, struct.error, OverflowError, RuntimeError, subprocess.SubprocessError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
