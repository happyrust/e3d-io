"""Independent native control and readback for an AMS change of bearing and its inverse."""

import argparse
import hashlib
import json
import math
import re
from pathlib import Path

from compare_demo_pipe import require
from compare_equipment import PIPE, BRANCH, PORTS, CENTRES, position, geometry
from compare_rotate import POINTS, BENDS, TURN
from verify_pipe_evidence import (
    value,
    spatial,
    check_session,
    check_strict_details,
    check_commit,
)

HERE = Path(__file__).resolve().parent
OLD, NEW, FIXED = "24381/57801", "24381/57717", "24381/57710"
STEPS = ("create", "turn", "return")
FITTINGS = [
    ("7528.578337", "12657.440598", "4004.8", "Y IS U AND Z IS E 34 N"),
    ("7528.578337", "12657.440598", "2200", "Y IS D AND Z IS W"),
    ("7528.578337", "-12872.553871", "2200", "Y IS D AND Z IS E"),
    ("7528.578337", "-12872.553871", "3966.8", "Y IS U AND Z IS S 3.6 E"),
]
TURNED = FITTINGS[:2] + [
    ("7528.578337", "11630.96119049149", "2200", FITTINGS[2][3]),
    ("7528.578337", "11630.96119049149", "4918.8", FITTINGS[0][3]),
]


def ordered(seq, head):
    return list(reversed(seq)) if head else list(seq)


def prepare(root, end):
    head = end == "head"
    spec = value(HERE / "pipe_equipment.json")
    b = spec["branch"]
    if head:
        b["head"], b["tail"] = b["tail"], b["head"]
        b["members"].reverse()
        for i, part in enumerate(b["members"], 1):
            part["arrive"], part["leave"] = part["leave"], part["arrive"]
            part["name"] = f"{BRANCH}/E{i}"
    export = (
        (HERE / "rotate_export.mac")
        .read_text(encoding="utf8")
        .replace("24381/57802", OLD)
    )
    for step in STEPS:
        folder = root / step
        folder.mkdir()
        turned = step == "turn"
        origin, target = (OLD, NEW) if turned else (NEW, OLD)
        request = (
            spec
            if step == "create"
            else dict(kind="reconnect_nozzle", end=end, expected_old=origin, new=target)
        )
        (folder / "ops.json").write_text(json.dumps(request, indent=2), encoding="utf8")
        macro = ['ALPHA LOG "@DIR@/attributes.log" OVER', "PREC 6 DP"]
        if step == "create":
            a, z = ordered([FIXED, OLD], head)
            macro += [
                "=24384/47",
                f"NEW PIPE {PIPE}",
                "PSPE /UAC1",
                f"NEW BRAN {BRANCH}",
                f"CONN PH TO ={a}",
                f"CONN PT TO ={z}",
            ]
        else:
            macro += [BRANCH, f"CONN P{end[0].upper()} TO ={target}"]
        for i, (x, y, depth, ori) in enumerate(
            ordered(TURNED if turned else FITTINGS, head), 1
        ):
            name = f"{BRANCH}/E{i}"
            if step == "create":
                macro += [
                    "NEW ELBO " + name,
                    "SPRE /UAC1/CPE00508:EL,65,65",
                    "LSTU /UAC1/CPP00124:P,65",
                    f"ARRI {2 - i % 2}",
                    f"LEAV {1 + i % 2}",
                ]
            elif i in ((1, 2) if head else (3, 4)):
                macro += [name]
            else:
                continue
            ns = "S" if y.startswith("-") else "N"
            # Repeat the original cardinal frame before applying the bearing.
            # An in-place rotation from 124 degrees loses bits in E3D.
            if step == "return" and ori == FITTINGS[3][3]:
                macro.append("ORI Y IS U AND Z IS S")
            macro += [f"POS E {x} {ns} {y.lstrip('-')} D {depth}", "ORI " + ori]
        macro += [
            BRANCH,
            "Q HREF",
            "Q TREF",
            "Q HDIR",
            "Q TDIR",
            "SAVEWORK",
            "$P TURN-DONE",
            "ALPHA LOG END",
            "FINISH",
        ]
        (folder / "change.mac").write_text("\n".join(macro) + "\n", encoding="ascii")
        (folder / "export.mac").write_text(export, encoding="ascii")


def files():
    for step in STEPS:
        for name in (
            "commit.json",
            "preview.json",
            "recovery.json",
            "hashes.json",
            "design.json",
            "peer.json",
            "ops.json",
            "change.mac",
            "export.mac",
        ):
            yield f"{step}/{name}"
        if step != "create":
            yield f"{step}/refused.json"
        yield f"native/{step}-change/attributes.log"
        for side in ("native", "writer"):
            for name in (
                "pipe.rvm",
                "attributes.log",
                "check.log",
                "states.json",
                "spatial.json",
                "57710.json",
                "57717.json",
                "57801.json",
            ):
                yield f"{side}/{step}/{name}"


def attributes(raw, head, turned):
    lines = raw.decode("utf-8-sig").splitlines()
    require(
        lines[0] == "EQUIPMENT-BEGIN"
        and lines[-2:] == ["GEOMETRY-START", "PIPE-EXPORTED"],
        "truncated",
    )
    require(
        not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", s) for s in lines), "native error"
    )
    group = (
        [PIPE, BRANCH]
        + [f"{BRANCH}/E{i}" for i in range(1, 5)]
        + ["=" + i for i in (FIXED, NEW, OLD)]
    )
    require(
        [s[8:] for s in lines if s.startswith("ELEMENT ")] == group,
        "wrong element order",
    )
    nozzle = [
        "NOZZLE 1 of SUBEQUIPMENT /-RX-CCV-001RF",
        "NOZZLE 8 of SUBEQUIPMENT /-RX-CCV-001RF",
        "NOZZLE 1 of SUBEQUIPMENT /-RX-CCV-002RF",
    ]
    ends = ordered([nozzle[0], nozzle[1 if turned else 2]], head)
    directions = ordered(["N 34 W", "N 34 W" if turned else "E 3.6 N"], head)
    ports = POINTS if turned else PORTS
    points = ordered(ports, head)
    fittings = ordered(TURNED if turned else FITTINGS, head)
    rows = 0
    for i, name in enumerate(group):
        start = lines.index("ELEMENT " + name)
        ref = f"24384/{26731 + i}" if i < 6 else name[1:]
        owner = (
            ["/1RX03-MSUP", PIPE]
            + [BRANCH] * 4
            + ["/-RX-CCV-001RF"] * 2
            + ["/-RX-CCV-002RF"]
        )
        require(
            lines[start + 2 : start + 5]
            == ["Ref =" + ref, "Owner " + owner[i], "Attributes"],
            "identity",
        )
        body = lines[start + 5 :]
        body = body[
            : next(
                n
                for n, x in enumerate(body)
                if x.startswith(("Members", "Pposition ", "GEOMETRY-START"))
            )
        ]
        require(
            len(body)
            == len({row.partition(" ")[0] for row in body})
            == ([79, 107] + [60] * 4 + [23] * 3)[i],
            "attribute count",
        )
        rows += len(body)
        noun = (["PIPE", "BRAN"] + ["ELBO"] * 4 + ["NOZZ"] * 3)[i]
        require(
            {
                "Name " + (name if i < 6 else nozzle[i - 6]),
                "Type " + noun,
                "Owner " + owner[i],
            }
            <= set(body),
            "wrong element",
        )
        if i < 6:
            require("Deldsg FALSE" in body, "DELDSG")
        if i == 1:
            for prefix, j in (("H", 0), ("T", -1)):
                require(
                    {
                        prefix + "ref " + ends[j],
                        prefix + "direction " + directions[j],
                        prefix + "position " + position(points[j]),
                        prefix + "bore 65mm",
                        prefix + "connect FBD",
                        "Hstube /UAC1/CPP00124:P,65",
                    }
                    <= set(body),
                    "wrong endpoint",
                )
        if 2 <= i < 6:
            x, y, z, ori = fittings[i - 2]
            require(
                {
                    "Arrive " + str(i % 2 + 1),
                    "Leave " + str(2 - i % 2),
                    "Cref Nulref",
                    "Orientation " + ori.replace("IS", "is").replace("AND", "and"),
                    "Position " + position((float(x), float(y), -float(z))),
                    "Spref /UAC1/CPE00508:EL,65,65",
                    "Lstube /UAC1/CPP00124:P,65",
                }
                <= set(body),
                "fitting",
            )
        if i >= 6:
            require(
                "Cref " + ("Nulref" if i == (8 if turned else 7) else BRANCH) in body,
                "CREF",
            )
    dirs = ["S 34 E", "U", "S", "D", "N", "D", "S 34 E" if turned else "W 3.6 S", "U"]
    pairs = ordered(
        [
            [(ports[n], dirs[i * 2 + j]) for j, n in enumerate(nums)]
            for i, nums in enumerate([(1, 2), (4, 3), (5, 6), (8, 7)])
        ],
        head,
    )
    expected = []
    for pair in pairs + [[(PORTS[0], "N 34 W"), (POINTS[-1], "N 34 W")]]:
        for p, d in pair:
            expected.extend(
                [
                    "Pposition " + position(p),
                    "Pdirection " + d,
                    "Ppbore 65mm",
                    "Ppconnect " + ("BWD" if len(expected) < 32 else "FBD"),
                ]
            )
    require(
        [
            s
            for s in lines
            if s.startswith(("Pposition ", "Pdirection ", "Ppbore ", "Ppconnect "))
        ]
        == expected,
        "P points",
    )
    return rows


def check(root, end, *, retain_differences=False):
    head = end == "head"
    reports, maps = {}, {}
    branch = "24384/26732"
    for i, step in enumerate(STEPS, 1):
        folder = root / step
        turned = step == "turn"
        reports[step] = {}
        for key, ses in (("design", 1214 + i), ("peer", 523 + i)):
            doc = value(folder / f"{key}.json")
            reports[step][key] = check_session(folder / f"{key}.json", ses, retain_differences=retain_differences)
            check_strict_details(doc)
            if retain_differences and not reports[step][key]["pass"]:
                continue
            for scope in ("elements", "record", "table", "base", "page1"):
                require(
                    doc["content"][scope]["diff_count"]
                    == doc["summary"]["scopes"][scope]["diffs"]
                    == 0,
                    f"{step} {key} {scope}",
                )
        a, b = [root / side / step for side in ("native", "writer")]
        raw = (a / "attributes.log").read_bytes()
        require(raw == (b / "attributes.log").read_bytes(), f"{step} attributes")
        reports[step]["q_att_rows"] = attributes(raw, head, turned)
        reports[step]["attributes"] = hashlib.sha256(raw).hexdigest()
        for side in (a, b):
            checks = (side / "check.log").read_text(encoding="utf-8-sig").splitlines()
            require(
                checks[-1] == "CHECK-DONE"
                and checks.count("*--* NO DATA INCONSISTENCIES *--*") == 4
                and [s for s in checks if s.startswith("NOZZLE =")]
                == ["NOZZLE =" + n for n in (FIXED, NEW, OLD)]
                and checks.count("BRANCH " + BRANCH) == 2
                and not any(re.match(r"^\s+[A-Z]\s*\d", s) for s in checks),
                "CHECK CE",
            )
            spatial(side / "spatial.json", branch, 1214 + i, 4, 9)
            states = value(side / "states.json")
            require(len(states["before"]) == len(states["after"]) == 2, "state count")
            for start, finish in zip(states["before"], states["after"]):
                require(
                    start["sha256_except_expng"] == finish["sha256_except_expng"]
                    and start["expng"] <= finish["expng"],
                    "export mutation",
                )
            for target in (FIXED, NEW, OLD):
                report = value(side / (target.split("/")[1] + ".json"))
                (row,) = report["entries"]
                require(
                    report["sesno"] == 523 + i
                    and report["refno"] == target
                    and maps.setdefault(target, row) == row,
                    "nozzle map",
                )
        pts, centres = (POINTS, BENDS) if turned else (PORTS, CENTRES)
        if head:
            centres = {f"E{5 - j}": centres[f"E{j}"] for j in range(1, 5)}
        models = [
            geometry((p / "pipe.rvm").read_bytes(), ordered(pts, head), centres)
            for p in (a, b)
        ]
        require(models[0][0] == models[1][0], f"{step} geometry")
        reports[step]["gap_mm"] = max(x[1] for x in models)
        reports[step]["rvm"] = hashlib.sha256(models[0][0]).hexdigest()
        h = value(folder / "hashes.json")
        require(
            h["before"] == h["preview"]
            and h["after"] == h["written"]
            and len(h["after"]) == len(h["before"]) == 2
            and all(x != y for x, y in zip(h["before"], h["written"])),
            "DB digest",
        )
        require(
            (root / "native" / (step + "-change") / "attributes.log")
            .read_text(encoding="utf-8-sig")
            .splitlines()[-1]
            == "TURN-DONE",
            "native change",
        )
        if step == "create":
            check_commit(folder, "", 1215, True, targets=(FIXED, OLD))
            continue
        old, new = (OLD, NEW) if turned else (NEW, OLD)
        expected = dict(kind="reconnect_nozzle", end=end, expected_old=old, new=new)
        require(
            value(folder / "ops.json") == expected
            and "stale" in value(folder / "refused.json")["error"]["message"],
            "stale request",
        )
        commit, preview, rec = (
            value(folder / (x + ".json")) for x in ("commit", "preview", "recovery")
        )
        require(
            commit["dry_run"] is False
            and preview["dry_run"] is True
            and preview["commit"] is None
            and commit["error"] is preview["error"] is None
            and rec["status"] == "verified",
            "publication",
        )
        primary = rec["primary"]
        (peer,) = rec["peers"]
        (connection,) = commit["peer_commits"]
        require(
            primary["actual_sesno"] == commit["commit"]["written"]["sesno"] == 1214 + i
            and peer["actual_sesno"] == connection["written_sesno"] == 523 + i
            and primary["actual_sha256"]
            == primary["expected_sha256"]
            == commit["primary_appended_sha256"]
            and peer["actual_sha256"]
            == peer["expected_sha256"]
            == connection["appended_sha256"]
            and primary["href"] == (new if head else FIXED)
            and primary["tref"] == (FIXED if head else new),
            "recovery",
        )
        require(
            peer["targets"]
            == [
                dict(
                    target=old, previous_cref=branch, actual_cref=None, status="matched"
                ),
                dict(
                    target=new, previous_cref=None, actual_cref=branch, status="matched"
                ),
            ],
            "peer CREF",
        )
        for k in (
            "end",
            "old_nozzle",
            "new_nozzle",
            "moved_member",
            "adjacent_move",
            "rotation",
            "member_position_mm",
            "branch_entries",
        ):
            require(commit[k] == preview[k], "inconsistent preview")
        require(
            commit["end"] == end
            and commit["old_nozzle"] == old
            and commit["new_nozzle"] == new
            and commit["branch"] == branch
            and commit["other_end"] == FIXED
            and commit["moved_member"]
            == primary["moved_member"]
            == ("24384/26733" if head else "24384/26736")
            and commit["adjacent_move"] == primary["adjacent_move"]
            and commit["adjacent_move"]["refno"]
            == ("24384/26734" if head else "24384/26735"),
            "moved",
        )
        for k, other in (
            ("new_direction", "old_direction"),
            ("orientation_deg", "old_orientation_deg"),
        ):
            for key, ref in (
                (k, k if turned else other),
                (other, other if turned else k),
            ):
                require(
                    all(
                        math.dist(r["rotation"][key], TURN[ref]) < 1e-9
                        for r in (commit, primary)
                    ),
                    "wrong rotation",
                )
        for record, fit in (
            (commit["member_position_mm"], -1),
            (commit["adjacent_move"]["position_mm"], -2),
        ):
            x, y, z, _ = (TURNED if turned else FITTINGS)[fit]
            require(
                math.dist(record, [float(x), float(y), -float(z)]) < 1e-8,
                "incorrect centre",
            )
    for k in ("rvm", "attributes"):
        require(reports["create"][k] == reports["return"][k], "not restored")
    return reports


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--end", choices=("head", "tail"), required=True)
    parser.add_argument("--prepare", action="store_true")
    args = parser.parse_args()
    if args.prepare:
        prepare(args.root, args.end)
    else:
        print(json.dumps(check(args.root, args.end), indent=2))
