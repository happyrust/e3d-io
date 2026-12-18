"""Audit the AMS 120.4 degree nozzle turn and the rejected short tube."""

import argparse
import hashlib
import json
import math
from pathlib import Path

from compare_demo_pipe import require
from compare_equipment import PORTS, CENTRES, PIPE, BRANCH, geometry, position
from verify_pipe_evidence import check_session, check_strict_details, spatial, value
from compare_reconnect import digest

BR = "24384/26732"
OLD = "24381/57802"
NEW = "24381/57717"
HEAD = "24381/57710"
A = "/-RX-CCV-001RF"
B = "/-RX-CCV-002RF"
NOZZLES = [(HEAD, A, 1), (NEW, A, 8), (OLD, B, 2)]
POINTS = PORTS[:5] + [
    (7528.578337, 11725.961190, -2200),
    (7528.578337, 11630.961190, -2295),
    (7528.578337, 11630.961190, -4823.8),
    (7581.701663, 11552.202621, -4918.8),
    (9289.482384, 9020.313581, -4918.8),
]
BENDS = dict(CENTRES, E3=(7528.578337, 11725.961190, -2295), E4=(7581.701663, 11552.202621, -4823.8))
TURN = {
    "old_direction": [0.9980267284282716, 0.0627905195293134, 0.0],
    "new_direction": [-0.5591929034707469, 0.8290375725550416, 0.0],
    "old_orientation_deg": [90, 0, 3.6],
    "orientation_deg": [90, 0, 124],
}
SIDES = ("native", "writer")


def files():
    yield from ("short-input.json", "short-state.json", "short-check.log", "short.json")
    yield from (
        "source.json",
        "integrity.json",
        "preview.json",
        "commit.json",
        "recovery.json",
        "repeat.json",
        "repeat.log",
        "refused.json",
        "design.json",
        "peer.json",
        "native/change/attributes.log",
    )
    for side in SIDES:
        yield side + "/spatial.json"
        for name in ("attributes.log", "check.log", "pipe.rvm", "states.json"):
            yield f"{side}/verified-export/{name}"
        for target, _, _ in NOZZLES:
            for when in ("before", "after"):
                yield f"{side}/{when}-{target.split('/')[1]}.json"


def verify_rotation(turn):
    require(
        set(turn) == set(TURN)
        and all(len(turn[k]) == 3 and math.dist(turn[k], v) < 1e-9 for k, v in TURN.items()),
        "wrong orientation or direction",
    )


def verify_transactions(root):
    source = value(root / "source.json")
    proof = value(root / "integrity.json")
    require(
        set(source) == {f"{s}-{k}" for s in SIDES for k in ("design", "peer")}
        and all(digest(d) for d in source.values())
        and source == proof["copied"] == proof["original_after"],
        "source drift",
    )
    require(
        proof["after_preview"] == [source["writer-design"], source["writer-peer"]], "preview changed project"
    )
    repeat = value(root / "repeat.json")
    require(
        repeat["exit_code"] == 1
        and repeat["after"] == repeat["before"] == proof["after_commit"]
        and len(repeat["before"]) == 2
        and all(digest(d) and d != a for d, a in zip(repeat["before"], proof["after_preview"])),
        "replay modified DB",
    )
    error = "stale, unchanged or shared endpoint"
    require(
        error in value(root / "refused.json")["error"]["message"]
        and error in (root / "repeat.log").read_text(encoding="utf-8-sig"),
        "bad replay evidence",
    )
    plan, commit = (value(root / name) for name in ("preview.json", "commit.json"))
    require(
        plan["dry_run"] is True
        and plan["commit"] is None
        and plan["peer_commits"] == []
        and commit["dry_run"] is False,
        "dry-run flags",
    )
    for item in (plan, commit):
        require(
            item["kind"] == "reconnect_nozzle"
            and item["end"] == "tail"
            and item["branch"] == BR
            and item["old_nozzle"] == OLD
            and item["new_nozzle"] == NEW
            and item["other_end"] == HEAD
            and item["parent_pipe"] == "24384/26731"
            and item["primary_dbno"] == 8000
            and item["moved_member"] == "24384/26736"
            and item["adjacent_move"]["refno"] == "24384/26735"
            and item["error"] is None
            and item["peer_policy"] == "require-both"
            and item["spatial_policy"] == "require"
            and item["one_way_notices"] == item["spatial"]["skipped"] == item["spatial"]["unreachable"] == [],
            "unexpected operation",
        )
        verify_rotation(item["rotation"])
        for actual, expected in (
            (item["new_position_mm"], POINTS[-1]),
            (item["old_position_mm"], (3087.455402, -12722.117436, -5246.8)),
            (item["member_position_mm"], (7528.578337, 11630.961190, -4918.8)),
            (item["adjacent_move"]["position_mm"], (7528.578337, 11630.961190, -2200)),
        ):
            require(math.dist(actual, expected) < 1e-6, "incorrect position")
    require(
        all(
            plan[k] == commit[k]
            for k in ("branch_entries", "rotation", "adjacent_move", "member_position_mm", "new_position_mm")
        ),
        "preview mismatch",
    )
    (peer,) = commit["peer_commits"]
    require(
        peer["targets"] == [OLD, NEW]
        and peer["dbno"] == 7997
        and peer["previous_sesno"] == 525
        and peer["written_sesno"] == 526
        and commit["commit"]["previous"]["sesno"] == 1216
        and commit["commit"]["written"]["sesno"] == 1217,
        "wrong sessions",
    )
    rec = value(root / "recovery.json")
    primary = rec["primary"]
    (other,) = rec["peers"]
    require(
        rec["operation"] == "reconnect_nozzle"
        and rec["status"] == "verified"
        and rec["rollback_failures"] == []
        and rec["branch"] == BR
        and primary["href"] == HEAD
        and primary["tref"] == NEW
        and primary["written_in_session"] is True
        and primary["actual_parent_pipe"] == commit["parent_pipe"]
        and primary["moved_member"] == commit["moved_member"]
        and primary["adjacent_move"] == commit["adjacent_move"]
        and other["phase"] == "committed",
        "bad recovery",
    )
    verify_rotation(primary["rotation"])
    require(
        other["targets"]
        == [
            dict(target=OLD, previous_cref=BR, actual_cref=None, status="matched"),
            dict(target=NEW, previous_cref=None, actual_cref=BR, status="matched"),
        ],
        "wrong CREF history",
    )
    for db, number, session, sha in (
        (primary, 8000, 1217, commit["primary_appended_sha256"]),
        (other, 7997, 526, peer["appended_sha256"]),
    ):
        require(
            digest(sha)
            and db["dbno"] == number
            and db["actual_sha256"] == db["expected_sha256"] == sha
            and db["expected_sesno"] == db["actual_sesno"] == session
            and db["previous_sesno"] == session - 1
            and db["status"] == db["content_status"] == db["session_status"] == "matched",
            "bad session or digest",
        )


def check_attributes(raw):
    lines = raw.decode("utf-8-sig").splitlines()
    require(
        lines[0] == "EQUIPMENT-BEGIN" and lines[-2:] == ["GEOMETRY-START", "PIPE-EXPORTED"],
        "incomplete export",
    )
    names = [PIPE, BRANCH] + [BRANCH + f"/E{i}" for i in range(1, 5)] + ["=" + n[0] for n in NOZZLES]
    require([s[8:] for s in lines if s.startswith("ELEMENT ")] == names, "wrong element order")
    owners = ["/1RX03-MSUP", PIPE] + [BRANCH] * 4 + [A, A, B]
    counts = []
    for i, name in enumerate(names):
        start = lines.index("ELEMENT " + name)
        ref = f"24384/{26731 + i}" if i < 6 else NOZZLES[i - 6][0]
        owner = owners[i]
        noun = (["PIPE", "BRAN"] + ["ELBO"] * 4 + ["NOZZ"] * 3)[i]
        title = name if i < 6 else f"NOZZLE {NOZZLES[i - 6][2]} of SUBEQUIPMENT {owner}"
        require(
            lines[start + 2 : start + 5] == ["Ref =" + ref, "Owner " + owner, "Attributes"],
            "bad element identity",
        )
        rows = lines[start + 5 :]
        rows = rows[
            : next(n for n, x in enumerate(rows) if x.startswith(("Members", "Pposition ", "GEOMETRY-START")))
        ]
        counts.append(len(rows))
        require(
            len({s.partition(" ")[0] for s in rows}) == len(rows)
            and {"Name " + title, "Owner " + owner, "Type " + noun} <= set(rows),
            "bad ownership",
        )
        if i < 6:
            require("Deldsg FALSE" in rows, "DELDSG lost")
        if i == 1:
            require(
                {
                    "Tref NOZZLE 8 of SUBEQUIPMENT " + A,
                    "Href NOZZLE 1 of SUBEQUIPMENT " + A,
                    "Hdirection N 34 W",
                    "Tdirection N 34 W",
                    "Hposition " + position(POINTS[0]),
                    "Tposition " + position(POINTS[-1]),
                    "Hbore 65mm",
                    "Tbore 65mm",
                    "Hconnect FBD",
                    "Tconnect FBD",
                    "Hstube /UAC1/CPP00124:P,65",
                }
                <= set(rows),
                "bad branch endpoints",
            )
        elif 2 <= i < 6:
            ori = [
                "Y is U and Z is E 34 N",
                "Y is D and Z is W",
                "Y is D and Z is E",
                "Y is U and Z is E 34 N",
            ][i - 2]
            require(
                {
                    "Orientation " + ori,
                    "Cref Nulref",
                    "Arrive " + str(i % 2 + 1),
                    "Leave " + str(2 - i % 2),
                    "Spref /UAC1/CPE00508:EL,65,65",
                    "Lstube /UAC1/CPP00124:P,65",
                }
                <= set(rows),
                "bad elbow",
            )
            if i in (4, 5):
                require(
                    "Position " + position((7528.578337, 11630.961190, -2200 if i == 4 else -4918.8)) in rows,
                    "wrong elbow position",
                )
        elif i >= 6:
            require("Cref " + ("Nulref" if i == 8 else BRANCH) in rows, "wrong reciprocal nozzle")
    require(counts == [79, 107, 60, 60, 60, 60, 23, 23, 23], "missing attributes")
    directions = ["S 34 E", "U", "S", "D", "N", "D", "S 34 E", "U", "N 34 W", "N 34 W"]
    expected = []
    for n, d in zip((1, 2, 4, 3, 5, 6, 8, 7, 0, 9), directions):
        expected += [
            "Pposition " + position(POINTS[n]),
            "Pdirection " + d,
            "Ppbore 65mm",
            "Ppconnect " + ("FBD" if n in (0, 9) else "BWD"),
        ]
    require(
        [s for s in lines if s.startswith(("Pposition ", "Pdirection ", "Ppbore ", "Ppconnect "))]
        == expected,
        "wrong ports",
    )
    return sum(counts)


def verify_short(root):
    proof = value(root / "short-state.json")
    refused = value(root / "short.json")
    log = (root / "short-check.log").read_text(encoding="utf-8-sig").splitlines()
    require(
        proof["exit_code"] == 1
        and type(proof["exit_code"]) is int
        and proof["source"] == proof["before"] == proof["after"] == proof["original_after"]
        and len(proof["before"]) == 2
        and all(digest(x) for x in proof["before"]),
        "short-tube write changed the project",
    )
    require(
        refused["dry_run"] is False
        and refused["kind"] == "reconnect_nozzle"
        and refused.get("commit") is None
        and "span 2: below tube minimum" in refused["error"]["message"]
        and refused["project"] == "AMS"
        and refused["mdb"] == "/ALL"
        and value(root / "short-input.json") == {
            "kind": "reconnect_nozzle", "end": "tail", "expected_old": "24381/57801", "new": NEW,
        },
        "missing minimum length refusal",
    )
    require(
        log[0] == "BRANCH " + BRANCH
        and log[-1] == "CHECK-DONE"
        and [row.strip() for row in log if "D400" in row]
        == ["D400 ARRIVE TUBE LESS THAN TUBE MINIMUM ACTUAL TUBE LENGTH IS 69.30229mm"]
        and [row for row in log if row.startswith("NOZZLE =")]
        == ["NOZZLE =24381/57711", "NOZZLE =24381/57717", "NOZZLE =24381/57801"]
        and log.count("*--* NO DATA INCONSISTENCIES *--*") == 3,
        "missing native D400 evidence",
    )


def check(root):
    verify_short(root)
    verify_transactions(root)
    source = (root / "native/change/attributes.log").read_text(encoding="utf-8-sig").splitlines()
    require(
        source[-1] == "ROTATED"
        and [x for x in source if x.startswith("Tdirection ")] == ["Tdirection E 3.6 N", "Tdirection N 34 W"]
        and [x for x in source if x.startswith("Cref ")]
        == ["Cref " + BRANCH, "Cref Nulref", "Cref Nulref", "Cref " + BRANCH],
        "wrong native change",
    )
    logs = []
    models = []
    gaps = []
    maps = {}
    for side in SIDES:
        folder = root / side
        export = folder / "verified-export"
        logs.append((export / "attributes.log").read_bytes())
        normalized, gap = geometry((export / "pipe.rvm").read_bytes(), POINTS, BENDS)
        models.append(normalized)
        gaps.append(gap)
        verdict = "*--* NO DATA INCONSISTENCIES *--*"
        expected = ["BRANCH " + BRANCH] * 2 + ["END", verdict]
        for ref, owner, index in NOZZLES:
            expected += [f"NOZZLE {index} of SUBEQUIPMENT {owner}", "NOZZLE =" + ref, "END", verdict]
            for when, number in (("before", 525), ("after", 526)):
                report = value(folder / f"{when}-{ref.split('/')[1]}.json")
                (row,) = report["entries"]
                require(
                    report["refno"] == ref
                    and report["sesno"] == number
                    and len(row) == 11
                    and row[1:4] == [24381, int(ref.split("/")[1]), 0]
                    and maps.setdefault(ref, row) == row,
                    "changed nozzle geometry",
                )
        actual = (export / "check.log").read_text(encoding="utf-8-sig").splitlines()
        require([x for x in actual if not x.startswith("Date ")] == expected + ["CHECK-DONE"], "CHECK CE")
        spatial(folder / "spatial.json", BR, 1217, 4, 9)
        states = value(export / "states.json")
        require(len(states["before"]) == len(states["after"]) == 2, "missing export states")
        for before, after in zip(states["before"], states["after"]):
            require(
                digest(before["sha256_except_expng"])
                and before["sha256_except_expng"] == after["sha256_except_expng"]
                and 0 <= before["expng"] <= after["expng"],
                "export mutated model",
            )
    for name in ("attributes.log", "pipe.rvm", "check.log", "states.json"):
        require(
            not (root / "native/verified-export" / name).samefile(root / "writer/verified-export" / name),
            "shared evidence",
        )
    require(logs[0] == logs[1] and models[0] == models[1], "different attributes or RVM")
    count = check_attributes(logs[0])
    sessions = {}
    for k, ses, n in (("design", 1217, 8000), ("peer", 526, 7997)):
        path = root / f"{k}.json"
        sessions[k] = check_session(path, ses)
        data = value(path)
        check_strict_details(data)
        for side, key in zip(SIDES, ("input_a", "input_b")):
            require(
                data[key].replace(chr(92), "/").endswith(f"/{side}/AvevaMarineSample/ams000/ams{n}_0001"),
                "wrong DB",
            )
        for scope in ("elements", "table", "record", "base", "page1"):
            detail = data["content"][scope]
            require(
                data["summary"]["scopes"][scope]["diffs"]
                == detail["diff_count"]
                == detail["unexempted_count"]
                == 0
                and detail.get("diffs", []) == [],
                "unexpected database differences",
            )
    return dict(
        result="PASS",
        pipe=PIPE,
        q_att_rows=count,
        check_ce=4,
        spatial_entries=9,
        normalized_rvm_sha256=hashlib.sha256(models[0]).hexdigest(),
        attribute_sha256=hashlib.sha256(logs[0]).hexdigest(),
        max_gap_mm=max(gaps),
        sessions=sessions,
        old=OLD,
        new=NEW,
        rotation_deg=120.4,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    print(json.dumps(check(parser.parse_args().root), indent=2))
