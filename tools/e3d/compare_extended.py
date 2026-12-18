"""Independent checks for the extended AMS examples. Run against a saved directory."""

import argparse
import hashlib
import json
import math
import re
import struct
from pathlib import Path

from compare_demo_pipe import primitive, require

PIPES = {
    "reducer": "/IO-REDU-100",
    "tee": "/IO-TEE-65",
    "dn50": "/IO-NORTH-50",
    "dn80": "/IO-UP-80",
    "elbow80": "/IO-L-080",
}
ROWS = {"PIPE": 79, "BRAN": 107, "REDU": 56, "TEE": 63, "ELBO": 60}


def on_x(x):
    return (x, 10000, 10000)


# container, endpoints in mm, radii. The reducer changes diameter at R1.
EXPECTED = {
    "elbow80": [
        ("B1", "TUBE 1", (50000, 50000, 50000), (53886, 50000, 50000), (44.5,)),
        ("B1", "E1", (53886, 50000, 50000), (54000, 50114, 50000), (44.5,)),
        ("B1", "TUBE 2", (54000, 50114, 50000), (54000, 52000, 50000), (44.5,)),
    ],
    "reducer": [
        ("B1", "TUBE 1", on_x(10000), on_x(12000), (57,)),
        ("B1", "R1", on_x(12000), on_x(12102), (57, 36.5)),
        ("B1", "TUBE 2", on_x(12102), on_x(14000), (36.5,)),
    ],
    "tee": [
        ("B2", "TUBE 1", (12000, 10000, 10076), (12000, 10000, 12500), (36.5,)),
        ("B1", "TUBE 1", on_x(10000), on_x(11924), (36.5,)),
        ("B1", "T1", on_x(12000), (12000, 10000, 10076), (36.5,)),
        ("B1", "T1", on_x(11924), on_x(12076), (36.5,)),
        ("B1", "TUBE 2", on_x(12076), on_x(14000), (36.5,)),
    ],
    "dn50": [("B1", "TUBE 1", (25000, 11000, 12000), (25000, 13750, 12000), (30,))],
    "dn80": [("B1", "TUBE 1", (22000, 10000, 9000), (22000, 10000, 14500), (44.5,))],
}


def geometry(data, case):
    stack, tags, parts = [], [], []
    offset = 0
    while True:
        code = struct.unpack_from(">4I", data, offset)
        tag = bytes(code).decode("ascii")
        end, _, version = struct.unpack_from(">3I", data, offset + 16)
        require(offset + 28 <= end <= len(data) and end % 4 == 0, "Invalid chunk")
        require(len(tags) >= 2 or tag == ("HEAD", "MODL")[len(tags)], "Missing HEAD or MODL")
        body = data[offset + 28 : end]
        tags.append(tag)
        if tag == "HEAD":
            require(len(tags) == 1 and version == 2, "Bad HEAD")
            pos = 0
            for index in range(5):
                length = struct.unpack_from(">I", body, pos)[0] * 4
                pos += 4
                if index == 2:
                    require(
                        re.fullmatch(
                            rb"[A-Za-z]{3} [A-Za-z]{3} [ 0-9]\d \d\d:\d\d:\d\d \d{4}",
                            body[pos : pos + length],
                        ),
                        "Invalid export timestamp",
                    )
                    start = offset + 28 + pos
                    normalized = data[:start] + bytes(length) + data[start + length :]
                pos += length
            require(pos == len(body), "Bad header length")
        elif tag == "CNTB":
            length = struct.unpack_from(">I", body)[0] * 4
            require(len(body) == length + 20, "Invalid container")
            stack.append(body[4 : 4 + length].rstrip(b"\0").decode())
        elif tag == "CNTE":
            require(stack, "Unexpected container end")
            stack.pop()
        elif tag == "PRIM":
            require(len(parts) < len(EXPECTED[case]), "Extra primitive")
            suffix, name, a, b, radii = EXPECTED[case][len(parts)]
            pipe = PIPES[case]
            branch = pipe + "/" + suffix
            owner = name + " of BRANCH " + branch if name.startswith("TUBE") else branch + "/" + name
            require(
                stack == ["/1RX03-PIPEBJ", "/1RX03-MSUP", pipe, branch, owner],
                "Wrong BRAN or component order",
            )
            is_elbow = name == "E1"
            centre = (53886, 50114, 50000) if is_elbow else None
            require(not is_elbow or case == "elbow80", "Unexpected elbow")
            part = primitive(body, centre, (114, 44.5))
            kind = 4 if is_elbow else (7 if len(radii) == 2 else 8)
            require(part.kind == kind and part.radii == radii, "Incorrect fitting or diameter")
            require(abs(part.size - (114 if is_elbow else math.dist(a, b))) < 0.01, "Wrong length")
            ends = part.ends if part.kind == 7 else sorted(part.ends)
            require(
                math.dist(ends[0], a) < 0.01 and math.dist(ends[1], b) < 0.01, "Incorrect port coordinates"
            )
            parts.append(part)
        elif tag == "END:":
            require(not stack and not body and not any(data[end:]), "Invalid end")
            break
        offset = end
    require(
        tags[:2] == ["HEAD", "MODL"]
        and tags[-2:] == ["COLR", "END:"]
        and all(t in ("CNTB", "CNTE", "PRIM") for t in tags[2:-2])
        and len(parts) == len(EXPECTED[case]),
        "Missing or unexpected chunks",
    )
    return normalized


def validate_log(raw):
    lines = raw.decode("utf-8-sig").splitlines()
    require(lines[0] == "EXTENDED-BEGIN" and lines[-1] == "PIPE-EXPORTED", "Incomplete export")
    require(not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", l) for l in lines), "TTY error")
    names = {}

    for case, pipe in PIPES.items():
        names[pipe] = "PIPE"
        names[pipe + "/B1"] = "BRAN"
        if case == "elbow80":
            names[pipe + "/B1/E1"] = "ELBO"
        if case == "reducer":
            names[pipe + "/B1/R1"] = "REDU"
        if case == "tee":
            names[pipe + "/B1/T1"] = "TEE"
            names[pipe + "/B2"] = "BRAN"
    markers = [l[8:] for l in lines if l.startswith("ELEMENT ")]
    require(markers == list(names), "Wrong element list")
    counts = {}
    for i, (name, noun) in enumerate(names.items()):
        start = lines.index("ELEMENT " + name)
        require(
            lines[start + 2] == f"Ref =24384/{26731 + i}" and lines[start + 4] == "Attributes",
            "Wrong element",
        )
        tail = lines[start + 5 :]
        stop = next(j for j, line in enumerate(tail) if line.startswith(("Members", "Pposition ", "EXPORT ")))
        rows = tail[:stop]
        require(
            len(rows) == ROWS[noun] and "Name " + name in rows and "Type " + noun in rows, "Incomplete Q ATT"
        )
        owner = name.rsplit("/", 1)[0] if noun != "PIPE" else "/1RX03-MSUP"
        require(
            lines[start + 3] == "Owner " + owner and rows.count("Owner " + owner) == 1,
            f"Wrong owner of {name}",
        )
        require(len({r.partition(" ")[0] for r in rows}) == len(rows), f"Duplicate attribute on {name}")
        if noun == "BRAN":
            endpoints = {
                "/IO-REDU-100/B1": (on_x(10000), on_x(14000), "EW", 100, 65),
                "/IO-TEE-65/B1": (on_x(10000), on_x(14000), "EW", 65, 65),
                "/IO-TEE-65/B2": ((12000, 10000, 10076), (12000, 10000, 12500), "UD", 65, 65),
                "/IO-NORTH-50/B1": ((25000, 11000, 12000), (25000, 13750, 12000), "NS", 50, 50),
                "/IO-UP-80/B1": ((22000, 10000, 9000), (22000, 10000, 14500), "UD", 80, 80),
                "/IO-L-080/B1": ((50000, 50000, 50000), (54000, 52000, 50000), "ES", 80, 80),
            }
            h, t, dirs, hb, tb = endpoints[name]
            for side, (x, y, z), direction, bore in zip("HT", (h, t), dirs, (hb, tb)):
                con = "BWD" if name.endswith("/B2") and side == "H" else "FBD"
                require(
                    all(
                        s in rows
                        for s in [
                            f"{side}position E {x}mm N {y}mm U {z}mm",
                            f"{side}direction {direction}",
                            f"{side}bore {bore}mm",
                            f"{side}connect {con}",
                        ]
                    ),
                    f"Wrong branch endpoint {name}",
                )
            tee_out = name.endswith("/B2")
            peer = "/IO-TEE-65/B1/T1" if tee_out else "Nulref"
            require("Href " + peer in rows and "Tref Nulref" in rows, f"Incorrect connection at {name}")
        if noun in ("PIPE", "BRAN"):
            require("Pspec /UAC1" in rows, "Wrong pipe spec")
        if noun in ("TEE", "REDU", "ELBO"):
            peer = "/IO-TEE-65/B2" if noun == "TEE" else "Nulref"
            require(
                "Cref " + peer in rows and "Arrive 1" in rows and "Leave 2" in rows,
                f"Incorrect ports on {name}",
            )
        counts[name] = len(rows)
    require([l for l in lines if l.startswith("EXPORT ")] == ["EXPORT " + c for c in PIPES], "Missing export")
    require(lines.count("EXTENDED-BEGIN") == lines.count("PIPE-EXPORTED") == 1, "Repeated export")
    expected_members = []
    for case, pipe in PIPES.items():
        if case == "tee":
            expected_members += [" 1 BRAN 1 " + pipe + "/B2", " 2 BRAN 2 " + pipe + "/B1"]
        else:
            expected_members.append(" 1 BRAN 1 " + pipe + "/B1")
        if case in ("tee", "reducer", "elbow80"):
            noun, suffix = {"tee": ("TEE", "T1"), "reducer": ("REDU", "R1"), "elbow80": ("ELBO", "E1")}[case]
            expected_members.append(" 1 " + noun + " 1 " + pipe + "/B1/" + suffix)
    require(
        [l for l in lines if re.match(r"^ +[0-9]+ ", l)] == expected_members
        and lines.count("Members unset") == 3
        and lines.count("Members") == 8,
        "Incorrect member order",
    )
    ports = [
        (on_x(12000), "W", 100),
        (on_x(12102), "E", 65),
        (on_x(11924), "W", 65),
        (on_x(12076), "E", 65),
        ((12000, 10000, 10076), "U", 65),
        ((53886, 50000, 50000), "W", 80),
        ((54000, 50114, 50000), "N", 80),
    ]
    expected_ports = []
    for (x, y, z), direction, bore in ports:
        expected_ports.extend(
            [
                f"Pposition E {x}mm N {y}mm U {z}mm",
                "Pdirection " + direction,
                f"Ppbore {bore}mm",
                "Ppconnect BWD",
            ]
        )
    require(
        [l for l in lines if l.startswith(("Pposition ", "Pdirection ", "Ppbore ", "Ppconnect "))]
        == expected_ports,
        "Incorrect fitting P points",
    )
    tubes = [
        "CPP00172:P,100",
        "CPP00124:P,65",
        "CPP00124:P,65",
        "CPP00106:P,50",
        "CPP00141:P,80",
        "CPP00141:P,80",
    ]
    require(
        [l for l in lines if l.startswith("Hstube ")] == ["Hstube /UAC1/" + t for t in tubes], "Head tubes"
    )
    require(
        [l for l in lines if l.startswith("Lstube ")]
        == ["Lstube /UAC1/" + t for t in (tubes[1], tubes[1], tubes[4])],
        "Outlet tubes",
    )
    require(
        [l for l in lines if l.startswith("Spref ")]
        == ["Spref /UAC1/" + t for t in ("CPR00270:RC,100,65", "CPT00100:TE,65,65", "CPE00525:EL,80,80")],
        "Wrong catalogue selection",
    )
    return counts


def check_ce(path):
    raw = path.read_text(encoding="utf-8-sig").splitlines()
    stamps = [l for l in raw if l.startswith("Date ")]
    require(
        len(stamps) == 6
        and all(
            re.fullmatch(r"Date +[0-9]{1,2} [A-Za-z]{3} [0-9]{4} Time [0-9]{2}:[0-9]{2}", l) for l in stamps
        ),
        "Invalid CHECK CE header",
    )
    lines = [" ".join(line.split()) for line in raw if not line.startswith("Date ")]
    expected = []
    for name in (
        "/IO-REDU-100/B1",
        "/IO-TEE-65/B1",
        "/IO-TEE-65/B2",
        "/IO-NORTH-50/B1",
        "/IO-UP-80/B1",
        "/IO-L-080/B1",
    ):
        expected.extend(["BRANCH " + name] * 2)
        if not name.endswith("/B2"):
            expected.append("A 10 HEAD REFERENCE NOT SET")
        expected.append("B 10 TAIL REFERENCE NOT SET")
        if name.endswith("/B2") or name.startswith(("/IO-NORTH", "/IO-UP")):
            expected.append("C540 THIS BRANCH HAS NO COMPONENTS")
        expected.append("END")
    require(lines == expected + ["CHECK-DONE"], "Unexpected CHECK CE")


def compare(root):
    sides = [root / side / "export" for side in ("native", "writer")]
    for file in ["attributes.log", "check.log", *(case + ".rvm" for case in PIPES)]:
        require(not (sides[0] / file).samefile(sides[1] / file), f"Shared input {file}")
    a, b = [(s / "attributes.log").read_bytes() for s in sides]
    require(a == b, "Q ATT logs differ")
    rows = validate_log(a)
    for s in sides:
        check_ce(s / "check.log")
    results = {}
    for case in PIPES:
        x, y = [geometry((s / (case + ".rvm")).read_bytes(), case) for s in sides]
        require(x == y, f"{case} RVM differs outside HEAD timestamp")
        results[case] = dict(primitives=len(EXPECTED[case]), normalized_sha256=hashlib.sha256(x).hexdigest())
    return dict(
        result="PASS",
        q_att_rows=rows,
        total_rows=sum(rows.values()),
        attribute_sha256=hashlib.sha256(a).hexdigest(),
        geometry=results,
    )


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    args = cli.parse_args()
    try:
        print(json.dumps(compare(args.root), indent=2))
    except (ValueError, OSError, IndexError, StopIteration, struct.error) as error:
        cli.exit(1, f"FAIL: {error}\n")
