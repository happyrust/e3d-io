"""Check the DN65 route between two pieces of equipment in an AMS copy."""

import argparse
import hashlib
import json
import math
import re
from pathlib import Path

from compare_demo_pipe import read_groups, require
from verify_pipe_evidence import check_commit, check_session, spatial, value

PIPE = "/IO-EQUIP-065"
BRANCH = PIPE + "/B1"
TARGETS = ("24381/57710", "24381/57801")
OWNERS = ("/-RX-CCV-001RF", "/-RX-CCV-002RF")
# P1 on each nozzle and the eight tangent points in route order, in mm.
PORTS = [
    (9765.349950, 9341.290308, -4004.8),
    (7581.701663, 12578.682029, -4004.8),
    (7528.578337, 12657.440598, -3909.8),
    (7528.578337, 12657.440598, -2295),
    (7528.578337, 12562.440598, -2200),
    (7528.578337, -12777.553871, -2200),
    (7528.578337, -12872.553871, -2295),
    (7528.578337, -12872.553871, -3871.8),
    (7433.765798, -12878.518970, -3966.8),
    (3114.392535, -13150.270902, -3966.8),
]
CENTRES = {
    "E1": (7581.701663, 12578.682029, -3909.8),
    "E2": (7528.578337, 12562.440598, -2295),
    "E3": (7528.578337, -12777.553871, -2295),
    "E4": (7433.765798, -12878.518970, -3871.8),
}
PAIRED = ("export/attributes.log", "export/pipe.rvm", "export/check.log", "states.json", "spatial.json")


def files():
    yield from (
        "design.json",
        "peer.json",
        "writer/commit.json",
        "writer/preview.json",
        "writer/recovery.json",
    )
    for side in ("native", "writer"):
        for name in PAIRED:
            yield f"{side}/{name}"


def geometry(data):
    layout = {}
    for i in range(1, 6):
        layout[f"TUBE {i}"] = [8]
        if i < 5:
            layout[f"E{i}"] = [4]
    normalized, groups = read_groups(data, PIPE, layout, CENTRES)
    gaps = []
    previous = None
    for i, group in enumerate(groups.values()):
        (part,) = group
        a, b = PORTS[i : i + 2]
        start, end = sorted(part.ends, key=lambda p: math.dist(a, p))
        require(
            part.radii == (36.5,) and abs(part.size - (95 if i % 2 else math.dist(a, b))) < 0.01,
            "wrong tube or bend",
        )
        require(math.dist(a, start) < 0.01 and math.dist(b, end) < 0.01, "wrong world endpoints")
        if previous is not None:
            gaps.append(math.dist(previous, start))
        previous = end
    require(len(gaps) == 8 and max(gaps) < 0.01, "open joint")
    return normalized, max(gaps)


def position(point):
    return " ".join(
        f"{axes[int(v < 0)]} {abs(v):.6f}".rstrip("0").rstrip(".") + "mm"
        for axes, v in zip(("EW", "NS", "UD"), point)
    )


def attributes(raw):
    lines = raw.decode("utf-8-sig").splitlines()
    require(
        lines[0] == "EQUIPMENT-BEGIN" and lines[-2:] == ["GEOMETRY-START", "PIPE-EXPORTED"], "incomplete log"
    )
    require(not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", line) for line in lines), "TTY error")
    names = [PIPE, BRANCH] + [BRANCH + f"/E{i}" for i in range(1, 5)] + ["=" + t for t in TARGETS]
    require([line[8:] for line in lines if line.startswith("ELEMENT ")] == names, "wrong element order")
    counts = []
    for i, (name, noun) in enumerate(zip(names, ["PIPE", "BRAN"] + ["ELBO"] * 4 + ["NOZZ"] * 2)):
        j = lines.index("ELEMENT " + name)
        ref = f"24384/{26731 + i}" if i < 6 else TARGETS[i - 6]
        owner = (["/1RX03-MSUP", PIPE] + [BRANCH] * 4 + list(OWNERS))[i]
        require(lines[j + 2 : j + 5] == ["Ref =" + ref, "Owner " + owner, "Attributes"], "identity mismatch")
        body = lines[j + 5 :]
        stop = next(n for n, s in enumerate(body) if s.startswith(("Members", "Pposition ")))
        rows = body[:stop]
        require(
            len(rows) == [79, 107, 60, 60, 60, 60, 23, 23][i]
            and len({s.partition(" ")[0] for s in rows}) == len(rows),
            "missing or duplicate attribute",
        )
        counts.append(len(rows))
        display = name if i < 6 else "NOZZLE 1 of SUBEQUIPMENT " + owner
        require({"Name " + display, "Owner " + owner, "Type " + noun} <= set(rows), "incorrect owner")
        if noun in ("PIPE", "BRAN", "ELBO"):
            require("Deldsg FALSE" in rows, f"wrong DELDSG for {name}")
        if i == 1:
            require(
                {
                    "Href NOZZLE 1 of SUBEQUIPMENT " + OWNERS[0],
                    "Tref NOZZLE 1 of SUBEQUIPMENT " + OWNERS[1],
                    "Hposition " + position(PORTS[0]),
                    "Tposition " + position(PORTS[-1]),
                    "Hbore 65mm",
                    "Tbore 65mm",
                    "Hstube /UAC1/CPP00124:P,65",
                    "Hdirection N 34 W",
                    "Tdirection E 3.6 N",
                }
                <= set(rows),
                "incorrect ends",
            )
        elif 2 <= i < 6:
            require(
                {
                    "Arrive " + str(i % 2 + 1),
                    "Leave " + str(2 - i % 2),
                    "Spref /UAC1/CPE00508:EL,65,65",
                    "Lstube /UAC1/CPP00124:P,65",
                }
                <= set(rows),
                "wrong fitting",
            )
        elif i >= 6:
            require("Cref " + BRANCH in rows, "missing reciprocal CREF")
    expected = [" 1 BRAN 1 " + BRANCH] + [f" {i} ELBO {i} {BRANCH}/E{i}" for i in range(1, 5)]
    require([s for s in lines if re.match(r"^ +\d+ ", s)] == expected, "wrong member order")
    dirs = ["S 34 E", "U", "S", "D", "N", "D", "W 3.6 S", "U", "N 34 W", "E 3.6 N"]
    points = []
    for index, direction in zip([1, 2, 4, 3, 5, 6, 8, 7, 0, 9], dirs):
        points.extend(
            [
                "Pposition " + position(PORTS[index]),
                "Pdirection " + direction,
                "Ppbore 65mm",
                "Ppconnect " + ("FBD" if index in (0, 9) else "BWD"),
            ]
        )
    require(
        [s for s in lines if s.startswith(("Pposition ", "Pdirection ", "Ppbore ", "Ppconnect "))] == points,
        "bad P point",
    )
    return sum(counts)


def check(root):
    native, writer = root / "native", root / "writer"
    for name in PAIRED:
        require(not (native / name).samefile(writer / name), "shared evidence")
    commit = check_commit(writer, "", 1215, True, targets=TARGETS)
    require(
        [commit[k]["target"] for k in ("head_connection", "tail_connection")] == list(TARGETS), "wrong nozzle"
    )
    require(
        commit["pipe"] == "24384/26731"
        and commit["branch"] == "24384/26732"
        and commit["members"] == [{"noun": "ELBO", "refno": f"24384/{n}"} for n in range(26733, 26737)],
        "wrong fittings",
    )
    logs = [(side / "export/attributes.log").read_bytes() for side in (native, writer)]
    require(logs[0] == logs[1], "different Q ATT")
    count = attributes(logs[0])
    clean = "*--* NO DATA INCONSISTENCIES *--*"
    expected = ["BRANCH " + BRANCH] * 2 + ["END", clean]
    for owner, ref in zip(OWNERS, TARGETS):
        expected += ["NOZZLE 1 of SUBEQUIPMENT " + owner, "NOZZLE =" + ref, "END", clean]
    for side in (native, writer):
        diagnostics = (side / "export/check.log").read_text(encoding="utf-8-sig").splitlines()
        require(
            [s for s in diagnostics if not s.startswith("Date ")] == expected + ["CHECK-DONE"],
            "CHECK CE failed",
        )
        spatial(side / "spatial.json", commit["branch"], 1215, 4, 9)
        states = value(side / "states.json")
        require(len(states["before"]) == len(states["after"]) == 2, "missing state")
        for a, b in zip(states["before"], states["after"]):
            require(
                a["sha256_except_expng"] == b["sha256_except_expng"]
                and re.fullmatch(r"[0-9a-fA-F]{64}", a["sha256_except_expng"])
                and a["expng"] <= b["expng"],
                "export changed DB",
            )
    a, b = [geometry((side / "export/pipe.rvm").read_bytes()) for side in (native, writer)]
    require(a[0] == b[0], "RVM differs outside timestamp")
    diffs = {db: check_session(root / (db + ".json"), s) for db, s in [("design", 1215), ("peer", 524)]}
    return dict(
        result="PASS",
        pipe=PIPE,
        devices=list(OWNERS),
        nozzles=list(TARGETS),
        q_att_rows=count,
        attribute_sha256=hashlib.sha256(logs[0]).hexdigest(),
        normalized_rvm_sha256=hashlib.sha256(a[0]).hexdigest(),
        max_gap_mm=max(a[1], b[1]),
        tubes=5,
        elbows=4,
        spatial_entries=9,
        sessions=diffs,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    print(json.dumps(check(parser.parse_args().root), indent=2))
