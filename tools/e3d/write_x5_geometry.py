"""Session 246 of the X5 DN65 control. Physical history is read independently."""
import math
from typing import NamedTuple

from write_evidence import require


BRANCH = "24383/101743"
ELBOW = "24383/101744"
HEAD = [10000, 9341.29, -4004.8]
INLET = [10705, 9341.29, -4004.8]
OUTLET = [10800, 9436.29, -4004.8]
ALIGNED_TAIL = [10800, 11541.29, -4004.8]
ORIGINAL_TAIL = [13000, 9341.29, -4004.8]
RADIUS = 73 / 2  # Outside diameter of the X5 DN65 catalogue tube, in mm.
POSITION_TOL = 1e-5
DIRECTION_TOL = 1e-9


def vector(v):
    require(type(v) is list and len(v) == 3
            and all(type(x) in (int, float) and math.isfinite(x) for x in v), "invalid X5 vector")
    return v


def direction(v):
    require(abs(math.hypot(*vector(v)) - 1) < DIRECTION_TOL, "invalid X5 direction")
    return v


class Leg(NamedTuple):
    along_mm: float
    lateral_mm: float
    facing_dot: float
    holds: bool

    @property
    def connected(self):
        return self.along_mm > 0 and self.lateral_mm < POSITION_TOL and abs(self.facing_dot + 1) < DIRECTION_TOL


def measure_legs(attrs, member, owner, *, catalogue):
    for report, refno, noun, role in ((member, ELBOW, "ELBO", "member"), (owner, BRANCH, "BRAN", "owner")):
        require(report["refno"] == refno and type(report["sesno"]) is int and report["sesno"] == 246
                and report["noun"] == noun and report.get("role") == role and report["rules"] == "confirmed",
                "wrong X5 geometry identity")
    require(owner["needs_unconfirmed"] is None and member.get("needs_unconfirmed") is None,
            "unresolved X5 geometry")
    points = member["p_points"]
    require(type(points) is list and len(points) == 2
            and all(type(p["number"]) is int and p["number"] == n and p["bore_mm"] == 65
                    for n, p in enumerate(points, 1)), "wrong X5 elbow ports")
    segments = owner["segments"]
    require(type(segments) is list and len(segments) == 2 and {s["entry"] for s in segments} == {"head", "tube"},
            "missing X5 branch segments")
    legs = {}
    for point, kind, target, position, axis, tangent, normal in (
            (points[0], "head", BRANCH, "HPOS", "HDIR", INLET, [-1, 0, 0]),
            (points[1], "tube", ELBOW, "TPOS", "TDIR", OUTLET, [0, 1, 0])):
        segment, = [s for s in segments if s["entry"] == kind]
        expected = vector(attrs[position])
        port = vector(point["position_mm"])
        forward, reverse = direction(point["direction"]), direction(attrs[axis])
        if catalogue:
            require(math.dist(port, tangent) < POSITION_TOL and math.dist(forward, normal) < DIRECTION_TOL,
                    "wrong X5 catalogue tangent or port direction")
        ends = segment["ends_mm"]
        wanted = [port, expected] if kind == "head" else [expected, port]
        require(segment["refno"] == target and type(segment["holds"]) is bool
                and type(ends) is list and len(ends) == 2
                and all(math.dist(vector(actual), goal) < POSITION_TOL for actual, goal in zip(ends, wanted)),
                "X5 reported segment does not match the port and branch")
        delta = [x - y for x, y in zip(expected, port)]
        along = sum(a*b for a, b in zip(delta, forward))
        lateral = math.hypot(*(a - along*b for a, b in zip(delta, forward)))
        facing = sum(a*b for a, b in zip(forward, reverse))
        legs[kind] = Leg(along, lateral, facing, segment["holds"])
    return legs


def check_spatial_row(row, expected, label):
    require(row[0] == 1399959587 and row[10] == 2, f"wrong X5 {label} spatial identity")
    bounds = [v if v < 2**31 else v - 2**32 for v in row[4:10]]
    require(bounds == [round(10 * v) for v in expected], f"wrong X5 {label} bounds")


def check_head(spatial, session):
    entries = spatial["entries"]
    require(type(spatial.get("sesno")) is int and spatial["sesno"] == session and spatial.get("refno") == BRANCH
            and type(entries) is list and len(entries) == 1 and type(entries[0]) is list
            and len(entries[0]) == 11 and entries[0][1:4] == [24383, 101743, 1]
            and all(type(x) is int and 0 <= x < 2**32 for x in entries[0]), "wrong X5 branch SPAMAP")
    x, y, z = HEAD
    end = INLET[0] if session == 246 else 12000 if session < 245 else ORIGINAL_TAIL[0]
    check_spatial_row(entries[0], (x, y - RADIUS, z - RADIUS, end, y + RADIUS, z + RADIUS), "head tube")


def elbow_keys(spatial, session, *, aligned):
    entries = spatial["entries"]
    require(type(spatial.get("sesno")) is int and spatial["sesno"] == session and spatial.get("refno") == ELBOW
            and type(entries) is list and all(type(row) is list and len(row) == 11
                and all(type(x) is int and 0 <= x < 2**32 for x in row)
                and row[1:3] == [24383, 101744] for row in entries), "wrong X5 elbow SPAMAP")
    keys = sorted(row[3] for row in entries)
    if session != 246:
        require(not keys, f"unexpected X5 elbow record at {session}")
        return keys
    require(keys in ([0], [0, 1]), "missing elbow body, duplicate or unexpected spatial key")
    x, y, z = OUTLET
    body = next(row for row in entries if row[3] == 0)
    check_spatial_row(body, (INLET[0], INLET[1] - RADIUS, z - RADIUS,
                             x + RADIUS, y, z + RADIUS), "elbow body")
    if aligned and keys == [0, 1]:
        tube = next(row for row in entries if row[3] == 1)
        check_spatial_row(tube, (x - RADIUS, y, z - RADIUS,
                                 x + RADIUS, ALIGNED_TAIL[1], z + RADIUS), "outlet tube")
    return keys
