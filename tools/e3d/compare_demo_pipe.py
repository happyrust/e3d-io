"""Compare the AMS DN65 demo with a separately saved, native E3D 3.1 pipe."""
import argparse
import hashlib
import json
import math
import re
import struct
from pathlib import Path

PIPE = "/IO-DEMO-065"
BRANCH = PIPE + "/B1"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read_rvm(data):
    """Parse the single-cylinder export profile used by demo_pipe_export.mac."""
    offset = 0
    stack = []
    tags = []
    while True:
        require(offset + 28 <= len(data), f"Truncated RVM chunk at offset {offset}")
        code = struct.unpack_from(">4I", data, offset)
        require(all(32 <= c < 127 for c in code), f"Invalid RVM tag at offset {offset}")
        tag = bytes(code).decode("ascii")
        end, _, version = struct.unpack_from(">3I", data, offset + 16)
        require(offset + 28 <= end <= len(data) and end % 4 == 0, f"Invalid {tag} offset")
        body = data[offset + 28:end]
        tags.append(tag)
        if tag == "HEAD":
            require(len(tags) == 1 and version == 2, "Expected E3D HEAD v2")
            # Five length-prefixed strings. Only the third is the export clock.
            pos = 0
            for field in range(5):
                size = struct.unpack_from(">I", body, pos)[0] * 4
                pos += 4
                if field == 2:
                    stamp = body[pos:pos + size]
                    require(re.fullmatch(rb"[A-Za-z]{3} [A-Za-z]{3} [ 0-9]\d \d\d:\d\d:\d\d \d{4}", stamp),
                            "Invalid RVM timestamp")
                    start = offset + 28 + pos
                    normalized = data[:start] + bytes(size) + data[start + size:]
                pos += size
            require(pos == len(body), "Invalid RVM header")
        elif tag == "CNTB":
            length = struct.unpack_from(">I", body)[0] * 4
            require(len(body) == length + 20, "Invalid container")
            stack.append(body[4:4 + length].rstrip(b"\0").decode("utf8"))
        elif tag == "CNTE":
            require(stack, "Unexpected container end")
            stack.pop()
        elif tag == "PRIM":
            require(stack == ["/1RX03-PIPEBJ", "/1RX03-MSUP", PIPE, BRANCH, "TUBE 1 of BRANCH " + BRANCH],
                    "Wrong tube owner")
            kind, *values = struct.unpack(">I20f", body)
            require(kind == 8 and all(map(math.isfinite, values)), "Expected a finite cylinder")
            # The RVM transform maps local mm into world metres. The cylinder axis is local Z.
            x, y, z, centre = [values[i:i + 3] for i in range(0, 12, 3)]
            radius, length = values[-2:]
            require((radius, length) == (36.5, 4000.0), "Wrong local radius or length")
            require(values[12:18] == [-radius, -radius, -2000, radius, radius, 2000], "Wrong local bounds")
            for axis in (x, y, z):
                require(abs(math.hypot(*axis) - 0.001) < 1e-9, "Unexpected RVM scale")
            for u, v in ((x, y), (x, z), (y, z)):
                require(abs(sum(a * b for a, b in zip(u, v))) < 1e-12, "Skewed RVM transform")
            ends = sorted([[1000 * (c + sign * length * a / 2) for c, a in zip(centre, z)]
                           for sign in (-1, 1)])
            expected = [[50000, 50000, 50000], [54000, 50000, 50000]]
            require(all(math.dist(p, q) < 0.01 for p, q in zip(ends, expected)), "Wrong world endpoints")
        elif tag == "END:":
            require(not stack and not any(data[end:]), "Unclosed container or nonzero trailing data")
            break
        offset = end
    require(tags == ["HEAD", "MODL"] + ["CNTB"] * 5 + ["PRIM"] + ["CNTE"] * 5 + ["COLR", "END:"],
            "Expected one tube in the AMS site/zone/pipe/branch hierarchy")
    return normalized, {
        "cylinders": 1, "outside_diameter_mm": 2 * radius, "length_mm": length,
        "endpoints_mm": [[round(v, 3) for v in p] for p in ends],
    }


def compare(native, writer):
    require(not native.samefile(writer), "Use distinct native and writer projects")
    for file in ("export/attributes.log", "export/pipe.rvm", "PIPE.json", "BRAN.json"):
        require(not (native / file).samefile(writer / file), f"Shared comparison input: {file}")
    logs = [(p / "export/attributes.log").read_bytes() for p in (native, writer)]
    counts = {}
    for data in logs:
        lines = data.decode("utf-8-sig").splitlines()
        require(lines[:1] == ["PIPE-START"] and lines[-2:] == ["GEOMETRY-START", "PIPE-EXPORTED"],
                "Incomplete E3D export")
        pipe, branch = [i for i, line in enumerate(lines) if line == "Attributes"]
        fields = [lines[pipe + 1:lines.index("BRANCH-START")], lines[branch + 1:-2]]
        for name, rows, size in zip(("PIPE", "BRAN"), fields, (79, 107)):
            require(len(rows) == size and "Type " + name in rows, f"Incomplete {name} Q ATT")
            counts[name] = len(rows)
        require("Name " + PIPE in fields[0] and "Owner /1RX03-MSUP" in fields[0]
                and "Pspec /UAC1" in fields[0], "Wrong PIPE")
        require({"Name " + BRANCH, "Owner " + PIPE, "Pspec /UAC1", "Hstube /UAC1/CPP00124:P,65",
                 "Hbore 65mm", "Tbore 65mm", "Hdirection E", "Tdirection W",
                 "Hposition E 50000mm N 50000mm U 50000mm",
                 "Tposition E 54000mm N 50000mm U 50000mm"}.issubset(fields[1]), "Wrong BRAN")
    if logs[0] != logs[1]:
        for i, (a, b) in enumerate(zip(*(d.splitlines() for d in logs)), 1):
            require(a == b, f"Q ATT line {i}: {a!r} != {b!r}")
        raise ValueError("E3D attribute logs differ")
    descriptors = {}
    for noun, count in (("PIPE", 66), ("BRAN", 98)):
        a, b = [(p / (noun + ".json")).read_bytes() for p in (native, writer)]
        require(a == b, f"{noun} descriptors differ")
        doc = json.loads(a)
        require(doc["noun_name"] == noun and len(doc["attributes"]) == count, f"Incomplete {noun}")
        require("Ref =" + doc["refno"]["display"] in lines, f"Wrong {noun} reference")
        descriptors[noun] = count
    a, b = [(p / "export/pipe.rvm").read_bytes() for p in (native, writer)]
    reference, geometry = read_rvm(a)
    candidate, _ = read_rvm(b)
    require(reference == candidate, "RVM differs outside the export timestamp")
    return {
        "result": "PASS", "pipe": PIPE, "branch": BRANCH, "nominal_bore_mm": 65,
        "native": str(native), "writer": str(writer), "q_att_rows": counts,
        "attribute_log_sha256": hashlib.sha256(logs[0]).hexdigest(),
        "identical_descriptor_attributes": descriptors, "geometry": geometry,
        "rvm_bytes": len(a), "ignored_field": "HEAD export timestamp",
        "different_byte_offsets": [i for i, (u, v) in enumerate(zip(a, b)) if u != v],
        "normalized_rvm_sha256": hashlib.sha256(reference).hexdigest(),
    }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("native", type=Path)
    cli.add_argument("writer", type=Path)
    args = cli.parse_args()
    try:
        print(json.dumps(compare(args.native, args.writer), indent=2))
    except (OSError, ValueError, KeyError, struct.error) as exc:
        cli.exit(1, f"FAIL: {exc}\n")
