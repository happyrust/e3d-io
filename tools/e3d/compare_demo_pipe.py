"""Compare the AMS DN65 demo with a separately saved, native E3D 3.1 pipe."""
import argparse
import hashlib
import json
import math
import re
import struct
from pathlib import Path
from typing import NamedTuple


def require(ok, message):
    if not ok:
        raise ValueError(message)


START = (50000, 50000, 50000)
CORNER = (54000, 50000, 50000)
ARRIVE = (53905, 50000, 50000)
LEAVE = (54000, 50095, 50000)
TAIL = (54000, 52000, 50000)
TOLERANCE_MM = 0.01  # RVM stores world positions as single-precision metres.


PIPES = {"Straight": "/IO-DEMO-065", "Elbow": "/IO-L-065", "Valve": "/IO-V-065", "Nozzle": "/IO-N-065"}
# ID, noun, X at the component origin, P1 and P2 X in mm. P1 is the flange face.
VALVE_MEMBERS = {
    "F1": ("FLAN", 51000, 51000, 50888.88),
    "G1": ("GASK", 51000, 51000, 51003.2),
    "F2": ("FLAN", 51003.2, 51003.2, 51114.32),
    "V1": ("VALV", 52000, 51892, 52108),
    "F3": ("FLAN", 53000, 53000, 52888.88),
    "G2": ("GASK", 53000, 53000, 53003.2),
    "F4": ("FLAN", 53003.2, 53003.2, 53114.32),
}
VALVE_SPECS = {"FLAN": "/UAC1/CPF00016:FW,65,65", "GASK": "/UAC1/CPG00341:GA,65",
               "VALV": "/UAC1/LDVJ22BNN0-D16:65x65"}
TUBE = "/UAC1/CPP00124:P,65"


# Station and offset are measured from the first nozzle along N34W and W34S.
NOZZLES = {"N1": ("24381/57710", "H", 0), "N4": ("24381/57713", "T", 429)}
NOZZLE_OWNER = "/-RX-CCV-001RF"
LOOP_HEAD = (9765.34995042361, 9341.290308035961, -4004.8)
LOOP_DIR = (-math.sin(math.radians(34)), math.cos(math.radians(34)), 0)


def loop_point(station, offset=0, rise=0):
    x, y, z = LOOP_HEAD
    dx, dy, _ = LOOP_DIR
    return (x + station * dx - offset * dy, y + station * dy + offset * dx, z + rise)


# Corner, arrive, leave, arc centre and the two port directions in flow order.
LOOP_BENDS = {
    "E1": (loop_point(4000), loop_point(3905), loop_point(4000, 95), loop_point(3905, 95), "S 34 E", "W 34 S"),
    "E2": (loop_point(4000, 429), loop_point(4000, 334), loop_point(3905, 429), loop_point(3905, 334), "E 34 N", "S 34 E"),
}


class Primitive(NamedTuple):
    kind: int
    ends: list
    size: float
    radii: tuple


def primitive(body, bend_centre, elbow_radii=(95, 36.5)):
    kind = struct.unpack_from(">I", body)[0]
    sizes = {4: 21, 5: 20, 7: 27, 8: 20}
    require(kind in sizes, f"Unexpected RVM primitive {kind}")
    values = struct.unpack(f">{sizes[kind]}f", body[4:])
    require(all(map(math.isfinite, values)), "Non-finite RVM primitive")
    # Transform basis columns map local mm to metres. Translation is already in metres.
    x, y, z, centre = [values[i:i + 3] for i in range(0, 12, 3)]
    for axis in (x, y, z):
        require(abs(math.hypot(*axis) - 0.001) < 1e-9, "Unexpected RVM scale")
    for u, v in ((x, y), (x, z), (y, z)):
        require(abs(sum(a * b for a, b in zip(u, v))) < 1e-12, "Skewed RVM transform")

    def world(a, b, c):
        return [1000 * (o + a * i + b * j + c * k) for o, i, j, k in zip(centre, x, y, z)]

    if kind != 4:
        if kind == 7:  # Concentric, unsheared snouts in this catalogue.
            r1, r2, length, *offsets = values[18:]
            require(not any(offsets), "Offset or sheared snout")
            radii = (r1, r2)
        else:
            radius, length = values[18:]
            radii = (radius,)
        require(min(radii) > 0 and (length > 0 or kind == 7 and length == 0), "Wrong local radius or length")
        radius = max(radii)
        lo, hi = (0, length) if kind == 5 else (-length / 2, length / 2)
        require(values[12:18] == (-radius, -radius, lo, radius, radius, hi), "Wrong local bounds or length")
        return Primitive(kind, [world(0, 0, lo), world(0, 0, hi)], length, radii)

    require(bend_centre is not None, "Unexpected elbow")
    bend, radius, sweep = values[18:]
    require((bend, radius) == elbow_radii, "Wrong elbow radii")
    require(abs(sweep - math.pi / 2) < 1e-6, "Wrong elbow sweep")
    expected = (0, 0, -radius, bend + radius, bend + radius, radius)
    require(math.dist(values[12:18], expected) < TOLERANCE_MM, "Wrong elbow bounds")
    # A circular torus sweeps from local +X towards +Y. Its start may be the leave port.
    ends = [world(bend, 0, 0), world(bend * math.cos(sweep), bend * math.sin(sweep), 0)]
    require(math.dist(world(0, 0, 0), bend_centre) < TOLERANCE_MM, "Wrong elbow centre")
    return Primitive(kind, ends, bend, (radius,))


def validate_geometry(parts, elbow):
    # On these two routes coordinates increase along the centreline, including the bend.
    parts = [part._replace(ends=sorted(part.ends)) for part in parts]
    expected = [(8, START, ARRIVE, 3905), (4, ARRIVE, LEAVE, 95), (8, LEAVE, TAIL, 1905)] if elbow else [
        (8, START, CORNER, 4000)]
    require(len(parts) == len(expected), "Unexpected primitive count")
    for (kind, ends, size, radii), (wanted, start, end, length) in zip(parts, expected):
        require(radii == (36.5,), "Wrong pipe radius")
        require(kind == wanted and size == length, "Wrong primitive type or length")
        require(math.dist(ends[0], start) < TOLERANCE_MM and math.dist(ends[1], end) < TOLERANCE_MM,
                "Wrong world endpoints")
    report = {
        "cylinders": 2 if elbow else 1, "outside_diameter_mm": 73.0,
        "endpoints_mm": [[round(v, 3) for v in p] for p in (parts[0].ends[0], parts[-1].ends[1])],
    }
    if elbow:
        gaps = [math.dist(left.ends[1], right.ends[0]) for left, right in zip(parts, parts[1:])]
        require(max(gaps) < TOLERANCE_MM, "Disconnected RVM primitives")
        report.update(straight_lengths_mm=[parts[0].size, parts[2].size],
                      bend_radius_mm=parts[1].size, angle_degrees=90,
                      centreline_length_mm=round(parts[0].size + parts[2].size + math.pi * parts[1].size / 2, 3),
                      joint_gaps_mm=[round(gap, 6) for gap in gaps])
    else:
        report["length_mm"] = parts[0].size
    return report


def check_axis(part, radii, start, end):
    require(math.dist(part.radii, radii) < 1e-4, "Wrong component radius")
    require(abs(part.size - math.dist(start, end)) < 1e-4, "Wrong component length")
    require(math.dist(part.ends[0], start) < TOLERANCE_MM and math.dist(part.ends[1], end) < TOLERANCE_MM,
            "Wrong world endpoints")


def validate_valve(groups, loop):
    # The first leg uses the same valve stations for both fixtures.
    def line(x, z=50000):
        return loop_point(x - 50000, rise=z - 50000) if loop else (x, 50000, z)

    # Measure both ends of each component along the flow path, including the empty gasket containers.
    spans = {}
    lengths = []
    for i, (left, right) in enumerate([(50000, 50888.88), (51114.32, 51892),
                                       (52108, 52888.88), (53114.32, 53905 if loop else 54000)], 1):
        key = f"TUBE {i}"
        tube, = groups[key]
        check_axis(tube, (36.5,), line(right), line(left))
        spans[key] = tube.ends[::-1]
        lengths.append(round(tube.size, 3))

    for key, (noun, origin, p1, p2) in VALVE_MEMBERS.items():
        if noun == "FLAN":
            disk, neck = groups[key]
            seam = line(origin + (48 if p2 > p1 else -48))
            check_axis(disk, (122,), line(p1), seam)
            check_axis(neck, (62, 36.5), seam, line(p2))
            require(math.dist(disk.ends[1], neck.ends[0]) < TOLERANCE_MM, "Disconnected flange neck")
            spans[key] = [disk.ends[0], neck.ends[1]] if p1 < p2 else [neck.ends[1], disk.ends[0]]
        elif noun == "GASK":
            spans[key] = [line(p1), line(p2)]  # Ports checked independently in Q P1/P2.
        else:
            left, right, cap1, cap2, lower, upper, stem, cover = groups[key]
            check_axis(left, (83, 36.5), line(51956.8), line(p1))
            check_axis(right, (83, 36.5), line(52043.2), line(p2))
            # E3D emits two zero-length snouts at the valve welds.
            check_axis(cap1, (36.5, 36.5), line(p1), line(p1))
            check_axis(cap2, (36.5, 36.5), line(p2), line(p2))
            check_axis(lower, (86.4,), line(origin), line(origin, 49900.4))
            check_axis(upper, (86.4,), line(origin), line(origin, 50099.6))
            check_axis(stem, (54,), line(origin), line(origin, 50166))
            check_axis(cover, (86.4,), line(origin, 50132.8), line(origin, 50166))
            spans[key] = [left.ends[1], right.ends[1]]

    if loop:
        for key, (_, arrive, leave, _, _, _) in LOOP_BENDS.items():
            bend, = groups[key]
            spans[key] = bend.ends[::-1]
            require(math.dist(spans[key][0], arrive) < TOLERANCE_MM
                    and math.dist(spans[key][1], leave) < TOLERANCE_MM, f"Wrong {key} world endpoints")
        for key, start, end in [("TUBE 5", loop_point(4000, 95), loop_point(4000, 334)),
                                ("TUBE 6", loop_point(3905, 429), loop_point(0, 429))]:
            tube, = groups[key]
            check_axis(tube, (36.5,), end, start)
            spans[key] = tube.ends[::-1]
            lengths.append(round(tube.size, 3))

    path = [spans[key] for key in groups]
    gaps = [math.dist(a[1], b[0]) for a, b in zip(path, path[1:])]
    require(max(gaps) < TOLERANCE_MM, "Disconnected valve assembly")
    report = {
        "containers": len(groups), "primitives": sum(map(len, groups.values())),
        "straight_lengths_mm": lengths, "outside_diameter_mm": 73, "flanges": 4,
        "gasket_face_gaps_mm": [round(math.dist(spans[a][1], spans[b][0]), 3)
                                for a, b in (("F1", "F2"), ("F3", "F4"))],
        "valve_length_mm": round(math.dist(*spans["V1"]), 3),
        "joint_gaps_mm": [round(gap, 6) for gap in gaps],
        "endpoints_mm": [[round(v, 3) for v in p] for p in (path[0][0], path[-1][1])],
    }
    if loop:
        ends = [loop_point(0, offset) for _, _, offset in NOZZLES.values()]
        errors = [math.dist(a, b) for a, b in zip(ends, (path[0][0], path[-1][1]))]
        require(max(errors) < TOLERANCE_MM, "Disconnected nozzle")
        report.update(nozzle_endpoints_mm=[[round(v, 6) for v in p] for p in ends],
                      nozzle_gaps_mm=[round(err, 6) for err in errors],
                      elbows=2, bend_radius_mm=95, angle_degrees=90)
    return report


def container_layout(shape):
    if shape == "Nozzle":
        return container_layout("Valve") | {"E1": [4], "TUBE 5": [8], "E2": [4], "TUBE 6": [8]}
    if shape == "Valve":
        return {"TUBE 1": [8], "F1": [8, 7], "G1": [], "F2": [8, 7], "TUBE 2": [8],
                "V1": [7, 7, 7, 7, 5, 5, 8, 8], "TUBE 3": [8], "F3": [8, 7],
                "G2": [], "F4": [8, 7], "TUBE 4": [8]}
    if shape == "Elbow":
        return {"TUBE 1": [8], "E1": [4], "TUBE 2": [8]}
    return {"TUBE 1": [8]}


def read_groups(data, pipe, layout, bend_centres):
    branch = pipe + "/B1"
    hierarchy = ["/1RX03-PIPEBJ", "/1RX03-MSUP", pipe, branch]
    owners = list(layout)
    groups = {}
    current = None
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
            if len(stack) == 5:
                require(len(groups) < len(owners), "Unexpected container")
                key = owners[len(groups)]
                name = key + " of BRANCH " + branch if key.startswith("TUBE ") else branch + "/" + key
                require(stack == hierarchy + [name], f"Wrong tube owner or member order at {key}")
                current = groups[key] = []
        elif tag == "CNTE":
            require(stack, "Unexpected container end")
            current = None
            stack.pop()
        elif tag == "PRIM":
            require(current is not None and len(stack) == 5, "Wrong primitive depth")
            centre = bend_centres.get(key)
            current.append(primitive(body, centre))
        elif tag == "END:":
            require(not stack and not any(data[end:]), "Unclosed container or nonzero trailing data")
            break
        offset = end
    expected = ["HEAD", "MODL"] + ["CNTB"] * 4
    for kinds in layout.values():
        expected += ["CNTB"] + ["PRIM"] * len(kinds) + ["CNTE"]
    require(tags == expected + ["CNTE"] * 4 + ["COLR", "END:"], "Wrong RVM chunk layout")
    require({key: [p.kind for p in parts] for key, parts in groups.items()} == layout, "Wrong primitive layout")
    return normalized, groups


def read_rvm(data, pipe, shape):
    layout = container_layout(shape)
    centres = {key: LOOP_BENDS[key][3] if shape == "Nozzle" and key in LOOP_BENDS else (53905, 50095, 50000)
               for key in layout}
    normalized, groups = read_groups(data, pipe, layout, centres)
    if shape in ("Valve", "Nozzle"):
        return normalized, validate_valve(groups, shape == "Nozzle")
    return normalized, validate_geometry([parts[0] for parts in groups.values()], shape == "Elbow")


def elements(shape):
    nouns = {"PIPE": "PIPE", "BRAN": "BRAN"}
    if shape == "Elbow":
        nouns["ELBO"] = "ELBO"
    if shape in ("Valve", "Nozzle"):
        nouns.update({key: member[0] for key, member in VALVE_MEMBERS.items()})
    if shape == "Nozzle":
        nouns.update(dict.fromkeys(LOOP_BENDS, "ELBO"))
        nouns.update(dict.fromkeys(NOZZLES, "NOZZ"))
    return nouns


def nozzle_name(key):
    return f"NOZZLE {key[1:]} of SUBEQUIPMENT {NOZZLE_OWNER}"


def check_ports(section, key, ports):
    actual = [s for s in section if s.startswith(("Pposition ", "Pdirection ", "Ppbore ", "Ppconnect "))]
    require(len(actual) == 4 * len(ports), f"Incomplete {key} ports")
    for i, (point, direction, connection) in enumerate(ports):
        pos, *attrs = actual[4 * i:4 * i + 4]
        match = re.fullmatch(r"Pposition E ([\d.]+)mm N ([\d.]+)mm D ([\d.]+)mm", pos)
        require(match and math.dist(tuple(map(float, match.groups())), (point[0], point[1], -point[2])) < 0.000003
                and attrs == ["Pdirection " + direction, "Ppbore 65mm", "Ppconnect " + connection],
                f"Wrong {key} ports")


def validate_valve_attributes(branch, sections, fields, loop):
    members = {key: info[0] for key, info in VALVE_MEMBERS.items()}
    if loop:
        members.update(dict.fromkeys(LOOP_BENDS, "ELBO"))
    expected = [f" {i} {noun} {key[1:]} {branch}/{key}" for i, (key, noun) in enumerate(members.items(), 1)]
    order = sections["BRAN"][sections["BRAN"].index("Members") + 1:]
    require([s for s in order if s] == expected, "Wrong BRAN member order")
    connections = {"FLAN": ("FBH", "BWD"), "GASK": ("GBH", "GBH"), "VALV": ("BWD", "BWD")}
    for key, (noun, x, p1, p2) in VALVE_MEMBERS.items():
        reverse = p1 > p2
        lstu = TUBE if key in ("F2", "V1", "F4") else "Nulref"
        require({f"Name {branch}/{key}", "Owner " + branch, "Spref " + VALVE_SPECS[noun],
                 "Lstube " + lstu, "Arrive 2" if reverse else "Arrive 1", "Leave 1" if reverse else "Leave 2",
                 "Oriflag true", "Posflag true"} <= fields[key], f"Wrong {key} attributes")
        if loop:
            orientation = "E 34 N" if reverse else "W 34 S"
            require(f"Orientation Y is {orientation} and Z is U" in fields[key], f"Wrong {key} attributes")
            directions = ("N 34 W", "S 34 E") if reverse else ("S 34 E", "N 34 W")
            check_ports(sections[key], key, [(loop_point(pos - 50000), direction, connection)
                                           for pos, direction, connection in zip((p1, p2), directions, connections[noun])])
            continue
        require({f"Position E {x}mm N 50000mm U 50000mm",
                 "Orientation Y is S and Z is U" if reverse else "Orientation Y is N and Z is U"} <= fields[key],
                f"Wrong {key} attributes")
        ports = [s for s in sections[key] if s.startswith(("Pposition ", "Pdirection ", "Ppconnect "))]
        wanted = []
        for pos, direction, connection in zip((p1, p2), "EW" if reverse else "WE", connections[noun]):
            wanted.extend([f"Pposition E {pos}mm N 50000mm U 50000mm",
                           "Pdirection " + direction, "Ppconnect " + connection])
        require(ports == wanted, f"Wrong {key} ports")


def validate_nozzles(branch, sections, fields, refs):
    for key, (ref, side, offset) in NOZZLES.items():
        name = nozzle_name(key)
        require(refs[key] == ref and {"Name " + name, "Owner " + NOZZLE_OWNER, "Cref " + branch,
                "Catref /Z-F-PS-NOZZLE/ZNABFPD0K"} <= fields[key] and sections[key].count("Cref " + branch) == 2,
                f"Wrong {key} CREF or nozzle identity")
        check_ports(sections[key], key, [(loop_point(0, offset), "N 34 W", "FBD")])
        pos = next(s for s in sections[key] if s.startswith("Pposition "))
        expected = {side + "ref " + name, side + pos[1:], side + "direction N 34 W", side + "connect FBD"}
        require(expected <= fields["BRAN"] and all(sections["BRAN"].count(s) == 2 for s in expected),
                f"Wrong {side}REF or branch endpoint")
    for key, (_, arrive, leave, _, incoming, outgoing) in LOOP_BENDS.items():
        require({f"Name {branch}/{key}", "Owner " + branch, "Angle 90degree", "Arrive 1", "Leave 2",
                 "Spref /UAC1/CPE00508:EL,65,65", "Lstube " + TUBE, "Oriflag true", "Posflag true",
                 f"Orientation Y is {outgoing} and Z is U"} <= fields[key], f"Wrong {key} attributes")
        check_ports(sections[key], key, [(arrive, incoming, "BWD"), (leave, outgoing, "BWD")])


def validate_attributes(data, pipe, shape):
    elbow = shape == "Elbow"
    branch = pipe + "/B1"
    lines = data.decode("utf-8-sig").splitlines()
    require(lines[:1] == ["PIPE-START"] and lines[-2:] == ["GEOMETRY-START", "PIPE-EXPORTED"],
            "Incomplete E3D export")
    require(not any(re.match(r"\s*\(\d+,\d+\)", line) or "PML-ERR" in line for line in lines),
            "E3D error in attribute log")
    names = elements(shape)
    markers = [{"BRAN": "BRANCH", "ELBO": "ELBOW"}.get(key, key) + "-START" for key in names] + ["GEOMETRY-START"]
    for marker in markers:
        require(lines.count(marker) == 1, f"Missing or duplicate {marker}")
    sections = [lines[lines.index(a) + 1:lines.index(b)] for a, b in zip(markers, markers[1:])]
    counts, refs, fields = {}, {}, {}
    sizes = {"PIPE": 79, "BRAN": 107, "ELBO": 60, "FLAN": 56, "GASK": 53, "VALV": 62, "NOZZ": 23}
    for (key, noun), section in zip(names.items(), sections, strict=True):
        size = sizes[noun]
        start = section.index("Attributes") + 1
        end = section.index("Members", start) if "Members" in section[start:] else len(section)
        rows = section[start:end]
        require(len(rows) == size and "Type " + noun in rows, f"Incomplete {noun} Q ATT")
        if noun != "NOZZ":
            require("Deldsg FALSE" in rows, f"Wrong {key} Deldsg")
        counts[key] = len(rows)
        fields[key] = set(rows)
        ref, = [line.removeprefix("Ref =") for line in section[:start] if line.startswith("Ref =")]
        require(re.fullmatch(r"[1-9][0-9]*/[1-9][0-9]*", ref), f"Invalid {key} reference")
        refs[key] = ref
    require(len(set(refs.values())) == len(refs), "Duplicate E3D reference")
    require({"Name " + pipe, "Owner /1RX03-MSUP", "Pspec /UAC1"} <= fields["PIPE"]
            and " 1 BRAN 1 " + branch in sections[0], "Wrong PIPE")
    require({"Name " + branch, "Owner " + pipe, "Pspec /UAC1", "Hstube " + TUBE,
             "Hbore 65mm", "Tbore 65mm"} <= fields["BRAN"], "Wrong BRAN")
    keyed = dict(zip(names, sections, strict=True))
    if shape == "Nozzle":
        validate_nozzles(branch, keyed, fields, refs)
    else:
        require({"Hdirection E", "Tdirection S" if elbow else "Tdirection W",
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
    if shape in ("Valve", "Nozzle"):
        validate_valve_attributes(branch, keyed, fields, shape == "Nozzle")
    return counts, refs


def validate_check_ce(root, pipe, refs):
    lines = (root / "export/check.log").read_text(encoding="utf-8-sig").splitlines()
    check = [" ".join(line.split()) for line in lines if not line.startswith("Date ")]
    expected_check = [f"BRANCH {pipe}/B1"] * 2
    if "N1" in refs:
        clean = ["END", "*--* NO DATA INCONSISTENCIES *--*"]
        expected_check.extend(clean)
        for key in NOZZLES:
            expected_check.extend([nozzle_name(key), "NOZZLE =" + refs[key], *clean])
    else:
        expected_check.extend(["A 10 HEAD REFERENCE NOT SET", "B 10 TAIL REFERENCE NOT SET", "END"])
    require(check == expected_check + ["CHECK-DONE"], "Unexpected CHECK CE diagnostic")


def validate_spatial(root, refs):
    entries = json.loads((root / "spamap.json").read_bytes())

    def row(key, index, k, *bounds_and_flags):
        db, element = map(int, refs[key].split("/"))
        return [index, db, element, k, *bounds_and_flags]

    # SPAMAP stores tenths of a millimetre. k=1 indexes the outgoing tube, k=0 the fitting.
    def tube(key, start, end):
        return row(key, 1400499635, 1, start, 499635, 499635, end, 500365, 500365, 2)

    if "N1" in refs:
        # Native AMS boxes, including the unsigned representation of negative Z coordinates.
        def leg(key, k, x1, y1, x2, y2):
            return row(key, 1399959587, k, x1, y1, 4294926883, x2, y2, 4294927613, 2)

        def flange(key, x1, y1, x2, y2):
            return row(key, 800000000 + y1, 0, x1, y1, 4294926028, x2, y2, 4294928468, 2)

        def gasket(key, x, y):
            return row(key, 1299959952, 0, x, y, 4294927248, x, y, 4294927248, 0)

        expected = {
            "BRAN": [leg("BRAN", 1, 92380, 93209, 97956, 100986)],
            "F1": [flange("F1", 91050, 100578, 93341, 102385)],
            "G1": [gasket("G1", 92062, 101703)],
            "F2": [flange("F2", 90764, 101048, 93055, 102855), leg("F2", 1, 86771, 102447, 91725, 109302)],
            "V1": [row("V1", 300085382, 0, 85382, 108772, 4294926252, 87558, 111216, 4294929698, 3),
                   leg("V1", 1, 81196, 110685, 86168, 117567)],
            "F3": [flange("F3", 79866, 117159, 82158, 118966)],
            "G2": [gasket("G2", 80878, 118284)],
            "F4": [flange("F4", 79580, 117628, 81871, 119436), leg("F4", 1, 75514, 119028, 80541, 125991)],
            "E1": [leg("E1", 0, 74294, 125583, 76120, 126571), leg("E1", 1, 72313, 124404, 74702, 126346)],
            "E2": [leg("E2", 0, 71733, 123184, 72721, 125009), leg("E2", 1, 71958, 90810, 94400, 123592)],
        }
    elif set(refs) == {"PIPE", "BRAN"}:
        expected = {"BRAN": [tube("BRAN", 500000, 540000)]}
    elif "ELBO" in refs:
        expected = {
            "BRAN": [tube("BRAN", 500000, 539050)],
            "ELBO": [row("ELBO", 1400499635, 0, 539050, 499635, 499635, 540365, 500950, 500365, 2),
                     row("ELBO", 1400499635, 1, 539635, 500950, 499635, 540365, 520000, 500365, 2)],
        }
    else:
        expected = {
            "BRAN": [tube("BRAN", 500000, 508889)],
            "V1": [row("V1", 800499136, 0, 518918, 499136, 499004, 521083, 500864, 502450, 3),
                   tube("V1", 521080, 528889)],
        }
        for key, start, end in [("F1", 508889, 510000), ("F2", 510032, 511143),
                                ("F3", 528889, 530000), ("F4", 530032, 531143)]:
            expected[key] = [row(key, 200000000 + start, 0, start, 498780, 498780, end, 501220, 501220, 2)]
        expected["F2"].append(tube("F2", 511143, 518920))
        expected["F4"].append(tube("F4", 531143, 540000))
        for key, x in [("G1", 510000), ("G2", 530000)]:
            expected[key] = [row(key, 1300500000, 0, x, 500000, 500000, x, 500000, 500000, 0)]
    require(entries == expected, "Wrong SPAMAP entries")
    return sum(map(len, entries.values()))


def check_references(key, doc, refs):
    if key != "BRAN" and key not in NOZZLES:
        return
    fields = {attr["name"]: attr["value"] for attr in doc["attributes"]}
    for nozzle, (ref, end, offset) in NOZZLES.items():
        if key == "BRAN":
            require(math.dist(fields[end + "POS"], loop_point(0, offset)) < 1e-6
                    and math.dist(fields[end + "DIR"], LOOP_DIR) < 1e-9, f"Wrong {end} endpoint")
            field, target = end + "REF", ref
        elif key == nozzle:
            field, target = "CREF", refs["BRAN"]
        else:
            continue
        db, element = map(int, target.split("/"))
        require(fields[field] == {"display": target, "word0": db, "word1": element}, f"Wrong {key} {field}")


def tty_files(shape):
    files = ["export/attributes.log", "export/pipe.rvm"]
    if shape != "Straight":
        files.append("export/check.log")
    return files


def comparison_files(shape):
    files = tty_files(shape) + [key + ".json" for key in elements(shape)]
    files.append("spamap.json")
    return files


def compare_tty(native, writer, shape):
    require(shape in PIPES, "Unknown pipe shape")
    pipe = PIPES[shape]
    require(not native.samefile(writer), "Use distinct native and writer projects")
    for file in tty_files(shape):
        require(not (native / file).samefile(writer / file), f"Shared comparison input: {file}")
    logs = [(p / "export/attributes.log").read_bytes() for p in (native, writer)]
    counts, refs = validate_attributes(logs[0], pipe, shape)
    validate_attributes(logs[1], pipe, shape)
    if logs[0] != logs[1]:
        for i, (a, b) in enumerate(zip(*(d.splitlines() for d in logs)), 1):
            require(a == b, f"Q ATT line {i}: {a!r} != {b!r}")
        raise ValueError("E3D attribute logs differ")
    if shape != "Straight":
        for root in (native, writer):
            validate_check_ce(root, pipe, refs)
    a, b = [(p / "export/pipe.rvm").read_bytes() for p in (native, writer)]
    reference, geometry = read_rvm(a, pipe, shape)
    candidate, _ = read_rvm(b, pipe, shape)
    require(reference == candidate, "RVM differs outside the export timestamp")
    report = {
        "result": "PASS", "pipe": pipe, "branch": pipe + "/B1", "nominal_bore_mm": 65,
        "native": str(native), "writer": str(writer), "q_att_rows": counts,
        "attribute_log_sha256": hashlib.sha256(logs[0]).hexdigest(),
        "geometry": geometry,
        "rvm_bytes": len(a), "ignored_field": "HEAD export timestamp",
        "different_byte_offsets": [i for i, (u, v) in enumerate(zip(a, b)) if u != v],
        "normalized_rvm_sha256": hashlib.sha256(reference).hexdigest(),
    }
    if shape != "Straight":
        report.update(references=refs,
                      check_ce=["A10 open head", "B10 open tail"])
    if shape == "Elbow":
        report.update(elbow=pipe + "/B1/E1")
    if shape in ("Valve", "Nozzle"):
        report.update(valve=pipe + "/B1/V1", member_order=list(VALVE_MEMBERS), checked_ports=14)
    if shape == "Nozzle":
        report.update(member_order=[*VALVE_MEMBERS, *LOOP_BENDS], checked_ports=20,
                      check_ce=[f"{key} NO DATA INCONSISTENCIES" for key in ("BRAN", *NOZZLES)],
                      connections={end + "REF": ref for ref, end, _ in NOZZLES.values()})
    return report, refs


def compare(native, writer, shape="Straight", *, tty_report=None):
    report, refs = compare_tty(native, writer, shape)
    if tty_report is not None:
        # Preserve the native export result even if a subsequent database check fails.
        with tty_report.open("x", encoding="utf-8") as out:
            json.dump({"scope": "E3D TTY", **report}, out, indent=2)
            out.write("\n")
    for file in set(comparison_files(shape)) - set(tty_files(shape)):
        require(not (native / file).samefile(writer / file), f"Shared comparison input: {file}")
    for root in (native, writer):
        report["spatial_entries"] = validate_spatial(root, refs)
    descriptors = {}
    sizes = {"PIPE": 66, "BRAN": 98, "ELBO": 68, "FLAN": 67, "GASK": 63, "VALV": 68, "NOZZ": 36}
    for key, noun in elements(shape).items():
        a, b = [(p / (key + ".json")).read_bytes() for p in (native, writer)]
        require(a == b, f"{key} descriptors differ")
        doc = json.loads(a)
        require(doc["noun_name"] == noun and len(doc["attributes"]) == sizes[noun], f"Incomplete {key}")
        require(refs[key] == doc["refno"]["display"], f"Wrong {key} reference")
        if shape == "Nozzle":
            check_references(key, doc, refs)
        descriptors[key] = sizes[noun]
    report["identical_descriptor_attributes"] = descriptors
    return report


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("native", type=Path)
    cli.add_argument("writer", type=Path)
    cli.add_argument("--shape", choices=PIPES, default="Straight", type=str.capitalize)
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--tty-only", action="store_true",
                      help="Compare only the E3D exports, without database descriptors or spatial indices")
    mode.add_argument("--tty-report", type=Path, help="Save TTY results to a new file before strict database checks")
    args = cli.parse_args()
    try:
        if args.tty_only:
            report, _ = compare_tty(args.native, args.writer, args.shape)
            report = {"scope": "E3D TTY", **report}
        else:
            report = compare(args.native, args.writer, args.shape, tty_report=args.tty_report)
        print(json.dumps(report, indent=2))
    except (OSError, ValueError, KeyError, TypeError, struct.error) as exc:
        cli.exit(1, f"FAIL: {exc}\n")
