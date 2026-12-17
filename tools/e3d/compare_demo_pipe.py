"""Compare the AMS DN65 demo with a separately saved, native E3D 3.1 pipe."""
import argparse
import hashlib
import json
import math
import re
import struct
from pathlib import Path

def require(ok, message):
    if not ok:
        raise ValueError(message)


START = (50000, 50000, 50000)
CORNER = (54000, 50000, 50000)
ARRIVE = (53905, 50000, 50000)
LEAVE = (54000, 50095, 50000)
TAIL = (54000, 52000, 50000)
TOLERANCE_MM = 0.01  # RVM stores world positions as single-precision metres.


def primitive(body):
    kind = struct.unpack_from(">I", body)[0]
    require(kind in (4, 8), f"Unexpected RVM primitive {kind}")
    values = struct.unpack(">21f" if kind == 4 else ">20f", body[4:])
    require(all(map(math.isfinite, values)), "Non-finite RVM primitive")
    # Transform basis columns map local mm to metres. Translation is already in metres.
    x, y, z, centre = [values[i:i + 3] for i in range(0, 12, 3)]
    for axis in (x, y, z):
        require(abs(math.hypot(*axis) - 0.001) < 1e-9, "Unexpected RVM scale")
    for u, v in ((x, y), (x, z), (y, z)):
        require(abs(sum(a * b for a, b in zip(u, v))) < 1e-12, "Skewed RVM transform")

    def world(a, b, c):
        return [1000 * (o + a * i + b * j + c * k) for o, i, j, k in zip(centre, x, y, z)]

    if kind == 8:
        radius, length = values[18:]
        require(radius == 36.5 and length > 0, "Wrong local radius or length")
        half = length / 2
        require(values[12:18] == (-radius, -radius, -half, radius, radius, half), "Wrong local bounds or length")
        ends = sorted([world(0, 0, -half), world(0, 0, half)])
        return kind, ends, length

    bend, radius, sweep = values[18:]
    require(bend == 95 and radius == 36.5, "Wrong elbow radii")
    require(abs(sweep - math.pi / 2) < 1e-6, "Wrong elbow sweep")
    expected = (0, 0, -radius, bend + radius, bend + radius, radius)
    require(math.dist(values[12:18], expected) < TOLERANCE_MM, "Wrong elbow bounds")
    # A circular torus sweeps from local +X towards +Y. Its start may be the leave port.
    ends = sorted([world(bend, 0, 0), world(bend * math.cos(sweep), bend * math.sin(sweep), 0)])
    require(math.dist(world(0, 0, 0), (53905, 50095, 50000)) < TOLERANCE_MM, "Wrong elbow centre")
    return kind, ends, bend


def validate_geometry(parts, elbow):
    expected = [(8, START, ARRIVE, 3905), (4, ARRIVE, LEAVE, 95), (8, LEAVE, TAIL, 1905)] if elbow else [
        (8, START, CORNER, 4000)]
    require(len(parts) == len(expected), "Unexpected primitive count")
    for (kind, ends, size), (wanted, start, end, length) in zip(parts, expected):
        require(kind == wanted and size == length, "Wrong primitive type or length")
        require(math.dist(ends[0], start) < TOLERANCE_MM and math.dist(ends[1], end) < TOLERANCE_MM,
                "Wrong world endpoints")
    report = {
        "cylinders": 2 if elbow else 1, "outside_diameter_mm": 73.0,
        "endpoints_mm": [[round(v, 3) for v in p] for p in (parts[0][1][0], parts[-1][1][1])],
    }
    if elbow:
        gaps = [math.dist(left[1][1], right[1][0]) for left, right in zip(parts, parts[1:])]
        require(max(gaps) < TOLERANCE_MM, "Disconnected RVM primitives")
        report.update(straight_lengths_mm=[parts[0][2], parts[2][2]],
                      bend_radius_mm=parts[1][2], angle_degrees=90,
                      centreline_length_mm=round(parts[0][2] + parts[2][2] + math.pi * parts[1][2] / 2, 3),
                      joint_gaps_mm=[round(gap, 6) for gap in gaps])
    else:
        report["length_mm"] = parts[0][2]
    return report


def read_rvm(data, pipe, elbow):
    """Read the two DN65 export layouts produced by the demo macros."""
    branch = pipe + "/B1"
    owners = ["TUBE 1 of BRANCH " + branch]
    if elbow:
        owners.extend([branch + "/E1", "TUBE 2 of BRANCH " + branch])
    parts = []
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
            require(len(parts) < len(owners), "Unexpected extra RVM primitive")
            require(stack == ["/1RX03-PIPEBJ", "/1RX03-MSUP", pipe, branch, owners[len(parts)]],
                    "Wrong tube owner")
            parts.append(primitive(body))
        elif tag == "END:":
            require(not stack and not any(data[end:]), "Unclosed container or nonzero trailing data")
            break
        offset = end
    layout = (["HEAD", "MODL"] + ["CNTB"] * 4 + ["CNTB", "PRIM", "CNTE"] * len(owners)
              + ["CNTE"] * 4 + ["COLR", "END:"])
    require(tags == layout, "Wrong RVM chunk layout")
    return normalized, validate_geometry(parts, elbow)


def validate_attributes(data, pipe, elbow):
    branch = pipe + "/B1"
    lines = data.decode("utf-8-sig").splitlines()
    require(lines[:1] == ["PIPE-START"] and lines[-2:] == ["GEOMETRY-START", "PIPE-EXPORTED"],
            "Incomplete E3D export")
    markers = ["PIPE-START", "BRANCH-START"] + (["ELBOW-START"] if elbow else []) + ["GEOMETRY-START"]
    for marker in markers:
        require(lines.count(marker) == 1, f"Missing or duplicate {marker}")
    sections = [lines[lines.index(a) + 1:lines.index(b)] for a, b in zip(markers, markers[1:])]
    counts, refs, fields = {}, {}, {}
    for (noun, size), section in zip([("PIPE", 79), ("BRAN", 107), ("ELBO", 60)], sections):
        start = section.index("Attributes") + 1
        end = section.index("Members", start) if "Members" in section[start:] else len(section)
        rows = section[start:end]
        require(len(rows) == size and "Type " + noun in rows, f"Incomplete {noun} Q ATT")
        counts[noun] = len(rows)
        fields[noun] = set(rows)
        ref, = [line.removeprefix("Ref =") for line in section[:start] if line.startswith("Ref =")]
        refs[noun] = ref
    require({"Name " + pipe, "Owner /1RX03-MSUP", "Pspec /UAC1"} <= fields["PIPE"]
            and " 1 BRAN 1 " + branch in sections[0], "Wrong PIPE")
    require({"Name " + branch, "Owner " + pipe, "Pspec /UAC1", "Hstube /UAC1/CPP00124:P,65",
             "Hbore 65mm", "Tbore 65mm", "Hdirection E", "Tdirection S" if elbow else "Tdirection W",
             "Hposition E 50000mm N 50000mm U 50000mm",
             f"Tposition E 54000mm N {52000 if elbow else 50000}mm U 50000mm"} <= fields["BRAN"],
            "Wrong BRAN")
    if elbow:
        require(" 1 ELBO 1 " + branch + "/E1" in sections[1], "Missing BRAN member")
        require({"Name " + branch + "/E1", "Owner " + branch, "Orientation Y is N and Z is U",
                 "Position E 54000mm N 50000mm U 50000mm", "Angle 90degree", "Arrive 1", "Leave 2",
                 "Spref /UAC1/CPE00508:EL,65,65", "Lstube /UAC1/CPP00124:P,65"} <= fields["ELBO"],
                "Wrong ELBO")
        ports = [s for s in sections[2] if s.startswith(("Pposition ", "Pdirection "))]
        require(ports == ["Pposition E 53905mm N 50000mm U 50000mm", "Pposition E 54000mm N 50095mm U 50000mm",
                          "Pdirection W", "Pdirection N"], "Wrong elbow ports")
    return counts, refs


def validate_elbow(root, refs):
    lines = (root / "export/check.log").read_text(encoding="utf-8-sig").splitlines()
    check = [" ".join(line.split()) for line in lines if not line.startswith("Date ")]
    require(check == ["BRANCH /IO-L-065/B1"] * 2 + ["A 10 HEAD REFERENCE NOT SET",
            "B 10 TAIL REFERENCE NOT SET", "END", "CHECK-DONE"], "Unexpected CHECK CE diagnostic")
    entries = json.loads((root / "spamap.json").read_bytes())
    branch = [int(v) for v in refs["BRAN"].split("/")]
    fitting = [int(v) for v in refs["ELBO"].split("/")]
    # SPAMAP box coordinates are tenths of a millimetre.
    require(entries == {
        "BRAN": [[1400499635, *branch, 1, 500000, 499635, 499635, 539050, 500365, 500365, 2]],
        "ELBO": [[1400499635, *fitting, 0, 539050, 499635, 499635, 540365, 500950, 500365, 2],
                 [1400499635, *fitting, 1, 539635, 500950, 499635, 540365, 520000, 500365, 2]],
    }, "Wrong SPAMAP entries")


def compare(native, writer, shape="Straight"):
    require(shape in ("Straight", "Elbow"), "Unknown pipe shape")
    elbow = shape == "Elbow"
    pipe = "/IO-L-065" if elbow else "/IO-DEMO-065"
    require(not native.samefile(writer), "Use distinct native and writer projects")
    files = ["export/attributes.log", "export/pipe.rvm", "PIPE.json", "BRAN.json"]
    if elbow:
        files += ["ELBO.json", "export/check.log", "spamap.json"]
    for file in files:
        require(not (native / file).samefile(writer / file), f"Shared comparison input: {file}")
    logs = [(p / "export/attributes.log").read_bytes() for p in (native, writer)]
    counts, refs = validate_attributes(logs[0], pipe, elbow)
    validate_attributes(logs[1], pipe, elbow)
    if logs[0] != logs[1]:
        for i, (a, b) in enumerate(zip(*(d.splitlines() for d in logs)), 1):
            require(a == b, f"Q ATT line {i}: {a!r} != {b!r}")
        raise ValueError("E3D attribute logs differ")
    if elbow:
        for root in (native, writer):
            validate_elbow(root, refs)
    descriptors = {}
    sizes = {"PIPE": 66, "BRAN": 98, "ELBO": 68}
    for noun, ref in refs.items():
        a, b = [(p / (noun + ".json")).read_bytes() for p in (native, writer)]
        require(a == b, f"{noun} descriptors differ")
        doc = json.loads(a)
        require(doc["noun_name"] == noun and len(doc["attributes"]) == sizes[noun], f"Incomplete {noun}")
        require(ref == doc["refno"]["display"], f"Wrong {noun} reference")
        descriptors[noun] = sizes[noun]
    a, b = [(p / "export/pipe.rvm").read_bytes() for p in (native, writer)]
    reference, geometry = read_rvm(a, pipe, elbow)
    candidate, _ = read_rvm(b, pipe, elbow)
    require(reference == candidate, "RVM differs outside the export timestamp")
    report = {
        "result": "PASS", "pipe": pipe, "branch": pipe + "/B1", "nominal_bore_mm": 65,
        "native": str(native), "writer": str(writer), "q_att_rows": counts,
        "attribute_log_sha256": hashlib.sha256(logs[0]).hexdigest(),
        "identical_descriptor_attributes": descriptors, "geometry": geometry,
        "rvm_bytes": len(a), "ignored_field": "HEAD export timestamp",
        "different_byte_offsets": [i for i, (u, v) in enumerate(zip(a, b)) if u != v],
        "normalized_rvm_sha256": hashlib.sha256(reference).hexdigest(),
    }
    if elbow:
        report.update(elbow=pipe + "/B1/E1", references=refs, spatial_entries=3,
                      check_ce=["A10 open head", "B10 open tail"])
    return report


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("native", type=Path)
    cli.add_argument("writer", type=Path)
    cli.add_argument("--shape", choices=("Straight", "Elbow"), default="Straight", type=str.capitalize)
    args = cli.parse_args()
    try:
        print(json.dumps(compare(args.native, args.writer, args.shape), indent=2))
    except (OSError, ValueError, KeyError, TypeError, struct.error) as exc:
        cli.exit(1, f"FAIL: {exc}\n")
