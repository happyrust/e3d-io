"""Recheck the captured E3D 3.1 equipment-move evidence and optionally the two original databases."""

import argparse
from write_evidence import strict_result
from write_session_pages import PAGE, page_counts, split_allocation
import hashlib
import json
import math
import re
import sys
import struct
import zipfile
from pathlib import Path, PureWindowsPath

from compare_equipment import BRANCH, CENTRES, PORTS, attributes, geometry
from verify_pipe_evidence import check_session, check_strict_details, spatial, value

OFFSETS = (50, 100, 25, 0)
IDS = (57737, 57738, 57798, 57801, 57820, 57710, 26732, 26736)
HISTORY = (57737, 57801, 26732, 26736)
SCOPES = {"session", "page0", "base", "elements", "record", "table", "page1"}
SIDES = ("native", "writer")


def require(ok, why):
    if not ok:
        raise ValueError(why)


def checked(p):
    for parent in (p, *p.parents):
        require(
            not parent.is_symlink()
            and not getattr(parent, "is_junction", lambda: False)(),
            "linked evidence",
        )
    return p


def raw(p):
    return checked(p).read_bytes()


def read(p):
    return value(checked(p))


def sha(data):
    return hashlib.sha256(data).hexdigest()


def unique_json(line):
    def fields(pairs):
        obj = dict(pairs)
        require(len(obj) == len(pairs), "duplicate JSON field")
        return obj

    return json.loads(line, object_pairs_hook=fields)


def runtime(folder, pins, seen):
    records = [unique_json(line) for line in raw(folder / "runtime.jsonl").splitlines()]
    require(
        len(records) == 4
        and all(type(row) is dict for row in records)
        and type(records[-1].get("exit")) is int
        and records[-1] == {"exit": 0}
        and records[0]["macro"] == "run.mac",
        "incomplete runtime",
    )
    pid = records[0]["pid"]
    require(
        type(pid) is int and pid > 0 and raw(folder / "tty.pid").decode("utf-8-sig").strip() == str(pid),
        "wrong process id",
    )
    modules = {r["module"].lower(): r["sha256"].lower() for r in records[1:3]}
    require(modules == {"core.dll": pins[4], "core3d.dll": pins[5]}, "runtime mismatch")
    # Windows can recycle process IDs. The macro includes its original output
    # directory, so matching both bytes and PID detects a replay without
    # rejecting two genuine processes that happened to reuse the same ID.
    launch = (pid, sha(raw(folder / "run.mac")))
    require(launch not in seen, "duplicate capture process")
    seen.add(launch)
    lines = raw(folder / "attributes.log").decode("utf-8-sig").splitlines()
    require(
        not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", s) for s in lines), "TTY error"
    )
    return lines


def move_log(folder, i, pins, seen):
    lines = runtime(folder, pins, seen)
    macro = raw(folder / "run.mac").decode("ascii").rstrip("\r\n").splitlines()
    z = 3966.8 - OFFSETS[i]
    eq = 5111 - OFFSETS[i]
    note = [f"DESC 'MOVE-CONTINUE-{i}'"] if i else []
    cmds = [
        "=24381/57737",
        f"POS E 596.16 S 9475.14 D {eq}",
        *note,
        BRANCH,
        f"TPOS E 3114.392535356683 S 13150.270902140908 D {z:.1f}",
        *note,
        BRANCH + "/E4",
        f"POS E 7528.578337 S 12872.553871 D {z:.1f}",
        "SAVEWORK",
        "=24381/57737",
        "Q POS",
        "Q DESC",
        BRANCH,
        "Q TPOS",
        "Q DESC",
    ]
    # Compare numerical Z literals exactly as doubles. Older PowerShell
    # captures rendered the decimal cast of 3966.8 with all trailing digits.
    for index, line in enumerate(macro):
        if line.startswith(("TPOS E ", "POS E 7528.")):
            prefix, sep, depth = line.rpartition(" D ")
            require(
                sep and re.fullmatch(r"[0-9]+\.[0-9]+", depth) and float(depth) == z,
                "wrong macro elevation",
            )
            macro[index] = prefix + sep + f"{z:.1f}"
    body = [
        s
        for c in cmds
        for s in [c, "handle any", "  $P PML-ERR $!!error.text", "endhandle"]
    ]
    require(
        macro[0] == "ONERROR CONTINUE"
        and re.fullmatch(r'ALPHA LOG ".+/attributes.log" OVER', macro[1])
        and macro[2] == "PREC 6 DP"
        and macro[3:-3] == body
        and macro[-3:] == ["$P " + lines[-1], "ALPHA LOG END", "FINISH"]
        and re.fullmatch("MOVE-[a-f0-9]{32}", lines[-1])
        and len(lines) == 10,
        "wrong native steps",
    )
    require(
        lines[4] == f"Position E 596.16mm S 9475.14mm D {eq}mm"
        and lines[7] == f"Tposition E 3114.392535mm S 13150.270902mm D {z:.1f}mm"
        and lines[5]
        == lines[8]
        == ("Description " + (f"MOVE-CONTINUE-{i}" if i else "unset")),
        "wrong SAVEWORK readback",
    )


def attr(rec, name):
    matches = [a["value"] for a in rec["attributes"] if a["name"] == name]
    require(len(matches) == 1, "missing or duplicate " + name)
    return matches[0]


def vector(act, expected, tol=0.000001):
    require(
        len(act) == len(expected) == 3
        and all(type(v) in (int, float) and math.isfinite(v) for v in act)
        and math.dist(act, expected) <= tol,
        "wrong vector",
    )


def check_records(ex, i):
    result = {}
    for key in IDS:
        record = read(ex / f"{key}.json")
        peer = key > 50000
        ref = f"{24381 if peer else 24384}/{key}"
        session = (525 if peer else 1216) + i
        require(
            record["selected_session_number"] == session
            and record["refno"]["display"] == ref,
            "wrong record",
        )
        expected = {
            57737: "EQUI",
            57738: "SUBE",
            57798: "SUBE",
            57820: "SUBE",
            57801: "NOZZ",
            57710: "NOZZ",
            26732: "BRAN",
            26736: "ELBO",
        }[key]
        require(record["noun_name"] == expected, "wrong noun")
        if i < 3 and key in HISTORY:
            later = read(ex / f"historical-{key}.json")
            require(
                later["refno"] == record["refno"]
                and later["noun_name"] == expected
                and later["attributes"] == record["attributes"]
                and later["selected_session_number"] == session,
                "historical snapshot mismatch",
            )
        table = read(ex / f"map-{key}.json")
        require(
            table["refno"] == ref and table["sesno"] == session,
            "wrong spatial identity",
        )
        entries = table["entries"]
        if key in (57801, 57710, 26732, 26736):
            require(
                entries
                and all(
                    len(r) == 11 and r[1:3] == [24381 if peer else 24384, key]
                    for r in entries
                ),
                "missing or invalid spatial entries",
            )
        if key == 57737:
            vector(attr(record, "POS"), [596.16, -9475.14, -5111 + OFFSETS[i]])
            vector(attr(record, "ORI"), [0, -90, 93.6])
        if key in (57738, 57798, 57820):
            require(
                attr(record, "CACHID") == i + (2 if key == 57798 else 1),
                "wrong SUBE CACHID",
            )
        if key in (57710, 57801):
            require(
                attr(record, "CREF")["display"] == "24384/26732",
                "missing nozzle backlink",
            )
        if key == 57801:
            vector(attr(record, "POS"), [1163.2, -2282.5, 3826])
            vector(attr(record, "ORI"), [180, 0, 90])
        if key == 26732:
            vector(
                attr(record, "TPOS"),
                [3114.392535356683, -13150.270902140908, -3966.8 + OFFSETS[i]],
            )
            require(
                attr(record, "HREF")["display"] == "24381/57710"
                and attr(record, "TREF")["display"] == "24381/57801",
                "wrong branch links",
            )
        if key == 26736:
            vector(
                attr(record, "POS"), [7528.578337, -12872.553871, -3966.8 + OFFSETS[i]]
            )
        if key in (57737, 26732) and i:
            require(attr(record, "DESC") == f"MOVE-CONTINUE-{i}", "wrong native edit")
        require(
            len({a["name"] for a in record["attributes"]}) == len(record["attributes"]),
            "duplicate record field",
        )
        result[key] = (
            {a["name"]: a.get("value") for a in record["attributes"]},
            entries,
        )
    return result


def export(ex, i, pins, seen):
    runtime(ex, pins, seen)
    template = (
        raw(Path(__file__).with_name("equipment_export.mac"))
        .decode("ascii")
        .splitlines()
    )
    macro = raw(ex / "run.mac").decode("ascii").rstrip("\r\n").splitlines()
    base = re.fullmatch('ALPHA LOG "(.+)/attributes.log" OVER', macro[0])
    require(
        base and [s.replace("@DIR@", base[1]) for s in template] == macro,
        "unexpected export macro",
    )
    lines = raw(ex / "check.log").decode("utf-8-sig").splitlines()
    require(
        len(lines) == 16
        and lines[-1] == "CHECK-DONE"
        and lines[2::5]
        == ["BRANCH " + BRANCH, "NOZZLE =24381/57710", "NOZZLE =24381/57801"]
        and lines[4::5] == ["*--* NO DATA INCONSISTENCIES *--*"] * 3,
        "CHECK CE failed",
    )
    state = read(ex / "states.json")
    require(len(state["before"]) == len(state["after"]) == 2, "missing database states")
    for a, b in zip(state["before"], state["after"]):
        require(
            a["sha256_except_expng"] == b["sha256_except_expng"]
            and re.fullmatch("[a-fA-F0-9]{64}", a["sha256_except_expng"])
            and b["expng"] >= a["expng"],
            "export changed database",
        )
    spatial(checked(ex / "spatial.json"), "24384/26732", 1216 + i, 4, 9)
    dz = OFFSETS[i]

    def translate(point):
        return (point[0], point[1], point[2] + dz)

    ports = PORTS[:7] + [translate(p) for p in PORTS[7:]]
    centres = {**CENTRES, "E4": translate(CENTRES["E4"])}
    normalized, gap = geometry(raw(ex / "pipe.rvm"), ports, centres)
    log = raw(ex / "attributes.log")
    count = attributes(log, expected_ports=ports)
    require(
        count == 472 and len(normalized) == 3520, "incomplete geometry or attributes"
    )
    return {
        "attributes": sha(log),
        "normalized_rvm": sha(normalized),
        "max_gap_mm": gap,
    }, check_records(ex, i)


def same_plan(a, b):
    # A serde_json number parsed and re-encoded by the Rust CLI may differ
    # in its last decimal. Never coerce integers, booleans, strings or keys.
    if type(a) is not type(b):
        return False
    if isinstance(a, float):
        return (
            math.isfinite(a)
            and math.isfinite(b)
            and abs(a - b) <= 2 * max(math.ulp(a), math.ulp(b))
        )
    if isinstance(a, list):
        return len(a) == len(b) and all(same_plan(x, y) for x, y in zip(a, b))
    if isinstance(a, dict):
        return a.keys() == b.keys() and all(same_plan(a[k], b[k]) for k in a)
    return a == b


def journal(root, *, history=None):
    supplied = read(root / "preview.json")
    receipt = read(root / "commit.json")
    recovery = read(root / "recovery.json")
    op = receipt["operation_id"]
    require(
        re.fullmatch(r"equipment-[a-f0-9]+-\d+-\d+", op)
        and op == supplied["operation_id"] == recovery["operation_id"],
        "operation mismatch",
    )
    require(
        supplied.pop("status") == "previewed"
        and supplied["in_place"] is False
        and supplied["equipment"] == "24381/57737"
        and supplied["delta_mm"] == [0, 0, 50]
        and receipt["status"] == recovery["status"] == "verified"
        and receipt["copy"] is recovery["copy"] is recovery["finalised"] is True
        and receipt["replay_allowed"] is recovery["replay_allowed"] is False,
        "not verified",
    )
    folder = root / "state" / op
    name = PureWindowsPath(supplied.pop("plan")).name
    require(
        re.fullmatch(r"move-[a-f0-9]{64}\.json", name)
        and sha(raw(folder / name)) == name[5:-5]
        and read(folder / name) == supplied,
        "bad preview",
    )
    lines = raw(folder / "journal.jsonl")
    require(lines.endswith(b"\n"), "partial journal")
    previous = ""
    records = []
    for line in lines.splitlines():
        body = unique_json(line)
        item = body["item"]
        require(
            line.startswith(b'{"digest":"')
            and item["sequence"] == len(records)
            and item["previous"] == previous,
            "bad chain",
        )
        payload = line.split(b'","item":', 1)[1][:-1]
        previous = sha(payload)
        require(
            body["digest"] == previous and json.loads(payload) == item, "bad digest"
        )
        records.append(item)
    require(
        [v["phase"] for v in records]
        == [
            "move_prepared",
            "move_backed_up",
            "move_staged",
            "publishing",
            "published",
            "publishing",
            "published",
            "move_verified",
            "copy_published",
        ],
        "incomplete publication",
    )
    begin = records[0]["data"]
    require(
        begin["operation_id"] == op
        and same_plan(begin["changes"], supplied["databases"])
        and begin["plan_sha256"] == name[5:-5]
        and begin["schema"] == supplied["dependencies"]["schema"]
        and begin["destination"] == records[8]["data"]["output"] == receipt["output"]
        and begin["copy"] is True
        and begin["session"] == supplied["session"]
        and begin["delta_mm"] == supplied["delta_mm"]
        and records[1]["data"]["count"] == records[7]["data"]["count"] == 2,
        "journal disagrees with preview",
    )
    eq, pipe = supplied["databases"]
    require(
        [eq["dbno"], pipe["dbno"]] == [7997, 8000]
        and len(eq["equipment"]["nozzles"]) == 8
        and eq["branches"] == []
        and len(pipe["branches"]) == 1
        and pipe["equipment"] is None,
        "unexpected participants",
    )
    route = pipe["branches"][0]
    require(
        route["nozzle"] == "24381/57801"
        and route["end"] == "tail"
        and route["branch"] == "24384/26732"
        and [e["refno"] for e in route["elbows"]] == ["24384/26736"]
        and [row["tube"] for row in route["selection"]] == ["13245/838807"] * 5,
        "incorrect plan",
    )
    for i, (n, session) in enumerate(((7997, 525), (8000, 1216))):
        db = begin["databases"][i]
        snap = supplied["dependencies"]["files"][db["relative"]]
        expected = records[2]["data"]["expected"][i]
        actual = receipt["databases"][i]
        proof = recovery["databases"][i]
        require(
            expected["session"]
            == actual["session"]
            == proof["session"]
            == session
            == db["source"]["session"] + 1
            and db["dbno"] == actual["dbno"] == proof["dbno"] == n
            and proof["state"] == "published"
            and expected["sha256"] == actual["sha256"] == proof["sha256"]
            and actual["appended_sha256"] == expected["appended_sha256"]
            and snap["sha256"] == db["source"]["sha256"]
            and snap["bytes"] == db["source"]["bytes"]
            and records[3 + 2 * i]["data"]["dbno"]
            == records[4 + 2 * i]["data"]["dbno"]
            == n,
            "publication mismatch",
        )
        backup = folder / f"backup-{n}.db"
        if backup.exists():
            require(sha_file(backup) == snap["sha256"], "damaged backup")
        if history is not None:
            history[n] = (db["source"], expected)
    return supplied


def sha_file(path):
    with checked(path).open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def page_number(number):
    return type(number) is int and 0 < number < 2**32


def validate_history(event, diff, dbno, round_no, prior, initial):
    """Check both physical histories without exempting any strict difference."""
    source, staged = initial
    require(
        all(page_number(row[k]) for row in (source, staged) for k in ("page", "end"))
        and source["page"] <= source["end"] < staged["page"] == staged["end"]
        and staged["session"] == source["session"] + 1
        and event["session"] == staged["session"] + round_no,
        "invalid initial history",
    )
    for side, column in zip(SIDES, "ab"):
        session = event[side]
        last = prior.get((side, dbno), source)
        require(
            all(page_number(session[k]) for k in ("page", "previous_page", "end_page"))
            and session["sesno"] == event["session"]
            and session["previous_page"] == last["page"]
            and last["end"] < session["page"] <= session["end_page"]
            and session["page"] == diff["session_page_" + column],
            "invalid session chain or extent",
        )
        if not round_no and side == "writer":
            require(
                session["page"] == staged["page"]
                and session["end_page"] == staged["end"],
                "first writer session differs from projected publication",
            )
        prior[side, dbno] = {"page": session["page"], "end": session["end_page"]}

    a, b = (event[side]["previous_page"] for side in SIDES)
    header = diff["session"]
    words = header["diffs"]
    unexempted = header["unexempted"]
    require(
        all(type(d["word"]) is int and 0 <= d["word"] < 512 for d in words)
        and all(type(n) is int and 0 <= n < 512 for n in unexempted),
        "bad session word number",
    )
    prevsp = [w for w in words if w["word"] == 1]
    require(
        (not prevsp and 1 not in unexempted)
        if a == b
        else (
            len(prevsp) == 1
            and page_number(prevsp[0]["a"])
            and page_number(prevsp[0]["b"])
            and (prevsp[0]["a"], prevsp[0]["b"]) == (a, b)
            and 1 in unexempted
        ),
        "PREVSP detail, verdict and session history disagree",
    )
    if a != b:
        return {
            "dbno": dbno,
            "session": event["session"],
            "native": a,
            "writer": b,
            "delta_pages": a - b,
        }
    return None


def audit_first_save(root, events, first_save_sha256, archive):
    """Only a caller-supplied digest authorizes checking a detached pair."""
    from move_first_save import receipt_rows, verify

    pin = root / "first-save-pin.json"
    local = root / "first-save"
    if archive is not None:
        require(first_save_sha256 is not None, "supply the independent first-save digest")
    if (first_save_sha256 is None and not pin.exists() and not local.exists()
            and not any("first_save_sha256" in event for event in events)):
        return None
    identity = read(pin)["sha256"]
    if first_save_sha256 is None:
        receipt_rows(local, root, identity)
        return None
    require(identity == first_save_sha256, "wrong independent first-save digest")
    return verify(archive if archive is not None else local, root, identity)


def audit(root, *, first_save_sha256=None, archive=None):
    root = checked(root.absolute())
    initial = {}
    plan = journal(root, history=initial)
    pins = [r["Hash"].lower() for r in read(root / "pins.json")]
    require(
        len(pins) == 8
        and all(re.fullmatch("[0-9a-f]{64}", p) for p in pins)
        and pins[6:]
        == [
            sha(raw(Path(__file__).with_name(k)))
            for k in ("parity_exempt.tsv", "equipment_export.mac")
        ],
        "invalid pins",
    )
    events = read(root / "events.json")
    require(isinstance(events, list) and len(events) == 8, "missing events")
    pair_evidence = audit_first_save(root, events, first_save_sha256, archive)
    seen = set()
    pairs = []
    history = {}
    page_differences = []
    results = []
    for i, dz in enumerate(OFFSETS):
        for key, dbno, start in (("peer", 7997, 525), ("design", 8000, 1216)):
            number = start + i
            (event,) = [r for r in events if r["round"] == i and r["db"] == key]
            file = checked(root / f"{key}-{i}.json")
            diff = read(file)
            pair = check_session(file, number)
            require(
                type(diff["content"].get("base_session")) is int
                and diff["content"]["base_session"] == start - 2,
                "unexpected common history",
            )
            check_strict_details(diff)
            require(strict_result(diff, number, f"move/{dbno}/{number}") == pair["pass"],
                    "inconsistent seven-domain verdict")
            require(
                type(event["round"]) is int
                and type(event["strict"]) is int
                and type(event["session"]) is int
                and type(event["lift"]) is int,
                "invalid event types",
            )
            difference = validate_history(event, diff, dbno, i, history, initial[dbno])
            if difference is not None:
                page_differences.append(difference)
            require(
                event["lift"] == dz
                and event["session"] == number
                and event["strict"] == int(not pair["pass"]),
                "wrong event verdict",
            )
            require(set(diff["summary"]["scopes"]) == SCOPES, "missing domain")
            for k in SCOPES - {"page0", "session"}:
                data = diff["content"][k]
                counts = diff["summary"]["scopes"][k]
                require(
                    data["diff_count"] == counts["diffs"]
                    and data["unexempted_count"] == counts["unexempted"]
                    and (k == "base" or len(data["diffs"]) == data["diff_count"]),
                    "missing comparison detail",
                )
            tables = diff["content"]["table"]["compared"]
            require(
                len(tables) == len({t["table"] for t in tables})
                and {"SPAMAP", "CLAIM"} <= {t["table"] for t in tables}
                and all(
                    type(t[k]) is int and t[k] >= 0
                    for t in tables
                    for k in ("diffs", "unexempted", "entries_a", "entries_b")
                )
                and all(t["unexempted"] <= t["diffs"] for t in tables)
                and sum(t["unexempted"] for t in tables)
                == diff["content"]["table"]["unexempted_count"]
                and sum(t["diffs"] for t in tables)
                == diff["content"]["table"]["diff_count"],
                "missing table details",
            )
            for name, side in zip("ab", SIDES):
                session = event[side]
                require(
                    PureWindowsPath(diff["input_" + name]).parts[-4:]
                    == (side, "AvevaMarineSample", "ams000", f"ams{dbno}_0001")
                    and session["sesno"] == number,
                    "wrong session history",
                )
                if i == 0:
                    require(
                        all(
                            session[k] == plan["session"][k]
                            for k in ("user", "comment")
                        ),
                        "metadata mismatch",
                    )
            pairs.append({"dbno": dbno, **pair})
        exports = []
        for side in SIDES:
            if side == "native" or i:
                move_log(root / side / f"move-{i}", i, pins, seen)
            exports.append(export(root / side / f"export-{i}", i, pins, seen))
        require(
            exports[0] == exports[1], "attributes, records, SPAMAP or geometry differ"
        )
        results.append({"lift_mm": dz, **exports[0][0]})
    require(len(seen) == 15, "missing native runs")
    return {
        "strict": sum(r["pass"] for r in pairs),
        "first_save_files": pair_evidence,
        "sessions": pairs,
        "previous_page_differences": page_differences,
        "rounds": results,
        "runs": len(seen),
        "history": 24,
        "checks": 24,
        "max_gap_mm": max(v["max_gap_mm"] for v in results),
    }


def page_layout(root, deltas):
    """Diagnose page allocation in retained tail blocks, without reconstructing or opening a project."""
    preview = read(root / "preview.json")["dependencies"]["files"]
    events = read(root / "events.json")
    result = []
    for side in SIDES:
        archive = deltas / f"capture-{side}-AvevaMarineSample.zip"
        require(sha_file(archive) == read(archive.with_suffix(".json"))["sha256"], "wrong delta archive")
        with zipfile.ZipFile(archive) as z:
            require(len(z.namelist()) == len(set(z.namelist())), "duplicate delta archive member")
            require(z.getinfo("manifest.json").file_size <= 8 * 1024**2, "oversized delta manifest")
            manifest = unique_json(z.read("manifest.json"))
            size = manifest["block_size"]
            require(type(size) is int and size == 1024**2, "unknown delta block size")
            for dbno, role in ((7997, "peer"), (8000, "design")):
                name = f"ams000\\ams{dbno}_0001"
                db = manifest["files"][name]
                origin = preview["AvevaMarineSample\\" + name]
                require(db["original"] == manifest["baseline"][name] == origin["sha256"], "wrong delta source")
                offset, digest = db["changed_blocks"][-1]
                require(type(offset) is int and offset >= 0 and offset % size == 0
                        and re.fullmatch("[0-9a-f]{64}", digest), "invalid tail identity")
                entry = z.getinfo("blocks/" + digest)
                require(type(db["bytes"]) is int and 0 < entry.file_size <= size
                        and offset + entry.file_size == db["bytes"]
                        and entry.file_size % 2048 == 0, "invalid tail extent")
                block = z.read(entry)
                require(sha(block) == digest, "wrong tail digest")
                for event in sorted((v for v in events if v["db"] == role), key=lambda v: v["round"]):
                    row = event[side]
                    first, page = row["previous_page"], row["page"]
                    require(offset <= first * 2048 < page * 2048 < db["bytes"], "session outside saved tail")
                    header = struct.unpack_from(">10I", block, page * 2048 - offset)
                    require(header[:4] == (3, first, 1, row["sesno"]) and header[7] == row["index_root"]
                            and row["end_page"] <= header[5] < db["bytes"] // 2048,
                            "session page disagrees with capture")
                    # Preserve the historical whole interval. Later logins can
                    # extend word 5 on the previous header after its first save.
                    origin = offset // PAGE
                    counts, prefix = page_counts(block, first + 1, page, origin=origin)
                    prior = struct.unpack_from(">7I", block, first * PAGE - offset)
                    require(prior[0] == 3 and prior[2] == 1 and prior[3] == row["sesno"] - 1
                            and prior[6] == 1, "wrong retained predecessor")
                    split = split_allocation(block, first, prior[5], page, origin=origin)
                    result.append(dict(side=side, dbno=dbno, session=row["sesno"], page=page,
                                       previous_page=first, captured_end=row["end_page"], later_end=header[5],
                                       leading_claim_pages=prefix, between_sessions=counts, **split))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--first-save-sha256", help="also check the original files against this external pin")
    parser.add_argument("--archive", type=Path, help="detached first-save folder, requires --first-save-sha256")
    parser.add_argument("--page-deltas", type=Path, help="Optional directory with both retained block archives and their digests")
    args = parser.parse_args()
    try:
        result = audit(args.root.absolute(), first_save_sha256=args.first_save_sha256,
                       archive=args.archive.absolute() if args.archive else None)
        if args.page_deltas:
            result["page_layout"] = page_layout(args.root, args.page_deltas)
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        IndexError,
        AttributeError,
        OverflowError,
        zipfile.BadZipFile,
        struct.error,
        RuntimeError,
    ) as exc:
        print("UNJUDGED", exc, file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2))
    return 0 if result["strict"] == 8 else 1


if __name__ == "__main__":
    sys.exit(main())
