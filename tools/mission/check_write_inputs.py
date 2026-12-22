"""Recheck the read-only part of S03 and the S04 history at session 1198.

A retained session is sufficient for reading. It cannot stand in for the
untouched database that S03 must edit, or for either binding's acceptance run.
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/e3d"))
from write_candidate import digest, local
from write_evidence import document_hash, load, obj, require


# The two original SDK goldens and the frozen Marine database are independent
# of the tested reader. The phase3 write fixture stops before session 1198.
GOLDENS = {
    "S03-write-transaction.json": "ddfa955a5738b0840fff98e69a7af8d613c0b0334fec8e37baf7d256b3d51234",
    "S04-session-changes.json": "924e32c5e81320466fa5d23c9755ab6d49e938ef1fddba55d70a682413a0fd48",
}
MARINE = "b866295a5ecca16c3114d508143ffeb34c7e6473eacb4b0b7bceb5bd14b3cd56"
END = 1198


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


def audit(reader, reader_sha256, db, golden):
    reader, db, golden = map(local, (reader, db, golden))
    pins = {reader: reader_sha256.lower(), db: MARINE,
            **{local(golden / name): sha for name, sha in GOLDENS.items()}}
    require(len(pins) == 4, "duplicate input")

    def verify():
        for path, expected in pins.items():
            require(digest(path) == expected, f"changed or wrong input: {path.name}")

    def run(command, *args):
        raw = subprocess.check_output([reader, command, "--db", db, *args], timeout=120)
        return json.loads(raw, object_pairs_hook=obj)

    def schema_hash():
        pack = local(ROOT / "schema/e3d31")
        files = {p.relative_to(pack).as_posix(): digest(local(p)) for p in pack.rglob("*") if p.is_file()}
        require(files, "empty schema pack")
        return document_hash(files)

    verify()
    schema = schema_hash()
    result = check_reads(
        run("sessions"),
        run("extract", "--session", str(END), "--refno", "24384/24873", "--schema", ROOT / "schema/e3d31"),
        run("diff", "--from", str(END - 1), "--to", str(END)),
        run("diff", "--from", str(END - 5), "--to", str(END), "--steps", "on"),
        *(load(golden / name) for name in GOLDENS),
    )
    verify()
    require(schema_hash() == schema, "schema changed during probe")
    return {"format": "e3d-sdk-retained-reads/1", "reader_sha256": pins[reader], "schema_sha256": schema,
            "db_sha256": MARINE, "goldens": GOLDENS, **result}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reader", type=Path, required=True)
    parser.add_argument("--reader-sha256", required=True)
    parser.add_argument("--db", type=Path, required=True)
    parser.add_argument("--golden", type=Path,
                        default=ROOT.parent / "e3d-model/docs/sdk-examples/conformance/golden")
    try:
        print(json.dumps(audit(**vars(parser.parse_args())), indent=2))
    except (OSError, KeyError, ValueError, TypeError, AttributeError, subprocess.SubprocessError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
