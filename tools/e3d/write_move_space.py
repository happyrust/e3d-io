"""Reconcile recomputed, session-specific branch geometry with stored SPAMAP entries."""
import math
from pathlib import PureWindowsPath

from write_evidence import SHA, load, require
from verify_equipment_move_evidence import same_plan


def name(ref):
    high, low = ref.split("/")
    require(high.isascii() and low.isascii() and high.isdecimal() and low.isdecimal()
            and str(int(high)) == high and str(int(low)) == low, "invalid move branch reference")
    return f"move-space-{high}-{low}.json"


def files(preview, *, local=False):
    if preview["format"] == "move-equipment/1":
        for row in preview["databases"][1]["branches"]:
            for folder in (("before", "writer/reopen") if local else ("before", "writer/reopen", "native/reopen")):
                yield folder + "/" + name(row["branch"])


def vector(values):
    require(type(values) is list and len(values) == 3
            and all(type(x) in (int, float) and math.isfinite(x) for x in values), "invalid world coordinate")
    return values


def close(a, b, reason, tolerance=1e-6):
    require(math.dist(vector(a), vector(b)) <= tolerance, reason)


def frame(report):
    rows = report["rotation"]
    require(isinstance(rows, list) and len(rows) == 3, "missing parent rotation")
    x, y, z = map(vector, rows)
    require(all(abs(math.hypot(*axis) - 1) <= 1e-8 for axis in rows)
            and abs(sum(a*b for a, b in zip(x, y))) <= 1e-8, "non-orthogonal rotation")
    cross = [x[i-2]*y[i-1] - x[i-1]*y[i-2] for i in range(3)]
    close(cross, z, "reflected parent frame", 1e-8)
    origin = vector(report["origin_mm"])

    def rotate(v):
        return [sum(a*b for a, b in zip(axis, vector(v))) for axis in rows]

    def point(v):
        return [a+b for a, b in zip(origin, rotate(v))]

    return point, rotate


def read_evidence(root, plan, side):
    result = {}
    for part in ("before", side + "/reopen"):
        design = load(root / part / "design.json")
        snapshots = {}
        for row in plan["databases"][1]["branches"]:
            ref = row["branch"]
            report = load(root / part / name(ref))
            require(report["format"] == "move-space/1" and report["branch"] == ref and report["pipe"] == row["pipe"]
                    and type(report["dbno"]) is int and report["dbno"] == design["dbno"]
                    and type(report["session"]) is int and report["session"] == design["session"]
                    and PureWindowsPath(report["db"]) == PureWindowsPath(design["db"])
                    and report["sha256"] == design["sha256"], f"wrong geometry identity {ref}")
            cats = report["catalogues"]
            require(type(cats) is list and cats and len(cats) == len({c["dbno"] for c in cats})
                    and all(type(c["dbno"]) is int and c["dbno"] > 0 and type(c["session"]) is int
                            and c["session"] > 0 and SHA.fullmatch(c["sha256"]) for c in cats),
                    "missing or duplicate catalogue evidence")
            frozen = {row["sha256"] for row in plan["dependencies"]["files"].values()}
            require(all(cat["sha256"] in frozen for cat in cats), "unfrozen geometry catalogue")
            require(ref not in snapshots, "duplicate branch geometry")
            snapshots[ref] = report
        result[part] = snapshots
    return result["before"], result[side + "/reopen"]


def _grid(mm):
    # MAPINS stores 0.1 mm units, with exact half steps rounded away from zero.
    scaled = mm * 10.0
    require(math.isfinite(scaled), "non-finite tube bound")
    fraction, whole = math.modf(abs(scaled))
    magnitude = int(whole) + int(fraction >= 0.5)
    require(magnitude < 1_000_000_000, "tube bound requires an unsupported datum")
    return -magnitude if scaled < 0 else magnitude


def _tube_bounds(start, end, diameter):
    """Project each circular end face onto the three world axes."""
    delta = [b-a for a, b in zip(start, end)]
    squared = sum(d*d for d in delta)
    require(math.isfinite(squared) and squared >= 1.0, "invalid tube length")
    length = math.sqrt(squared)
    radius = diameter * 0.5
    lower, upper = [], []
    for a, b, d in zip(start, end, delta):
        axis = d / length
        reach = radius * math.sqrt(max(0.0, 1.0 - axis*axis))
        lower.append(_grid(min(a, b) - reach))
        upper.append(_grid(max(a, b) + reach))
    return lower + upper


def _check_entries(report, records, order, spans):
    require(report["order"] == order[::-1] and set(report["entries"]) == set(order), "wrong branch walk")
    segments = report["segments"]
    require(len(segments) == len(order) == len(spans)
            and [s["refno"] for s in segments] == order[::-1], "incomplete segment evidence")
    for ref, segment, length in zip(order, reversed(segments), spans):
        entries = report["entries"][ref]
        actual = records[ref]["entries"]
        require(type(entries) is list
                and all(type(e) is list and len(e) == 11 and all(type(n) is int for n in e) for e in entries)
                and [e[3] for e in entries] == ([1] if ref == order[0] else [0, 1])
                and same_plan(entries, sorted(actual, key=lambda e: e[3])), f"recomputed spatial entries differ {ref}")
        require(segment["holds"] is True and segment["failure"] is None
                and type(segment["k"]) is int and segment["k"] == 1
                and segment["entry"] == ("head" if ref == order[0] else "tube"), f"unresolved tube {ref}")
        start, end = map(vector, segment["ends_mm"])
        require(type(length) in (int, float) and length > 0 and abs(math.dist(start, end)-length) <= 1e-5,
                f"wrong tube length {ref}")
        spec = segment["spec"]
        key = "HSTU" if ref == order[0] else "LSTU"
        require(spec["spec"] == records[ref]["record"]["attrs"][key]
                and type(spec["type_word"]) is int and spec["type_word"] == 631901
                and type(spec["flags"]) is int and spec["flags"] == entries[-1][-1]
                and type(spec["diameter_mm"]) in (int, float) and math.isfinite(spec["diameter_mm"])
                and spec["diameter_mm"] > 0, f"wrong tube specification {ref}")
        bounds = _tube_bounds(start, end, spec["diameter_mm"])
        require([signed(n) for n in entries[-1][4:10]] == bounds, f"wrong tube bounds for {ref}")


def signed(n):
    return n if n < 2**31 else n - 2**32


def check(plan, expected, after, evidence, translate):
    require(evidence is not None, "move-space/1 geometry is required")
    prior, latest = evidence
    wanted = {b["branch"] for b in plan["databases"][1]["branches"]}
    require(prior.keys() == latest.keys() == wanted, "incomplete branch geometry set")
    for row in plan["databases"][1]["branches"]:
        branch = row["branch"]
        old, new = prior[branch], latest[branch]
        require(all(same_plan(old[k], new[k]) for k in ("rotation", "origin_mm", "catalogues")),
                "parent frame or catalogue changed")
        point, rotate = frame(old)
        for phase in ("before", "after"):
            close(point(row[phase + "_mm"]), row["world_" + phase + "_mm"], "wrong world endpoint", 0.01)
        order = [branch, *row["members"]]
        # Validate the fixed endpoint and the two extreme tube faces independently.
        for report, phase in ((old, "before"), (new, "after")):
            require(isinstance(report["segments"], list) and len(report["segments"]) == len(order)
                    and all(isinstance(s["ends_mm"], list) and len(s["ends_mm"]) == 2
                            for s in report["segments"]), "incomplete segment geometry")
            head_at = report["segments"][-1]["ends_mm"][1]
            tail_at = report["segments"][0]["ends_mm"][0]
            moving, fixed = (head_at, tail_at) if row["end"] == "head" else (tail_at, head_at)
            close(moving, row["world_" + phase + "_mm"], "wrong moving tube endpoint", 0.01)
            close(fixed, point(row["fixed"]["pos_mm"]), "wrong fixed tube endpoint", 0.01)
        _check_entries(old, expected, order, row["spans_before_mm"])
        _check_entries(new, after, order, row["spans_after_mm"])
        zero = [0., 0., 0.]
        deltas = {bend["refno"]: rotate([b-a for a, b in zip(bend["from_mm"], bend["to_mm"])])
                  for bend in row["elbows"]}
        head = row["end"] == "head"
        offsets = [plan["delta_mm"] if head else zero, *(deltas.get(r, zero) for r in row["members"]),
                   zero if head else plan["delta_mm"]]
        for i, ref in enumerate(order):
            previous, current = old["segments"][-1-i], new["segments"][-1-i]
            require(same_plan(previous["spec"], current["spec"]), "tube selection changed")
            # The segment walker starts at the tail, ending at the head.
            for first, last, delta in zip(previous["ends_mm"], current["ends_mm"], (offsets[i+1], offsets[i])):
                close([a+b for a, b in zip(first, delta)], last, f"incorrect world displacement {ref}", 0.01)
            if i:
                # Only k=0 is the rigid member body. Each k=1 tube was rebuilt from its own two faces.
                translate(old["entries"][ref][:1], new["entries"][ref][:1], offsets[i])
            # The physical rows have already been checked against the independent codec.
            expected[ref]["entries"] = sorted(new["entries"][ref], key=lambda e: tuple(e[:4]))
