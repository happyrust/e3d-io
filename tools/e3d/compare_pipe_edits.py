"""Verify each independent TTY reopen of an E3D-edited writer pipe and an IO-edited E3D pipe."""

import argparse
import hashlib
import json
import math
import re
import struct
from pathlib import Path

from compare_demo_pipe import primitive, require
from verify_pipe_evidence import spatial, value

LENGTHS = {"rename": 4000, "extend": 6500, "shorten": 3000, "turn": None, "remove": 4000}


def model(data, length):
    stack, parts = [], []
    offset = 0
    tags = []
    norm = None
    while offset + 28 <= len(data):
        tag = bytes(struct.unpack_from(">4I", data, offset)).decode("ascii")
        end, _, version = struct.unpack_from(">3I", data, offset + 16)
        require(offset + 28 <= end <= len(data) and end % 4 == 0, "invalid RVM chunk")
        body = data[offset + 28 : end]
        tags.append(tag)
        if tag == "HEAD":
            require(offset == 0 and version == 2, "unexpected HEAD")
            pos = 0
            for i in range(5):
                size = struct.unpack_from(">I", body, pos)[0] * 4
                pos += 4
                if i == 2:
                    require(
                        re.fullmatch(
                            rb"[A-Za-z]{3} [A-Za-z]{3} [ 0-9]\d \d\d:\d\d:\d\d \d{4}", body[pos : pos + size]
                        ),
                        "bad timestamp",
                    )
                    j = 28 + pos
                    norm = data[:j] + bytes(size) + data[j + size :]
                pos += size
            require(pos == len(body), "bad HEAD")
        elif tag == "CNTB":
            size = struct.unpack_from(">I", body)[0] * 4
            require(size + 20 == len(body), "bad name")
            stack.append(body[4 : 4 + size].rstrip(b"\0").decode())
        elif tag == "CNTE":
            require(stack, "bad hierarchy")
            stack.pop()
        elif tag == "PRIM":
            owner = [
                "TUBE 1 of BRANCH /IO-DEMO-065/B1",
                "/IO-LIFE-065/E1",
                "TUBE 2 of BRANCH /IO-DEMO-065/B1",
            ][len(parts)]
            require(
                stack == ["/1RX03-PIPEBJ", "/1RX03-MSUP", "/IO-LIFE-065", "/IO-DEMO-065/B1", owner],
                "wrong owner",
            )
            parts.append(primitive(body, (53905, 50095, 50000)))
        elif tag == "END:":
            require(not stack and not any(data[end:]), "unclosed hierarchy")
            break
        offset = end
    require(
        tags[:2] == ["HEAD", "MODL"]
        and tags[-2:] == ["COLR", "END:"]
        and all(t in {"CNTB", "CNTE", "PRIM"} for t in tags[2:-2]),
        "bad RVM sequence",
    )
    start = (50000, 50000, 50000)
    expected = (
        [(8, start, (50000 + length, 50000, 50000), length)]
        if length
        else [
            (8, start, (53905, 50000, 50000), 3905),
            (4, (53905, 50000, 50000), (54000, 50095, 50000), 95),
            (8, (54000, 50095, 50000), (54000, 52000, 50000), 1905),
        ]
    )
    require(len(expected) == len(parts), "wrong number of primitives")
    for part, (kind, a, b, span) in zip(parts, expected):
        ends = sorted(part.ends)
        require(
            part.kind == kind
            and part.size == span
            and part.radii == (36.5,)
            and math.dist(ends[0], a) < 0.01
            and math.dist(ends[1], b) < 0.01,
            "bad edited geometry",
        )
    return norm


def check(root):
    results = {}
    for session, (name, length) in enumerate(LENGTHS.items(), 1216):
        a, b = [root / side / ("export-" + name) for side in ("native", "writer")]
        for filename in ("attributes.log", "check.log", "pipe.rvm"):
            require(not (a / filename).samefile(b / filename), "shared comparison input")
        raw = (a / "attributes.log").read_bytes()
        require(raw == (b / "attributes.log").read_bytes(), "different Q ATT " + name)
        lines = raw.decode("utf-8-sig").splitlines()
        require(
            lines[0] == "LIFE-BEGIN"
            and lines[-1] == "PIPE-EXPORTED"
            and "Name /IO-LIFE-065" in lines
            and "Description IO-EDIT" in lines
            and "Name /IO-DEMO-065/B1" in lines
            and "Owner /IO-LIFE-065" in lines
            and "Ref =24384/26731" in lines
            and "Ref =24384/26732" in lines
            and " 1 BRAN 1 /IO-DEMO-065/B1" in lines,
            "incorrect identity",
        )
        counts = []
        for i, marker in enumerate(lines):
            if marker == "Attributes":
                counts.append(
                    next(j for j, l in enumerate(lines[i + 1 :]) if l.startswith(("Members", "Pposition ")))
                )
        require(counts == ([79, 107] if length else [79, 107, 60]), "incomplete attribute comparison")
        if not length:
            require("Name /IO-LIFE-065/E1" in lines and " 1 ELBO 1 /IO-LIFE-065/E1" in lines, "missing elbow")
        curves = []
        for folder in (a, b):
            diagnostics = [
                " ".join(line.split())
                for line in (folder / "check.log").read_text(encoding="utf-8-sig").splitlines()
                if not line.startswith("Date ")
            ]
            expected = ["BRANCH /IO-DEMO-065/B1"] + [
                "A 10 HEAD REFERENCE NOT SET",
                "B 10 TAIL REFERENCE NOT SET",
            ]
            if length:
                expected += ["C540 THIS BRANCH HAS NO COMPONENTS"]
            if name == "turn":
                expected.insert(0, "BRANCH /IO-DEMO-065/B1")
            require(diagnostics == expected + ["END", "CHECK-DONE"], "unexpected CHECK CE")
            spatial(
                folder.parent / name / "spatial.json",
                "24384/26732",
                session,
                int(length is None),
                1 if length else 3,
            )
            curves.append(model((folder / "pipe.rvm").read_bytes(), length))
        require(curves[0] == curves[1], "different edited RVM")
        commit = value(root / "writer" / name / "commit.json")
        preview = value(root / "writer" / name / "preview.json")
        require(
            preview["dry_run"]
            and preview["commit"] is None
            and not commit["dry_run"]
            and commit["commit"]["written"]["sesno"] == session
            and commit["commit"]["previous"]["sesno"] == session - 1,
            "bad session",
        )
        diff = value(root / f"session-{session}.json")
        require(diff["session_a"] == diff["session_b"] == session, "wrong raw diff")
        results[name] = dict(
            session=session,
            attributes=sum(counts),
            rvm_sha256=hashlib.sha256(curves[0]).hexdigest(),
            strict_database_pass=diff["summary"]["pass"],
        )
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    print(json.dumps(check(p.parse_args().root), indent=2))
