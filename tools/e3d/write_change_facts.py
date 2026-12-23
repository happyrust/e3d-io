"""Recompute G1 project changes from the selected DESI records and their previous sessions.

Only open fixed files under the submitted directory. Never trust paths from a receipt as inputs.
"""
from copy import deepcopy
import math
from pathlib import PureWindowsPath
import re

from verify_equipment_move_evidence import same_plan
from write_evidence import load, require, SHA

PARTS = {7997: "peer", 8000: "design"}
SIDES = ("native", "writer")


def files():
    for role in PARTS.values():
        yield f"before/{role}.json"
        for side in SIDES:
            yield f"{side}/reopen/{role}.json"


def reference(value):
    require(isinstance(value, str) and re.fullmatch(r"[1-9]\d{0,9}/(?:0|[1-9]\d{0,9})", value, re.ASCII),
            f"invalid change reference {value!r}")
    a, b = map(int, value.split("/"))
    db = (a & 0x1fff) | ((a >> 13) & 0x3e000)
    require(0 < a <= 0xffffffff and b < 0x80000000 and db > 0, "bad change reference words")
    return db


def path(value):
    result = PureWindowsPath(value.removeprefix("\\\\?\\"))
    require(result.is_absolute() and ".." not in result.parts, "invalid database path")
    return result


def _record(ref, row):
    require(set(row) == {"record", "entries", "lookup"}, f"missing object evidence {ref}")
    entries = row["entries"]
    require(type(entries) is list, f"missing spatial entries {ref}")
    keys = set()
    for entry in entries:
        require(type(entry) is list and len(entry) == 11
                and all(type(w) is int and 0 <= w <= 0xffffffff for w in entry)
                and f"{entry[1]}/{entry[2]}" == ref and entry[3] not in keys,
                f"invalid or duplicate spatial entry {ref}")
        keys.add(entry[3])
        _bucket(entry)
    obj = row["record"]
    if obj is None:
        require(row["lookup"] is None and not entries, f"stale index for deleted {ref}")
        return
    require(set(obj) == {"type", "name", "owner", "members", "attrs"} and isinstance(obj["type"], str)
            and obj["type"] and isinstance(obj["attrs"], dict), f"incomplete element {ref}")
    name = obj["name"]
    require((name is None and row["lookup"] is None)
            or (type(name) is str and name.startswith("/") and row["lookup"] == ref),
            f"name index mismatch for {ref}")
    members = obj["members"]
    require(isinstance(members, list) and len(set(members)) == len(members) and ref not in members,
            f"ambiguous member list {ref}")
    for child in members:
        reference(child)
    reference(obj["owner"])


def _view(source, db, base, session, filename, *, sha=None):
    report = load(source)
    require(report["format"] == "change-facts/1" and path(report["db"]) == filename
            and type(report["dbno"]) is int and report["dbno"] == db
            and type(report["base_session"]) is int and report["base_session"] == base
            and type(report["session"]) is int and report["session"] == session
            and SHA.fullmatch(report["sha256"]) and (sha is None or report["sha256"] == sha),
            f"wrong change snapshot {source.name}")
    before, after = report["before"], report["after"]
    require(isinstance(before, dict) and before and before.keys() == after.keys(), "incomplete historical view")
    for ref, item in before.items():
        require(reference(ref) == db and item["record"] is not None, f"wrong baseline record {ref}")
        _record(ref, item)
        _record(ref, after[ref])
    return before, after


def _element(records, ref, noun=None):
    require(ref in records and records[ref]["record"] is not None, f"missing change object {ref}")
    item = records[ref]["record"]
    require(noun is None or item["type"] == noun, f"wrong object type {ref}")
    return item


def _child(records, parent, child, noun=None):
    obj = _element(records, child, noun)
    require(obj["owner"] == parent and child in _element(records, parent)["members"],
            f"wrong membership {parent} -> {child}")
    return obj


def _tree(records, target):
    stack = [target]
    visited = set()
    while stack:
        ref = stack.pop()
        require(ref not in visited, "duplicate member or cycle in change")
        visited.add(ref)
        obj = _element(records, ref)
        for child in obj["members"]:
            _child(records, ref, child, "BRAN" if obj["type"] == "PIPE" else None)
            stack.append(child)
    return visited


def _reciprocal(records, branch, attr, peer):
    require(attr in ("HREF", "TREF") and _element(records, branch, "BRAN")["attrs"][attr] == peer
            and _element(records, peer)["type"] in ("NOZZ", "TEE")
            and _element(records, peer)["attrs"]["CREF"] == branch, f"wrong connection {branch}.{attr} -> {peer}")


def _disconnect_or_delete(action, plan, records):
    impact = plan["impact"]
    target, owner = plan["target"], impact["owner"]
    pipe = action == "delete-pipe"
    parent = _element(records, owner, "ZONE" if pipe else "PIPE")
    obj = _child(records, owner, target, "PIPE" if pipe else "BRAN")
    removed = set(impact["removed"])
    edges = impact["connections"]
    require(len(removed) == len(impact["removed"]) and len({e["peer"] for e in edges}) == len(edges),
            "duplicate connection or deletion")
    if action.startswith("disconnect-"):
        require(not removed and len(edges) == 1 and edges[0]["branch"] == target, "wrong disconnect scope")
        for member in obj["members"]:
            _child(records, target, member)
        other = "TREF" if edges[0]["attribute"] == "HREF" else "HREF"
        if obj["attrs"][other] is not None:
            require(obj["attrs"][other] != edges[0]["peer"], "two ends share one nozzle")
            _reciprocal(records, target, other, obj["attrs"][other])
    else:
        require(removed == _tree(records, target), "removed set is not the whole subtree")
        expected = {(ref, k, item["attrs"][k]) for ref in removed
                    if (item := _element(records, ref))["type"] == "BRAN"
                    for k in ("HREF", "TREF") if item["attrs"][k] is not None}
        require(expected == {(e["branch"], e["attribute"], e["peer"]) for e in edges},
                "unrecorded connection in deleted subtree")
        parent["members"].remove(target)
    for edge in edges:
        branch, attr, peer = edge["branch"], edge["attribute"], edge["peer"]
        _reciprocal(records, branch, attr, peer)
        _element(records, peer)["attrs"]["CREF"] = None
        if branch not in removed:
            obj["attrs"][attr] = None
    for ref in removed:
        records[ref] = dict(record=None, entries=[], lookup=None)
    return False


def _vector(v):
    require(type(v) is list and len(v) == 3 and all(type(x) in (float, int) and math.isfinite(x) for x in v),
            "invalid move vector")
    return v


def _position(attrs, key, row, start="before_mm", end="after_mm"):
    require(math.dist(_vector(attrs[key]), _vector(row[start])) <= 1e-6, f"wrong initial {key}")
    attrs[key] = _vector(row[end])


def _shift(row, delta):
    a, b = _vector(row["world_before_mm"]), _vector(row["world_after_mm"])
    require(math.dist([x + d for x, d in zip(a, delta)], b) <= 1e-6, "incorrect world shift")
    local = [y-x for x, y in zip(_vector(row["before_mm"]), _vector(row["after_mm"]))]
    require(abs(math.hypot(*local) - math.hypot(*delta)) <= 1e-6, "incorrect local shift")


def _move(plan, records):
    equipment, design = plan["databases"]
    eq = equipment["equipment"]
    target, delta = plan["equipment"], _vector(plan["delta_mm"])
    _element(records, eq["owner"], "ZONE")
    obj = _child(records, eq["owner"], target, "EQUI")
    moved = _tree(records, target)
    require(moved == set(eq["members"]) and len(moved) == len(eq["members"]), "wrong equipment members")
    _position(obj["attrs"], "POS", eq)
    _shift(eq, delta)
    nozzles = {ref: _element(records, ref)["attrs"]["CREF"] for ref in moved
               if _element(records, ref)["type"] == "NOZZ"}
    require(len(nozzles) == len(eq["nozzles"])
            and nozzles == {v["refno"]: v["cref"] for v in eq["nozzles"]}, "wrong nozzle set")
    seen = set()
    for row in design["branches"]:
        branch, nozzle = row["branch"], row["nozzle"]
        require(branch not in seen and row["end"] in ("head", "tail") and nozzles.get(nozzle) == branch,
                "unexpected moving branch")
        seen.add(branch)
        _element(records, row["pipe"], "PIPE")
        item = _child(records, row["pipe"], branch, "BRAN")
        require(item["members"] == row["members"], "wrong moving branch members")
        for ref in row["members"]:
            _child(records, branch, ref)
        prefix, fixed = ("H", "T") if row["end"] == "head" else ("T", "H")
        _reciprocal(records, branch, prefix + "REF", nozzle)
        require(item["attrs"][fixed+"REF"] == row["opposite"], "wrong stationary endpoint")
        fixed_end = row["fixed"]
        attrs = item["attrs"]
        require(fixed_end["peer"] == row["opposite"]
                and math.dist(_vector(fixed_end["pos_mm"]), _vector(attrs[fixed+"POS"])) <= 1e-6
                and math.dist(_vector(fixed_end["direction"]), _vector(attrs[fixed+"DIR"])) <= 1e-6
                and type(attrs[fixed+"BOR"]) in (int, float)
                and type(fixed_end["bore_mm"]) in (int, float)
                and abs(attrs[fixed+"BOR"] - fixed_end["bore_mm"]) <= 1e-6
                and attrs[fixed+"CON"]["text"] == fixed_end["connection"],
                "wrong stationary endpoint geometry or connection")
        if row["opposite"] is not None:
            _reciprocal(records, branch, fixed+"REF", row["opposite"])
        _position(item["attrs"], prefix+"POS", row)
        _shift(row, delta)
        moved.add(branch)
        for bend in row["elbows"]:
            ref = bend["refno"]
            require(ref not in moved, "duplicate elbow")
            _position(_child(records, branch, ref, "ELBO")["attrs"], "POS", bend, "from_mm", "to_mm")
            moved.add(ref)
    connected = [branch for branch in nozzles.values() if branch is not None]
    require(len(connected) == len(seen) and seen == set(connected), "missing or duplicate connected branch")
    return True


def _signed(word):
    return word if word < 2**31 else word - 2**32


def _bucket(entry):
    # Mirror MAPKEY and MAPKY2. Ties favour z, then y. At 20 m the
    # shortest extent switches to bucket 6 on x. MOD truncates toward zero.
    lower = [_signed(v) for v in entry[4:7]]
    lengths = [_signed(v) - minimum for v, minimum in zip(entry[7:10], lower)]
    shortest = min(lengths)
    require(shortest >= 0, "reversed spatial bounds")
    axis = 0 if shortest >= 200000 else max(i for i, width in enumerate(lengths) if width == shortest)
    bucket = 1 + sum(shortest >= limit for limit in (600, 2000, 6000, 20000, 200000))
    minimum = lower[axis]
    offset = abs(minimum) % 50000000
    key = (6 * axis + bucket) * 100000000 + (-offset if minimum < 0 else offset)
    require(entry[0] == key, "invalid spatial key or minimum")
    return axis, bucket


def _route_space(plan, expected, after):
    # Every tube belongs to the preceding member, including the tube
    # immediately before a translated elbow. Its opposite end can stay fixed.
    for row in plan["databases"][1]["branches"]:
        order = [row["branch"], *row["members"]]
        shifted = {bend["refno"]: [b-a for a, b in zip(bend["from_mm"], bend["to_mm"])]
                   for bend in row["elbows"]}
        endpoint = [b-a for a, b in zip(row["before_mm"], row["after_mm"])]
        zero = [0., 0., 0.]
        offsets = [endpoint if row["end"] == "head" else zero,
                   *(shifted.get(ref, zero) for ref in row["members"]),
                   endpoint if row["end"] == "tail" else zero]
        for i, ref in enumerate(order):
            old = expected[ref]["entries"]
            new = after[ref]["entries"]
            require(len(old) == len(new) and (i != 0 or old), f"missing or changed route spatial count {ref}")
            for left, right in zip(sorted(old, key=lambda e: e[3]), sorted(new, key=lambda e: e[3])):
                a = offsets[i]
                b = offsets[i+1] if left[3] == 1 else a
                require(left[1:4] == right[1:4] and left[-1] == right[-1], f"changed route key or flags {ref}")
                if a == b:
                    if not any(a):
                        require(left == right, f"changed stationary route entry {ref}")
                    elif a == plan["delta_mm"]:
                        _movement_space([left], [right], a)
                elif row["before_mm"] == row["world_before_mm"]:
                    for axis, (x, y) in enumerate(zip(a, b)):
                        for idx in (4+axis, 7+axis):
                            d = _signed(right[idx]) - _signed(left[idx])
                            require(10*min(x, y)-1 <= d <= 10*max(x, y)+1, f"wrong tube bounds {ref}")
            expected[ref]["entries"] = new


def verify_view(action, plan, before, after):
    """Compute the only permitted logical delta from the pinned preimage."""
    expected = deepcopy(before)
    moving = _move(plan, expected) if action == "move-multi" else _disconnect_or_delete(action, plan, expected)
    if moving:
        equipment = set(plan["databases"][0]["equipment"]["members"])
        for ref in equipment:
            old, new = expected[ref], after[ref]
            if old["record"]["type"] == "NOZZ":
                require(old["entries"], f"missing nozzle spatial entry {ref}")
            _movement_space(old["entries"], new["entries"], plan["delta_mm"])
            old["entries"] = new["entries"]
        _route_space(plan, expected, after)
    for ref, item in expected.items():
        require(same_plan(item, after[ref]), f"incorrect after-image of {ref}")


def _movement_space(old, new, shift):
    """For rigid translation, the bucket is retained and every bound follows the world displacement."""
    require(len(old) == len(new), "wrong translated spatial count")
    for left, right in zip(sorted(old, key=lambda e: e[3]), sorted(new, key=lambda e: e[3])):
        require(left[1:4] == right[1:4] and left[-1] == right[-1], "changed spatial identity or flags")
        for first, last, distance in zip(left[4:10], right[4:10], shift * 2):
            d = _signed(last) - _signed(first)
            require(math.floor(10*distance) <= d <= math.ceil(10*distance), "wrong translated spatial bounds")


def _references(plan):
    if plan["format"] == "move-equipment/1":
        equipment, design = plan["databases"]
        eq = equipment["equipment"]
        yield eq["owner"]
        yield from eq["members"]
        for item in design["branches"]:
            yield item["pipe"]
            yield item["branch"]
            yield from item["members"]
            if item["opposite"]:
                yield item["opposite"]
    else:
        yield plan["target"]
        yield plan["impact"]["owner"]
        yield from plan["impact"]["removed"]
        for edge in plan["impact"]["connections"]:
            yield edge["branch"]
            yield edge["peer"]


def selections(plan, *, initial=None):
    """Group the plan's minimum record selection for the explicit read-only CLI."""
    groups = {db: set() for db in PARTS}
    for ref in _references(plan):
        db = reference(ref)
        require(db in groups, f"object outside the two change databases {ref}")
        groups[db].add(ref)
    if initial is not None and plan.get("impact", {}).get("action", {}).get("kind") == "disconnect_branch_end":
        branch = plan["target"]
        prior = initial["before"][branch]["record"]
        require(prior["type"] == "BRAN", "expected a branch preimage")
        for key in ("HREF", "TREF"):
            peer = prior["attrs"][key]
            if peer is not None:
                require(reference(peer) in groups, "cannot verify a third-database fixed end in this capture")
                groups[reference(peer)].add(peer)
        groups[reference(branch)].update(prior["members"])
    require(all(groups.values()), "both change databases must have objects")
    return {str(db): ",".join(sorted(refs)) for db, refs in groups.items()}


def _read_side(root, plan, receipt, side, comparisons=None):
    baseline, after = {}, {}
    for db, role in PARTS.items():
        prior = next(row["previous"] for row in plan["databases"] if row["dbno"] == db)
        relative = PureWindowsPath(f"AvevaMarineSample/ams000/ams{db}_0001")
        source = path(plan["root"]) / relative
        pins = [info["sha256"] for name, info in plan["dependencies"]["files"].items()
                if PureWindowsPath(name) == relative]
        require(len(pins) == 1, "ambiguous change source")
        first, again = _view(root / "before" / (role + ".json"), db, prior, prior, source, sha=pins[0])
        require(same_plan(first, again), "baseline changes while read")
        baseline.update(first)
        saved = next(row["sha256"] for row in receipt["databases"] if row["dbno"] == db)
        writer = path(receipt.get("output", plan["root"])) / relative
        if comparisons is not None:
            require(path(comparisons[db]["input_b"]) == writer, "unrelated writer comparison")
        filename = writer if side == "writer" else path(comparisons[db]["input_a"])
        old, new = _view(root / side / "reopen" / (role + ".json"), db, prior, prior+1,
                         filename, sha=saved if side == "writer" else None)
        require(same_plan(first, old), f"changed historical session {db} on {side}")
        after.update(new)
    require(set(_references(plan)) <= baseline.keys(), "omitted change objects")
    return baseline, after


def verify(root, action, plan, receipt, comparisons):
    before, writer = _read_side(root, plan, receipt, "writer", comparisons)
    original, native = _read_side(root, plan, receipt, "native", comparisons)
    require(same_plan(original, before), "different change preimages")
    verify_view(action, plan, before, writer)
    verify_view(action, plan, original, native)
    require(same_plan(native, writer), "different engineering results")
    return before, writer


def local_check(root, action, mode):
    """Check only the writer's receipts and actual records, never create a native claim."""
    from write_change_publication import checked_plan, files as publication_files
    from write_g1_capture import snapshot

    def inventory():
        names = publication_files(root) + [name for name in files() if not name.startswith("native/")]
        return snapshot((name, root / name) for name in names)

    hashes = inventory()
    preview = load(root / "preview.json")
    bases = {str(row["dbno"]): row["previous"] for row in preview["databases"]}
    plan = checked_plan(root, action, mode, bases)
    old, new = _read_side(root, plan, load(root / "commit.json"), "writer")
    verify_view(action, plan, old, new)
    require(inventory() == hashes, "writer evidence changed during validation")
    return {"writer_verified": True, "native_preflight": "NOT_RUN", "production_accepted": False,
            "operation_id": plan["operation_id"], "action": action, "mode": mode, "objects": len(old),
            "prior_sessions": bases, "history_verified": True, "files": hashes}


def main():
    import argparse
    import json
    from pathlib import Path
    from write_g1_capture import regular
    from write_g1_policy import ACTIONS

    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    select = commands.add_parser("selection", help="print the RefNos to read before and after publication")
    select.add_argument("--preview", type=Path, required=True)
    select.add_argument("--initial-design", type=Path, help="first design read to include the opposite end and branch members")
    audit = commands.add_parser("check-writer", help="verify a private writer-only capture")
    audit.add_argument("--source", type=Path, required=True)
    audit.add_argument("--scenario", choices=ACTIONS, required=True)
    audit.add_argument("--mode", choices=("copy", "isolated-in-place"), required=True)
    args = parser.parse_args()
    try:
        if args.command == "selection":
            first = load(regular(args.initial_design.absolute())) if args.initial_design else None
            result = selections(load(regular(args.preview.absolute())), initial=first)
        else:
            result = local_check(args.source.absolute(), args.scenario, args.mode)
        print(json.dumps(result, indent=2))
    except (OSError, ValueError, KeyError, TypeError, IndexError, StopIteration, OverflowError, AttributeError) as exc:
        parser.exit(2, f"BLOCKED {exc}\n")


if __name__ == "__main__":
    main()
