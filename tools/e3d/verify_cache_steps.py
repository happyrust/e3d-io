"""Validate the captured X5 continuation, independently of final RVM agreement."""

from pathlib import PureWindowsPath
import math
import re

from write_evidence import document_hash, load, require, strict_result


BRANCH = "24383/101743"
ELBOW = "24383/101744"


def expected_writer_op(session):
    """The four edits before the native handoff, in the original X5 order."""
    if session == 244:
        return dict(op="set", refno=BRANCH, attrs={"DESC": "V2-EQUAL-INPUT"})
    if session == 245:
        return dict(op="set", refno=BRANCH, attrs={"TPOS": "13000 9341.29 -4004.8"})
    if session == 246:
        return dict(op="insert", owner=BRANCH, id="el", noun="ELBO", attrs={
            "DELDSG": "FALS", "NAME": "/V2-VERIFY-ELBO", "POSI": "true", "ORIL": "true",
            "SPRE": "=13245/838941", "LSTU": "=13245/838807", "ARRI": "1", "LEAV": "2",
            "POS": "10800 9341.29 -4004.8", "ORI": "0 0 0"})
    require(session == 247, "wrong X5 writer operation")
    return dict(op="delete", refno=ELBOW)


def writer_ops(n, aligned):
    ops = [expected_writer_op(n)]
    if aligned and n == 246:
        ops.insert(0, dict(op="set", refno=BRANCH, attrs=dict(TPOS="10800 11541.29 -4004.8", TDIR="0 -1 0")))
    if aligned and n == 247:
        ops.append(dict(op="set", refno=BRANCH, attrs=dict(TPOS="13000 9341.29 -4004.8", TDIR="-1 0 0")))
    return ops


def check_edit(path, n, before, after, *, aligned=False):
    expected = writer_ops(n, aligned)
    require(load(path / "ops.json") == {"ops": expected}, f"wrong X5 edit at {n}")
    require(type(after["commit"]["written"]["sesno"]) is int
            and type(after["commit"]["previous"]["sesno"]) is int,
            f"invalid X5 writer session at {n}")
    for report in (before, after):
        ops = report["ops"]
        require(report["project"] == "AMS" and report["mdb"] == "/ALL"
                and type(report["primary_dbno"]) is int and report["primary_dbno"] == 7999
                and report["error"] is None and isinstance(ops, list) and len(ops) == len(expected),
                f"invalid X5 writer report at {n}")
        for index, (operation, result) in enumerate(zip(expected, ops)):
            target = operation.get("refno", ELBOW)
            require(result["op"] == operation["op"] and result["refno"] == target
                    and type(result["index"]) is int and result["index"] == index,
                    f"wrong X5 operation result at {n}")
            if "attrs" in operation:
                require(sorted(result["attrs"]) == sorted(operation["attrs"]), "wrong X5 edit attributes")
            if operation["op"] == "insert":
                require(all(result[k] == operation[k] for k in ("owner", "noun", "id"))
                        and result["given"] == ELBOW, "wrong X5 elbow insertion")
    require(document_hash(before["ops"]) == document_hash(after["ops"]),
            "X5 preview and commit differ")


def check_branch(path, branch, row, n, *, aligned=False):
    """Reconcile the original test inputs with the session-pinned extract and index."""
    require(type(row["session"]) is int and row["session"] == n
            and type(branch["selected_session_number"]) is int
            and branch["selected_session_number"] == n and branch["noun_name"] == "BRAN"
            and branch["refno"]["display"] == BRANCH, f"wrong X5 identity at {n}")
    ref = branch["refno"]
    require(all(type(ref.get(k)) is int and ref[k] == nword
                for k, nword in (("word0", 24383), ("word1", 101743)))
            and type(branch.get("noun_hash")) is int and branch["noun_hash"] == 808220,
            "wrong X5 raw branch identity")
    fields = {}
    for field in branch["attributes"]:
        key = field["name"]
        if key in ("CACHID", "NAME", "DESC", "HPOS", "HDIR", "TPOS", "TDIR", "HSTU"):
            require(key not in fields, f"duplicate X5 attribute {key}")
            fields[key] = field
    needed = {"CACHID", "NAME", "HPOS", "HDIR", "TPOS", "TDIR", "HSTU"}
    require(needed <= fields.keys(), f"incomplete X5 branch at {n}")
    cache = fields["CACHID"]
    require(cache["status"]["kind"] == "decoded_explicit"
            and type(cache["storage_type_code"]) is int and cache["storage_type_code"] == 3
            and type(cache["hash"]) is int and cache["hash"] == 0x03bf50d7
            and type(cache["storage"]["storage_words"]) is int and cache["storage"]["storage_words"] == 1
            and type(row["cache"]) is int and type(cache["value"]) is int
            and 0 <= row["cache"] < 2**32 and row["cache"] == cache["value"], "wrong X5 CACHID")
    for key, expected in (("HPOS", [10000, 9341.29, -4004.8]), ("HDIR", [1, 0, 0]),
                          ("TPOS", [12000 if n < 245 else 13000, 9341.29, -4004.8]),
                          ("TDIR", [-1, 0, 0])):
        if aligned and n == 246:
            expected = {"TPOS": [10800, 11541.29, -4004.8], "TDIR": [0, -1, 0]}.get(key, expected)
        v = fields[key]["value"]
        require(type(v) is list and all(type(x) in (int, float) for x in v) and v == expected,
                f"wrong X5 {key} at {n}")
    require(fields["HSTU"]["value"]["display"] == "13245/838807", "wrong X5 tube specification")
    spatial = load(path / "map.json")
    entries = spatial["entries"]
    require(type(spatial["sesno"]) is int and spatial["sesno"] == n and spatial["refno"] == BRANCH
            and type(entries) is list and entries
            and all(type(item) is list and len(item) == 11 and item[1:3] == [24383, 101743]
                    and all(type(word) is int and 0 <= word < 2**32 for word in item) for item in entries)
            and len({item[3] for item in entries}) == len(entries)
            and document_hash(entries) == document_hash(row["keys"]), f"invalid X5 spatial record at {n}")
    return {key: field["value"] for key, field in fields.items()}



def check_leave(branch, member, owner, spatial, *, aligned=False):
    """Compare the two measured ports and stored tube with both ends of the X5 branch."""
    def vector(v):
        require(type(v) is list and len(v) == 3
                and all(type(x) in (int, float) and math.isfinite(x) for x in v), "invalid X5 vector")
        return v

    def direction(v):
        require(abs(math.hypot(*vector(v)) - 1) < 1e-9, "invalid X5 direction")
        return v

    for report, refno, noun, role in ((member, ELBOW, "ELBO", "member"), (owner, BRANCH, "BRAN", "owner")):
        require(report["refno"] == refno and type(report["sesno"]) is int and report["sesno"] == 246
                and report["noun"] == noun and report["role"] == role and report["rules"] == "confirmed",
                "wrong X5 geometry identity")
    require(owner["needs_unconfirmed"] is None, "unresolved X5 geometry")
    points = member["p_points"]
    require(len(points) == 2 and all(type(p["number"]) is int and p["number"] == n and p["bore_mm"] == 65
                                   for n, p in enumerate(points, 1)), "wrong X5 elbow ports")
    if aligned:
        for pt, location, direction_expected in (
                (points[0], [10705, 9341.29, -4004.8], [-1, 0, 0]),
                (points[1], [10800, 9436.29, -4004.8], [0, 1, 0])):
            require(math.dist(vector(pt["position_mm"]), location) < 1e-5
                    and math.dist(direction(pt["direction"]), direction_expected) < 1e-9,
                    "wrong X5 catalogue tangent or port direction")
    segments = owner["segments"]
    require(len(segments) == 2 and {s["entry"] for s in segments} == {"head", "tube"},
            "missing X5 branch segments")
    issues = []
    for point, kind, target, position, axis in (
            (points[0], "head", BRANCH, "HPOS", "HDIR"), (points[1], "tube", ELBOW, "TPOS", "TDIR")):
        segment, = [s for s in segments if s["entry"] == kind]
        expected = vector(branch[position])
        port = vector(point["position_mm"])
        forward, reverse = direction(point["direction"]), direction(branch[axis])
        ends = segment["ends_mm"]
        wanted = [port, expected] if kind == "head" else [expected, port]
        require(segment["refno"] == target and type(segment["holds"]) is bool and len(ends) == 2
                and all(math.dist(vector(actual), goal) < 1e-5 for actual, goal in zip(ends, wanted)),
                "X5 reported segment does not match the port and branch")
        delta = [x - y for x, y in zip(expected, port)]
        along = sum(a*b for a, b in zip(delta, forward))
        lateral = math.hypot(*(a - along*b for a, b in zip(delta, forward)))
        facing = sum(a*b for a, b in zip(forward, reverse))
        if not segment["holds"] or along <= 0 or lateral >= 1e-5 or abs(facing + 1) >= 1e-9:
            issues.append(f"X5 {kind} disconnected (axial {along:.6f} mm, lateral {lateral:.6f} mm, dot {facing:.6f})")
    entries = spatial["entries"]
    require(type(spatial["sesno"]) is int and spatial["sesno"] == 246 and spatial["refno"] == ELBOW
            and type(entries) is list and all(type(row) is list and len(row) == 11
                and all(type(x) is int and 0 <= x < 2**32 for x in row)
                and row[1:3] == [24383, 101744] for row in entries), "wrong X5 elbow SPAMAP")
    keys = sorted(row[3] for row in entries)
    require(keys in ([0], [0, 1]), "missing elbow body, duplicate or unexpected spatial key")
    if keys == [0]:
        issues.append("X5 SPAMAP missing elbow outlet tube (key 1)")
    elif aligned:
        # The catalogue gives this DN65 tube a 73 mm outside diameter.
        # Coordinates are signed tenths of a millimetre stored as u32.
        tube = next(row for row in entries if row[3] == 1)
        bounds = [v if v < 2**31 else v - 2**32 for v in tube[4:10]]
        port, tail = points[1]["position_mm"], branch["TPOS"]
        expected = [round(10 * (port[0] - 36.5)), round(10 * port[1]), round(10 * (port[2] - 36.5)),
                    round(10 * (port[0] + 36.5)), round(10 * tail[1]), round(10 * (port[2] + 36.5))]
        require(bounds == expected, "wrong X5 outlet tube bounds")
    return issues


def check_ports(root, steps, *, required, aligned=False):
    """Keep legacy diagnostics readable. New G1 captures always include both sides."""
    files = ("elbow-geometry.json", "branch-geometry.json", "elbow-map.json")
    if not required and not any((root / side / "246" / name).exists()
                                for side in ("native", "writer") for name in files):
        return
    step = steps[2]
    require(step["session"] == 246, "wrong X5 port check session")
    for side in ("native", "writer"):
        path = root / side / "246"
        branch = load(path / "BRAN.json")
        attrs = {f["name"]: f["value"] for f in branch["attributes"]}
        member, owner, spatial = (load(path / name) for name in files)
        issues = check_leave(attrs, member, owner, spatial, aligned=aligned)
        if aligned:
            # The two authored elements can produce three spatial entries.
            head = load(path / "map.json")["entries"]
            count = load(path / "record.json")["entries"]
            require([row[3] for row in head] == [1] and count == len(head) + len(spatial["entries"]),
                    "X5 spatial total disagrees with stored branch and elbow keys")
            for n in (245, 247, 248):
                prior = load(root / side / str(n) / "elbow-map.json")
                require(prior["refno"] == ELBOW and type(prior["sesno"]) is int and prior["sesno"] == n
                        and prior["entries"] == [], f"unexpected X5 elbow record at {n}")
        if issues:
            step["diagnostics"].setdefault(side, []).extend(issues)
            step["geometry"] = False


def check_ce(root, side, step):
    path = root / side / str(step) / "attributes.log"
    lines = [" ".join(line.split()) for line in path.read_text(encoding="utf-8-sig").splitlines() if line.strip()]
    marker = f"{root.name} {side} {step}"
    begin, end = (f"X5-CE-{label} {marker}" for label in ("BEGIN", "END"))
    done = "PIPE-EXPORTED" if step == "export" else "CREATE-DONE"
    require([line for line in lines if line.startswith("X5-CE-")] == [begin, end]
            and lines[-1] == done and lines.count(done) == 1
            and not any(re.search(r"^\(\d+,\d+\)|PML-ERR", line) for line in lines),
            f"incomplete CHECK CE log {marker}")
    section = lines[lines.index(begin) + 1:lines.index(end)]
    expected = ["BRANCH /E3DIO-X5-V2-BRAN", "A 10 HEAD REFERENCE NOT SET", "B 10 TAIL REFERENCE NOT SET"]
    if step != 246:
        expected.append("C540 THIS BRANCH HAS NO COMPONENTS")
    expected.append("END")
    require(section and section[-1] == "END"
            and [line for line in section if line in expected] == expected, f"missing CHECK CE result {marker}")
    # Keep all unexpected diagnostics, including intermediate E710 on an elbow that is later deleted.
    return [line for line in section if line not in expected
            and not re.fullmatch(r"Date \d{1,2} [A-Za-z]{3} \d{4} Time \d\d:\d\d", line)]


def check_steps(root, native, writer):
    require(len(native) == len(writer) == 6 and all(type(i) is int and 0 <= i < 2**32 for i in native + writer),
            "invalid CACHID sequence")
    require(writer[1] == writer[2], "writer reset CACHID on tail move")
    rows = []
    last = {}
    source = None
    for step in range(243, 249):
        prev, pages, diagnostics = [], [], {}
        for side in ("native", "writer"):
            row = load(root / side / str(step) / "session.json")
            page, end, before = row["page"], row["end_page"], row["previous_page"]
            require(all(type(i) is int and 0 < i < 2**32
                        for i in (page, end, before, row["sesno"], row["tail"]["base_sesno"]))
                    and row["sesno"] == step and before < page <= end
                    and row["tail"]["base_sesno"] == step - 1
                    and type(row["tail"]["reason"]) is int and row["tail"]["reason"] != 15
                    and (side not in last or (before == last[side][0] and page > last[side][1])),
                    f"invalid session chain {root.name}/{side}/{step}")
            last[side] = page, end
            prev.append(before)
            pages.append(page)
            # Only the native side and the writer handoff at 248 perform a TTY save.
            if step > 243 and (side == "native" or step == 248):
                diagnostics[side] = check_ce(root, side, step)
            if step == 248:
                diagnostics[f"{side}/export"] = check_ce(root, side, "export")
        if step == 243:
            require(last["native"] == last["writer"] and prev[0] == prev[1] and native[0] == writer[0],
                    "mismatched X5 starting session")
            continue
        key = f"x5/{root.name}/{step}"
        diff = load(root / f"diff-{step}.json")
        base = diff["content"].get("base_session")
        require(type(base) is int and base == 243, f"wrong continuation base session {key}")
        strict = strict_result(diff, step, key)
        require(type(diff["content"]["record"]["compared"]) is int
                and diff["content"]["record"]["compared"] > 0, f"missing records {key}")
        for letter, side, page in zip("ab", ("native", "writer"), pages):
            path = PureWindowsPath(diff[f"input_{letter}"])
            require(path.is_absolute() and len(path.parents) >= 5 and ".." not in path.parts,
                    f"invalid input path {key}/{side}")
            if source is None:
                source = path.parents[4]
            require(path == source / root.name / side / "AvevaMarineSample/ams000/ams7999_0001"
                    and type(diff[f"session_page_{letter}"]) is int and diff[f"session_page_{letter}"] == page,
                    f"wrong input or session page {key}/{side}")
        changes = [w for w in diff["session"]["diffs"] if w["word"] == 1]
        require((not changes if prev[0] == prev[1] else
                 len(changes) == 1 and 1 in diff["session"]["unexempted"]
                 and all(type(changes[0][k]) is int for k in "ab")
                 and [changes[0]["a"], changes[0]["b"]] == prev), f"PREVSP mismatch {key}")
        cache = [native[step - 243], writer[step - 243]]
        changes = [d for d in diff["content"]["record"]["diffs"]
                   if d["key"] == "explicit:CACHID" and d["refno"] == "24383/101743"]
        require((not changes if cache[0] == cache[1] else
                 len(changes) == 1 and changes[0]["noun"] == "BRAN" and changes[0]["exempt"] is False
                 and all(changes[0][k] == [3072, value] and all(type(i) is int for i in changes[0][k])
                         for k, value in zip("ab", cache))), f"CACHID mismatch {key}")
        rows.append(dict(session=step, strict=strict, previous_pages=prev, cache=cache,
                         geometry=not any(diagnostics.values()), diagnostics=diagnostics))
    return rows
