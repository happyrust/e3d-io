"""Verify a one-save DN65 tail reconnection on independent AMS projects."""

import argparse
import json
import math
import re
from pathlib import Path

from compare_demo_pipe import require
from compare_equipment import (
    BRANCH,
    LOWER_PORTS,
    PAIRED,
    RECONNECTED,
    check_exports,
    nozzle_names,
    position,
)
from verify_pipe_evidence import check_session, value

SIDES = ("native", "writer")
BRANCH_REF = "24384/26732"
NOZZLES = (57710, 57801, 57803)


def files():
    yield from (
        "preview.json",
        "commit.json",
        "repeat.json",
        "repeat.log",
        "source.json",
        "design.json",
        "peer.json",
        "native/change/attributes.log",
        "integrity.json",
    )
    for side in SIDES:
        for name in PAIRED:
            yield f"{side}/{name}"
        for n in NOZZLES:
            for when in ("before", "after"):
                yield f"{side}/{when}-{n}.json"


def digest(s):
    return isinstance(s, str) and re.fullmatch(r"[0-9A-Fa-f]{64}", s) and len(set(s.lower())) > 1


def verify_reports(root):
    preview = value(root / "preview.json")
    commit = value(root / "commit.json")
    require(preview["dry_run"] is True and commit["dry_run"] is False, "wrong commit flags")
    fields = dict(
        branch=BRANCH_REF,
        head=RECONNECTED[0],
        old=RECONNECTED[2],
        new=RECONNECTED[1],
        design_session=1216,
        peer_session=525,
    )
    require(all(commit[k] == v for k, v in fields.items()), "wrong reconnection")
    for k, point in [("tail_mm", LOWER_PORTS[-1]), ("elbow_mm", (7528.578337, -12872.553871, -5246.8))]:
        require(math.dist(commit[k], point) < 1e-6, "bad position")
    added = ("primary_appended_sha256", "peer_appended_sha256")
    require(
        all(digest(commit[k]) for k in added) and commit[added[0]] != commit[added[1]],
        "missing distinct appended digests",
    )
    require(
        {k: v for k, v in commit.items() if k not in added} == {**preview, "dry_run": False}
        and set(preview) == set(fields) | {"dry_run", "tail_mm", "elbow_mm"},
        "preview differs",
    )

    initial = value(root / "source.json")
    evidence = value(root / "integrity.json")
    require(
        set(initial) == {f"{s}-{db}" for s in SIDES for db in ("design", "peer")}
        and all(digest(x) for x in initial.values())
        and evidence["original_after"] == initial == evidence["copied"],
        "source or copy changed",
    )
    require(
        evidence["after_preview"] == [initial["writer-design"], initial["writer-peer"]], "preview changed DB"
    )
    repeat = value(root / "repeat.json")
    require(
        repeat["exit_code"] == 1
        and type(repeat["exit_code"]) is int
        and repeat["before"] == repeat["after"] == evidence["after_commit"]
        and len(repeat["before"]) == 2
        and all(digest(a) and a != b for a, b in zip(repeat["before"], evidence["after_preview"]))
        and (root / "repeat.log").read_text(encoding="utf-8-sig").strip()
        == 'Error: "expected pristine sessions 1215/524"',
        "unsafe replay",
    )


def verify_native(root):
    _, new, old = nozzle_names(True)
    expected = [
        "BRANCH " + BRANCH,
        "Tref " + old,
        old,
        "Cref " + BRANCH,
        new,
        "Cref Nulref",
        "BRANCH " + BRANCH,
        "ELBOW " + BRANCH + "/E4",
        "BRANCH " + BRANCH,
        "Tref " + new,
        "Tposition " + position(LOWER_PORTS[-1]),
        old,
        "Cref Nulref",
        new,
        "Cref " + BRANCH,
        "RECONNECT-DONE",
    ]
    lines = (root / "native/change/attributes.log").read_text(encoding="utf-8-sig").splitlines()
    require(lines == expected, "wrong original owner, destination or native change")


def verify_maps(root):
    for n in NOZZLES:
        baseline = None
        for side in SIDES:
            for when, session in [("before", 524), ("after", 525)]:
                raw = value(root / side / f"{when}-{n}.json")
                (entry,) = raw["entries"]
                require(
                    raw["refno"] == f"24381/{n}"
                    and raw["sesno"] == session
                    and raw["db"]
                    .replace("\\", "/")
                    .endswith(f"/{side}/AvevaMarineSample/ams000/ams7997_0001")
                    and len(entry) == 11
                    and entry[1:4] == [24381, n, 0]
                    and all(type(x) is int for x in entry),
                    "wrong nozzle map",
                )
                if baseline is None:
                    baseline = raw["entries"]
                require(raw["entries"] == baseline, "nozzle geometry changed")


def check(root):
    verify_reports(root)
    verify_native(root)
    verify_maps(root)
    result = check_exports(root, 1216, reconnected=True)
    sessions = {}
    for db, number, suffix in [("design", 1216, "ams8000_0001"), ("peer", 525, "ams7997_0001")]:
        path = root / f"{db}.json"
        sessions[db] = check_session(path, number)
        pair = value(path)
        for side, name in zip(SIDES, ("input_a", "input_b")):
            require(
                pair[name].replace("\\", "/").endswith(f"/{side}/AvevaMarineSample/ams000/{suffix}"),
                "wrong database",
            )
        scopes = pair["summary"]["scopes"]
        for key in ("record", "table", "elements", "base", "page1"):
            report = pair["content"][key]
            require(
                report["unexempted_count"] == report["diff_count"] == 0
                and scopes[key]["diffs"] == 0
                and report.get("diffs", []) == [],
                f"{db} {key} differs",
            )
        for key in ("session", "page0"):
            details = pair[key]
            words = [d["word"] for d in details["diffs"]]
            require(
                len(set(words)) == len(words)
                and len(set(details["unexempted"])) == len(details["unexempted"])
                and set(details["unexempted"]) <= set(words)
                and len(details["diffs"]) == scopes[key]["diffs"]
                and len(details["unexempted"]) == scopes[key]["unexempted"],
                "missing strict evidence",
            )
    result.update(sessions=sessions, cleared=RECONNECTED[2], check_ce=4, unchanged_nozzle_maps=3)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    print(json.dumps(check(parser.parse_args().root), indent=2))
