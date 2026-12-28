"""Verify a one-save DN65 nozzle reconnection on independent AMS projects."""

import argparse
import json
import math
import re
from pathlib import Path

from compare_demo_pipe import require
from compare_equipment import (
    BRANCH,
    PORTS,
    PAIRED,
    route_data,
    check_exports,
    nozzle_names,
    position,
)
from verify_pipe_evidence import check_session, check_strict_details, value

SIDES = ("native", "writer")
BRANCH_REF = "24384/26732"


def nozzle_ids(end):
    return [int(target.split("/")[1]) for target in route_data(end)[0]]


def files(end="tail"):
    yield from (
        "preview.json",
        "commit.json",
        "repeat.json",
        "repeat.log",
        "recovery.json",
        "refused.json",
        "source.json",
        "design.json",
        "peer.json",
        "native/change/attributes.log",
        "integrity.json",
    )
    for side in SIDES:
        for name in PAIRED:
            yield f"{side}/{name}"
        for n in nozzle_ids(end):
            for when in ("before", "after"):
                yield f"{side}/{when}-{n}.json"


def digest(s):
    return isinstance(s, str) and re.fullmatch(r"[0-9A-Fa-f]{64}", s) and len(set(s.lower())) > 1


def verify_reports(root, end):
    targets, ports, _ = route_data(end)
    head = end.startswith("head")
    changed = 0 if head else 1
    member = "24384/26733" if head else "24384/26736"
    member_pos = (7528.578337, 12657.440598, -5246.8) if head else (7528.578337, -12872.553871, -5246.8)
    adjacent = None
    if end.endswith("-offset"):
        y = 11890.263480 if head else -12442.705664
        member_pos = (7528.578337, y, -5246.8)
        adjacent = "24384/26734" if head else "24384/26735"

    def check_adjacent(d):
        item = d.get("adjacent_move")
        if adjacent is None:
            require(item is None, "unexpected second elbow")
        else:
            require(
                isinstance(item, dict)
                and item["refno"] == adjacent
                and math.dist(item["position_mm"], (7528.578337, y, -2200)) < 1e-6,
                "wrong adjacent move",
            )

    preview = value(root / "preview.json")
    commit = value(root / "commit.json")
    require(
        preview["dry_run"] is True
        and preview["commit"] is None
        and preview["peer_commits"] == []
        and commit["dry_run"] is False,
        "wrong commit flags",
    )
    expected = dict(
        kind="reconnect_nozzle",
        branch=BRANCH_REF,
        parent_pipe="24384/26731",
        end="head" if head else "tail",
        old_nozzle=targets[2],
        new_nozzle=targets[changed],
        other_end=targets[1 - changed],
        primary_dbno=8000,
        moved_member=member,
        peer_policy="require-both",
        spatial_policy="require",
        one_way_notices=[],
        error=None,
    )
    for report in [preview, commit]:
        check_adjacent(report)
        require(all(report[k] == v for k, v in expected.items()), "wrong reconnect request")
        for key, point in (
            ("new_position_mm", ports[0 if head else -1]),
            ("old_position_mm", PORTS[0 if head else -1]),
            ("member_position_mm", member_pos),
        ):
            require(math.dist(report[key], point) < 1e-6, "incorrect route position")
        require(
            report["spatial"]["skipped"] == report["spatial"]["unreachable"] == [],
            "incomplete spatial report",
        )
    require(
        all(
            preview[k] == commit[k]
            for k in ("new_position_mm", "old_position_mm", "member_position_mm", "branch_entries")
        ),
        "preview differs",
    )
    (peer,) = commit["peer_commits"]
    require(
        commit["commit"]["previous"]["sesno"] == 1215
        and commit["commit"]["written"]["sesno"] == 1216
        and peer["previous_sesno"] == 524
        and peer["written_sesno"] == 525
        and peer["dbno"] == 7997
        and peer["targets"] == [targets[2], targets[changed]],
        "unexpected publication",
    )
    verification = value(root / "recovery.json")
    require(
        verification["status"] == "verified"
        and verification["operation"] == "reconnect_nozzle"
        and verification["branch"] == BRANCH_REF
        and verification["rollback_failures"] == [],
        "missing recovery",
    )
    primary = verification["primary"]
    check_adjacent(primary)
    (side,) = verification["peers"]
    for db, number, session, sha in (
        (primary, 8000, 1216, commit["primary_appended_sha256"]),
        (side, 7997, 525, peer["appended_sha256"]),
    ):
        require(
            db["dbno"] == number
            and db["status"] == db["session_status"] == db["content_status"] == "matched"
            and digest(sha)
            and db["actual_sha256"] == db["expected_sha256"] == sha
            and db["previous_sesno"] == session - 1
            and db["actual_sesno"] == db["expected_sesno"] == session,
            "bad recovery",
        )
    require(
        primary["href"] == targets[0]
        and primary["tref"] == targets[1]
        and primary["moved_member"] == member
        and primary["written_in_session"] is True
        and primary["actual_parent_pipe"] == "24384/26731"
        and side["phase"] == "committed"
        and side["targets"]
        == [
            dict(target=targets[2], previous_cref=BRANCH_REF, actual_cref=None, status="matched"),
            dict(target=targets[changed], previous_cref=None, actual_cref=BRANCH_REF, status="matched"),
        ],
        "invalid CREF transition",
    )
    refused = value(root / "refused.json")
    require(
        refused["dry_run"] is False
        and refused.get("commit") is None
        and "stale, unchanged or shared endpoint" in refused["error"]["message"],
        "unexpected refusal",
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
        repeat["exit_code"] > 0
        and type(repeat["exit_code"]) is int
        and repeat["before"] == repeat["after"] == evidence["after_commit"]
        and len(repeat["before"]) == 2
        and all(digest(a) and a != b for a, b in zip(repeat["before"], evidence["after_preview"]))
        and "stale, unchanged or shared endpoint" in (root / "repeat.log").read_text(encoding="utf-8-sig"),
        "unsafe replay",
    )


def verify_native(root, end):
    head = end.startswith("head")
    names = nozzle_names(end)
    new, old = names[0 if head else 1], names[2]
    field = "H" if head else "T"
    port = route_data(end)[1][0 if head else -1]
    expected = [
        "BRANCH " + BRANCH,
        field + "ref " + old,
        old,
        "Cref " + BRANCH,
        new,
        "Cref Nulref",
        "BRANCH " + BRANCH,
        "ELBOW " + BRANCH + ("/E1" if head else "/E4"),
        "BRANCH " + BRANCH,
        field + "ref " + new,
        field + "position " + position(port),
        old,
        "Cref Nulref",
        new,
        "Cref " + BRANCH,
        "RECONNECT-DONE",
    ]
    if end.endswith("-offset"):
        expected.insert(8, "ELBOW " + BRANCH + ("/E2" if head else "/E3"))
    lines = (root / "native/change/attributes.log").read_text(encoding="utf-8-sig").splitlines()
    require(lines == expected, "wrong original owner, destination or native change")


def verify_maps(root, end):
    for n in nozzle_ids(end):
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


def check(root, end="tail", *, retain_differences=False):
    targets = route_data(end)[0]
    verify_reports(root, end)
    verify_native(root, end)
    verify_maps(root, end)
    result = check_exports(root, 1216, reconnected=end)
    sessions = {}
    for db, number, suffix in [("design", 1216, "ams8000_0001"), ("peer", 525, "ams7997_0001")]:
        path = root / f"{db}.json"
        sessions[db] = check_session(path, number, retain_differences=retain_differences)
        pair = value(path)
        for side, name in zip(SIDES, ("input_a", "input_b")):
            require(
                pair[name].replace("\\", "/").endswith(f"/{side}/AvevaMarineSample/ams000/{suffix}"),
                "wrong database",
            )
        scopes = pair["summary"]["scopes"]
        check_strict_details(pair)
        if retain_differences and not sessions[db]["pass"]:
            continue
        for key in ("record", "table", "elements", "base", "page1"):
            report = pair["content"][key]
            require(
                report["unexempted_count"] == report["diff_count"] == 0
                and scopes[key]["diffs"] == 0
                and report.get("diffs", []) == [],
                f"{db} {key} differs",
            )
    result.update(sessions=sessions, cleared=targets[2], check_ce=4, unchanged_nozzle_maps=3)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--end", choices=("head", "tail", "head-offset", "tail-offset"), default="tail")
    args = parser.parse_args()
    print(json.dumps(check(args.root, args.end), indent=2))
