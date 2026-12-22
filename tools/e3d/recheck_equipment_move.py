"""Compare a fresh Rust AMS move with archived native sessions. Never start E3D."""

import argparse
from write_evidence import strict_result, obj
from move_first_save import PAIRS, verify as verify_pair
import json
import re
from pathlib import Path
import subprocess
import sys

from test_equipment_move import (
    check_path,
    safe_env,
    space,
    manifest,
    ordinary,
    save,
    db,
)
from verify_equipment_move_evidence import (
    audit,
    read,
    require,
    sha_file,
    same_plan,
    journal,
)
from verify_pipe_evidence import check_session, check_strict_details

SCHEMA = Path(__file__).resolve().parents[2] / "schema/e3d31"
RULES = Path(__file__).with_name("parity_exempt.tsv")


def run(args, codes=(0,)):
    proc = subprocess.run([str(a) for a in args], capture_output=True, timeout=900)
    require(
        proc.returncode in codes,
        f"{args[1]} returned {proc.returncode}: {proc.stderr[-250:]!r} {proc.stdout[-350:]!r}",
    )
    return proc.returncode, json.loads(proc.stdout, object_pairs_hook=obj)


def diff(descriptor, a, b, number):
    return run(
        [
            descriptor,
            "session-diff",
            "--input-a",
            a,
            "--input-b",
            b,
            "--session-a",
            number,
            "--session-b",
            number,
            "--page0",
            "--content",
            "--exempt-file",
            RULES,
        ],
        (0, 1),
    )


def find_session(descriptor, path, number):
    _, table = run([descriptor, "sessions", "--db", path])
    rows = [row for row in table["sessions"] if row["sesno"] == number]
    require(len(rows) == 1, "missing or repeated business session")
    return rows[0]


NATIVE_FIELDS = ("sesno", "previous_page", "page", "end_page", "user", "comment")


def check_native_session(actual, expected, dbno):
    require(
        all(type(actual[k]) is type(expected[k]) and actual[k] == expected[k]
            for k in NATIVE_FIELDS),
        f"DB {dbno} does not match the archived native first SAVEWORK",
    )


def check_first_save_inputs(descriptor, source_files, archive, reference, *, first_save_sha256=None):
    """Reject a Rust output pair or a different project before copying a project."""
    events = read(reference / "events.json")
    bound = any("first_save_sha256" in event for event in events)
    if (bound or first_save_sha256 is not None or (archive / "capture.json").exists()
            or (reference / "first-save-pin.json").exists()):
        require(first_save_sha256 is not None, "supply the independent first-save digest")
        verify_pair(archive, reference, first_save_sha256)
    first = {}
    for n, role, number in PAIRS:
        rows = [r["native"] for r in events if r["db"] == role and r["round"] == 0]
        require(len(rows) == 1, f"missing or ambiguous native first save for DB {n}")
        table = run([descriptor, "sessions", "--db", db(archive, n)])[1]
        sessions = [s for s in table["sessions"] if s["sesno"] == number]
        require(type(table["newest"]) is int and table["newest"] == number and len(sessions) == 1,
                f"DB {n} must end at the original first SAVEWORK")
        first[n] = sessions[0]
        check_native_session(first[n], rows[0], n)

    expected = read(reference / "preview.json")["dependencies"]["files"]
    check_source_files(source_files, expected)
    return first[7997]


def check_source_files(source_files, expected):
    changed = sorted(
        k for k in set(source_files) | set(expected)
        if k not in source_files or k not in expected or source_files[k] != expected[k]["sha256"]
    )
    require(not changed, f"wrong native input snapshot ({len(changed)} files): {changed[:3]}")


def run_case(binary, source, archive, results, work, reference, first_save_sha256=None):
    safe_env()
    for folder in (binary, source, archive, results, work, reference, SCHEMA):
        check_path(folder)
    require(
        not results.exists()
        and results.parent.is_dir()
        and not work.exists()
        and work.parent.is_dir(),
        "new output paths required",
    )
    for path in (binary, source, archive, reference, SCHEMA, Path(__file__).resolve().parents[2]):
        for out in (results, work):
            require(
                not out.is_relative_to(path) and not path.is_relative_to(out),
                "overlapping input and output",
            )
    require(
        not work.is_relative_to(results) and not results.is_relative_to(work),
        "overlapping output trees",
    )
    source_files = manifest(source)
    require(len(source_files) == 2499, "expected the complete prepared AMS fixture")
    space(
        work.parent,
        sum((source / k).stat().st_size for k in source_files) + 256 * 1024**2,
    )
    space(results.parent, 512 * 1024**2)
    writer = binary / "e3d-write.exe"
    descriptor = binary / "e3d-descriptor.exe"
    files = [writer, descriptor, RULES, *[db(archive, n) for n, _, _ in PAIRS]]
    original = [sha_file(p) for p in files]
    first = check_first_save_inputs(descriptor, source_files, archive, reference, first_save_sha256=first_save_sha256)
    results.mkdir()
    _, plan = run(
        [
            writer,
            "project-move-preview",
            "--root",
            source,
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--target",
            "24381/57737",
            "--delta-mm",
            "0 0 50",
            "--schema",
            SCHEMA,
            "--state-dir",
            results / "state",
            "--user",
            first["user"],
            "--comment",
            first["comment"],
        ]
    )
    require(
        plan["status"] == "previewed"
        and plan["in_place"] is False
        and [r["dbno"] for r in plan["databases"]] == [7997, 8000],
        "unexpected plan",
    )
    check_plan(plan, read(reference / "preview.json"))
    save(results / "preview.json", plan)
    _, receipt = run(
        [
            writer,
            "project-move-copy",
            "--root",
            source,
            "--plan",
            plan["plan"],
            "--output",
            work,
        ]
    )
    save(results / "commit.json", receipt)
    require(
        receipt["copy"] is True
        and receipt["status"] == "verified"
        and ordinary(receipt["output"]) == work,
        "bad publication",
    )
    _, recovery = run(
        [
            descriptor,
            "verify-recovery",
            "--root",
            work,
            "--journal",
            receipt["journal"],
            "--schema",
            SCHEMA,
        ]
    )
    save(results / "recovery.json", recovery)
    require(
        recovery["status"] == "verified" and recovery["finalised"] is True,
        "unverified recovery",
    )
    before = manifest(work)
    require(
        set(source_files) == set(before)
        and {k for k, v in before.items() if v != source_files[k]}
        == {str(db(work, n).relative_to(work)) for n, _, _ in PAIRS},
        "copy inventory changed",
    )
    data = []
    for n, role, number in PAIRS:
        ref = db(archive, n)
        ours = db(work, n)
        base = find_session(descriptor, db(source, n), number - 1)
        native = find_session(descriptor, ref, number)
        current = find_session(descriptor, ours, number)
        require(
            native["previous_page"] == current["previous_page"] == base["page"]
            and current["user"] == native["user"]
            and current["comment"] == native["comment"],
            "business metadata or parent mismatch",
        )
        rc, report = diff(descriptor, ref, ours, number)
        save(results / f"{role}.json", report)
        data.append(
            {
                "dbno": n,
                "session": number,
                "native": native,
                "current": current,
                "original_page": base["page"],
                "native_sha256": sha_file(ref),
                "published_sha256": sha_file(ours),
                "exit": rc,
            }
        )
    require(
        manifest(work) == before
        and manifest(source) == source_files
        and original == [sha_file(p) for p in files],
        "input drift",
    )
    meta = {
        "format": "equipment-archive-comparison/1",
        "fresh_native": False,
        "archive_stage": "first-save",
        "events": data,
        "input_count": len(source_files),
        "writer": original[0],
        "descriptor": original[1],
        "rules": original[2],
    }
    if first_save_sha256 is not None:
        verify_pair(archive, reference, first_save_sha256)
        meta["first_save_sha256"] = first_save_sha256
    save(results / "comparison.json", meta)
    return meta


def check_plan(preview, old_plan):
    require(
        preview["status"] == "previewed"
        and preview["dependencies"] == old_plan["dependencies"]
        and same_plan(preview["databases"], old_plan["databases"]),
        "not the same baseline or edit",
    )


def verify(result, reference, *, first_save_sha256=None, archive=None):
    """Cross-check the immutable captures without opening any recorded path."""
    historical = audit(reference, first_save_sha256=first_save_sha256, archive=archive)
    meta = read(result / "comparison.json")
    require(
        meta["format"] == "equipment-archive-comparison/1"
        and meta["fresh_native"] is False
        and meta["archive_stage"] == "first-save"
        and meta["input_count"] == 2499
        and meta["rules"] == sha_file(RULES)
        and len(meta["events"]) == 2
        and all(
            re.fullmatch(r"[0-9a-f]{64}", meta[k]) for k in ("writer", "descriptor")
        ),
        "wrong comparison provenance",
    )
    old = read(reference / "events.json")
    bound = [event.get("first_save_sha256") for event in old if event["round"] == 0]
    if (any("first_save_sha256" in event for event in old) or "first_save_sha256" in meta
            or first_save_sha256 is not None or (reference / "first-save-pin.json").exists()):
        require(isinstance(first_save_sha256, str) and re.fullmatch("[0-9a-f]{64}", first_save_sha256)
                and bound == [first_save_sha256] * 2 and meta.get("first_save_sha256") == first_save_sha256,
                "unbound or mismatched first-save receipt")
        rows = historical["first_save_files"]
        require(rows is not None, "first-save files were not verified")
        require([item["native_sha256"] for item in meta["events"]] == [item["sha256"] for item in rows],
                "native comparison inputs differ from the first-save originals")
    old_plan = read(reference / "preview.json")
    preview = read(result / "preview.json")
    check_plan(preview, old_plan)

    first = {}
    journal(result, history=first)
    receipt = read(result / "commit.json")
    pairs = []
    for index, (n, role, number) in enumerate(PAIRS):
        event = meta["events"][index]
        native = next(r["native"] for r in old if r["db"] == role and r["round"] == 0)
        report = read(result / f"{role}.json")
        verdict = check_session(result / f"{role}.json", number)
        check_strict_details(report)
        require(strict_result(report, number, f"move/{n}/{number}") == verdict["pass"],
                "inconsistent seven-domain verdict")
        source, staged = first[n]
        writer = event["current"]
        check_native_session(event["native"], native, n)
        require(
            re.fullmatch(r"[0-9a-f]{64}", event["native_sha256"])
            and event["dbno"] == n
            and event["session"] == number
            and event["exit"] == int(not verdict["pass"])
            and event["published_sha256"] == receipt["databases"][index]["sha256"]
            and writer["sesno"] == native["sesno"] == number
            and writer["previous_page"]
            == native["previous_page"]
            == event["original_page"]
            == source["page"]
            and writer["page"] == staged["page"] == report["session_page_b"]
            and writer["end_page"] == staged["end"]
            and native["page"] == report["session_page_a"]
            and writer["user"] == native["user"]
            and writer["comment"] == native["comment"],
            "mismatched session or input",
        )
        require(
            type(report["content"].get("base_session")) is int
            and report["content"]["base_session"] == number - 2
            and all(d["word"] != 1 for d in report["session"]["diffs"]),
            "invalid common base or previous pointer",
        )
        for key in ("elements", "record", "page1", "table", "base"):
            detail = report["content"][key]
            scope = report["summary"]["scopes"][key]
            require(
                detail["diff_count"] == scope["diffs"]
                and detail["unexempted_count"] == scope["unexempted"]
                and (key == "base" or len(detail["diffs"]) == scope["diffs"]),
                "missing content detail",
            )
        require(
            {"CLAIM", "SPAMAP"}
            <= {e["table"] for e in report["content"]["table"]["compared"]},
            "missing tables",
        )
        pairs.append({"dbno": n, **verdict})
    return {
        "fresh_native": False,
        "first_save": pairs,
        "strict": sum(p["pass"] for p in pairs),
        "historical_strict": historical["strict"],
        "historical_previous_pages": historical["previous_page_differences"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--reference", type=Path, required=True, help="original evidence folder"
    )
    parser.add_argument("--results", type=Path, required=True)
    parser.add_argument("--first-save-sha256", help="original digest printed before the first export")
    for name in ("bin", "source", "archive", "work"):
        parser.add_argument("--" + name, type=Path)
    opts = parser.parse_args()
    opts.reference = opts.reference.absolute()
    try:
        capture = any((opts.bin, opts.source, opts.work))
        archive = opts.archive.absolute() if opts.archive else None
        if capture:
            require(all((opts.bin, opts.source, archive, opts.work)),
                    "supply all four input/output arguments for capture")
            # Older, unpinned captures still use the archive for the comparison only.
            audit(opts.reference, first_save_sha256=opts.first_save_sha256,
                  archive=archive if opts.first_save_sha256 is not None else None)
            run_case(opts.bin, opts.source, archive, opts.results, opts.work, opts.reference, opts.first_save_sha256)
        elif archive is not None:
            require(opts.first_save_sha256 is not None, "detached verification needs --first-save-sha256")
        summary = verify(opts.results, opts.reference, first_save_sha256=opts.first_save_sha256,
                         archive=archive if opts.first_save_sha256 is not None else None)
        print(json.dumps(summary, indent=2))
        return 0 if summary["strict"] == 2 else 1
    except (
        ValueError,
        AttributeError,
        KeyError,
        OSError,
        TypeError,
        IndexError,
        RuntimeError,
        subprocess.SubprocessError,
    ) as e:
        print("UNJUDGED", e, file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
