"""Verify a five-step equipment pair offline, or collect final session readbacks."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

STEPS = ("create", "resize", "rotate", "position", "remove")
SIDES = ("native", "writer")
DIMENSIONS = {
    "BOX": ("XLEN", 40, 55),
    "CYLI": ("DIAM", 40, 52),
    "CONE": ("DBOT", 60, 70),
    "DISH": ("DIAM", 80, 90),
    "SNOU": ("HEIG", 80, 92),
    "PYRA": ("XBOT", 80, 96),
    "CTOR": ("ROUT", 100, 120),
    "RTOR": ("HEIG", 30, 48),
}
SCOPES = {"session", "page0", "page1", "base", "elements", "record", "table"}
PHASES = ("prepared", "backed_up", "staged", "publishing", "published", "verified")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def checked(path):
    for part in (path, *path.parents):
        require(not part.is_symlink() and not getattr(part, "is_junction", lambda: False)(),
                f"linked evidence {part.name}")
    return path


def read(path):
    return json.loads(checked(path).read_text(encoding="utf-8-sig"))


def write(path, value):
    with checked(path).open("x", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2, ensure_ascii=False)


def sha(path):
    with checked(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def digest(value):
    require(isinstance(value, str) and re.fullmatch("[0-9a-fA-F]{64}", value), "invalid SHA-256")
    return value.lower()


def field(obj, key):
    rows = [a for a in obj["attributes"] if a["name"] == key]
    require(len(rows) == 1, f"missing or duplicate {key}")
    return rows[0]["value"]


def same_vector(actual, expected):
    return (isinstance(actual, list) and len(actual) == 3 and
            all(type(v) in (int, float) and math.isfinite(v) and abs(v - target) <= 1e-5
                for v, target in zip(actual, expected)))


def journal(folder, receipt, preview):
    log = checked(folder / receipt["operation_id"] / "journal.jsonl")
    raw = log.read_bytes()
    require(raw.endswith(b"\n"), "incomplete journal")
    rows = [json.loads(line) for line in raw.splitlines()]
    require(len(rows) == len(PHASES), "missing journal stage")
    prev = ""
    data = []
    for i, record in enumerate(rows):
        item = record["item"]
        require(item["sequence"] == i and item["phase"] == PHASES[i] and item["previous"] == prev,
                "incorrect journal sequence")
        payload = json.dumps(item, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()
        prev = hashlib.sha256(payload).hexdigest()
        require(record["digest"] == prev, "journal digest")
        data.append(item["data"])
    begin, backup, staged, _, published, verified = data
    require(begin["operation_id"] == receipt["operation_id"] == preview["operation_id"]
            and begin["changes"] == preview["changes"] == receipt["changes"]
            and begin["source"] == preview["source"] and begin["source"]["dbno"] == 8000
            and begin["ops_sha256"] == preview["ops_sha256"] == sha(folder / "ops.json"),
            "wrong plan or instructions")
    require(backup["sha256"] == digest(begin["source"]["sha256"])
            and staged["session"] == published["session"] == receipt["session"]
            and staged["appended_sha256"] == digest(receipt["appended_sha256"])
            and staged["sha256"] == verified["sha256"] == digest(receipt["sha256"]),
            "contradictory commit stages")
    evidence = read(folder / "verified.json")
    require(evidence["status"] == "verified" and evidence["phase"] == "verified"
            and evidence["backup_valid"] is True and evidence["replay_allowed"] is False
            and evidence["operation_id"] == receipt["operation_id"]
            and evidence["expected"] == begin["changes"]
            and all(evidence["current"][key] == staged[key] for key in
                    ("sha256", "page0", "page1", "bytes", "session", "page", "end")),
            "inconsistent readback")
    return backup["sha256"]


def check_diff(diff, row, sessions):
    session = row["session"]
    require(diff["session_a"] == diff["session_b"] == session, "wrong session comparison")
    for side, key in zip(SIDES, ("a", "b")):
        source = diff["input_" + key].replace("\\", "/").lower()
        require(source.endswith(f"/{side}/avevamarinesample/ams000/ams8000_0001")
                and diff["session_page_" + key] == sessions[side][session]["page"],
                "wrong side or session page")
    require(diff["content"]["base_session"] == 1220, "wrong common history")
    scopes = diff["summary"]["scopes"]
    require(set(scopes) == SCOPES and scopes == row["scopes"], "missing comparison scope")
    for name, counts in scopes.items():
        total, unexempted = counts["diffs"], counts["unexempted"]
        require(type(total) is int and type(unexempted) is int and 0 <= unexempted <= total,
                "invalid comparison count")
        if name in ("page0", "session"):
            part = diff[name]
            require(len(part["diffs"]) == total and len(part["unexempted"]) == unexempted,
                    "missing header details")
        else:
            part = diff["content"][name]
            require(part["diff_count"] == total and part["unexempted_count"] == unexempted,
                    "incorrect content counts")
            if name != "base":
                require(len(part["diffs"]) == total, "incomplete comparison details")
    tables = diff["content"]["table"]["compared"]
    require(len(tables) == 4 and {r["table"] for r in tables} == {"NAME", "TYPEX", "CLAIM", "SPAMAP"}
            and sum(r["diffs"] for r in tables) == scopes["table"]["diffs"]
            and sum(r["unexempted"] for r in tables) == scopes["table"]["unexempted"],
            "missing or conflicting table evidence")
    passed = all(not item["unexempted"] for item in scopes.values())
    require(diff["summary"]["pass"] is passed and type(row["strict"]) is int
            and row["strict"] == int(not passed), "contradictory comparison verdict")
    return passed


def check_shape(obj, noun, rid, session, step, index):
    require(obj["selected_session_number"] == session and obj["noun_name"] == noun
            and obj["refno"]["display"] == rid and field(obj, "NAME") == "/PRIM-" + noun,
            "wrong object or business session")
    key, before, after = DIMENSIONS[noun]
    require(field(obj, key) == (before if step == "create" else after), f"wrong {noun} dimension")
    require(same_vector(field(obj, "POS"), [index * 300, 100, 100] if step == "position" else [0] * 3),
            "wrong element position")
    angle = 90 if step in ("rotate", "position") else 0
    require(same_vector(field(obj, "ORI"), [0, 0, angle]), "wrong element orientation")


def expected_commands(step, resume, creation):
    if resume:
        commands = ["/PRIM-GROUP", "Q MEM"]
        if step != "remove":
            for noun in DIMENSIONS:
                commands.extend(["/PRIM-" + noun, "Q TYPE", "Q POS", "Q REFNO"])
        commands.extend(["/PRIM-GROUP", f"DESC 'CHECK-{step}'"])
    else:
        commands = ["/EQ-ROUNDTRIP", "NEW SUBE /PRIM-GROUP"] if step == "create" else []
        for i, (noun, (key, _, size)) in enumerate(DIMENSIONS.items(), 1):
            label = "/PRIM-" + noun
            if step == "create":
                commands.append(f"NEW {noun} {label}")
                commands.extend(f"{k} {v}" for k, v in creation[i]["attrs"].items())
            else:
                action = {"resize": f"{key} {size}", "rotate": "ORI Y IS W AND Z IS U",
                          "position": f"POS E {300 * i} N 100 U 100", "remove": f"DELETE {noun}"}
                commands.extend([label, action[step]])
    return commands + ["SAVEWORK"]


def check_runtime(path, pins, seen, commands):
    rows = [json.loads(line) for line in checked(path / "runtime.jsonl").read_bytes().splitlines()]
    modules = [r for r in rows if "module" in r]
    require(len(rows) == 4 and rows[0]["macro"] == "run.mac" and type(rows[0]["pid"]) is int
            and rows[0]["pid"] > 0 and rows[-1] == {"exit": 0}
            and len(modules) == 2 and {r["module"].lower(): digest(r["sha256"]) for r in modules}
            == {"core.dll": pins[5], "core3d.dll": pins[6]}, "unexpected native runtime")
    log = checked(path / "attributes.log").read_text(encoding="utf-8-sig").splitlines()
    macro = checked(path / "run.mac").read_text(encoding="utf-8-sig").splitlines()
    token = log[-1]
    require(re.fullmatch("PRIMITIVES-[0-9a-f]{32}", token) and token not in seen and log.count(token) == 1
            and macro[-3:] == ["$P " + token, "ALPHA LOG END", "FINISH"]
            and macro.count("SAVEWORK") == 1 and not any(re.search(r"PML-ERR|^\s*\(\d+,\d+\)", s) for s in log),
            "missing, repeated or failed TTY marker")
    expected = []
    for command in commands:
        expected.extend([command, "handle any", "  $P PML-ERR $!!error.text", "endhandle"])
    require(macro[0] == "ONERROR CONTINUE" and macro[2:-3] == expected,
            "native command sequence changed")
    require(macro[1].startswith('ALPHA LOG "') and
            macro[1].endswith(f'/{path.parent.name}/{path.name}/attributes.log" OVER'),
            "wrong TTY log destination")
    seen.add(token)
    return log


def load_sessions(path):
    history = read(path)
    rows = history["sessions"]
    require(history["newest"] == 1230 and [x["sesno"] for x in rows] == list(range(1230, 1219, -1)),
            "missing or advanced history")
    digest(history["sha256"])
    for current, prior in zip(rows, rows[1:]):
        require(current["previous_page"] == prior["page"] and current["reason"] != 15
                and prior["end_page"] < current["page"] <= current["end_page"], "invalid session chain")
    return {row["sesno"]: row for row in rows}


def audit(root, *, capture_dir=None):
    folder = checked(root / "primitives")
    capture = folder / "readback" if capture_dir is None else capture_dir
    rows = read(folder / "results.json")
    require([row["step"] for row in rows] == list(STEPS), "expected all five steps")
    inputs = read(folder / "inputs.json")
    require(len(inputs) == 8, "missing input identity")
    pins = [digest(row["Hash"]) for row in inputs]
    names = [Path(item["Path"].replace("\\", "/")).name.lower() for item in inputs]
    require(names[:3] == ["ams8000_0001", "e3d-write.exe", "e3d-descriptor.exe"]
            and names[4:] == ["des.exe", "core.dll", "core3d.dll", "parity_exempt.tsv"], "wrong inputs")
    sessions = {s: load_sessions(capture / f"{s}-sessions.json") for s in SIDES}
    origin = read(capture / "baseline.json")
    require(origin["session"] == 1220, "wrong baseline session")
    if (root / "baseline.json").exists():
        seed = read(root / "baseline.json")
        require(seed["session"] == 1220 and digest(seed["sha256"]) == digest(origin["sha256"]),
                "wrong seed backup")
    ids = read(folder / "create/commit.json")["changes"]["inserted"]
    require([x["op"] for x in ids] == list(range(9)) and len({x["refno"] for x in ids}) == 9
            and all(re.fullmatch(r"24384/[1-9]\d*", x["refno"]) for x in ids), "invalid minted references")
    creation = read(folder / "create/ops.json")["ops"]
    require(len(creation) == 9 and creation[0]["noun"] == "SUBE", "expected a group and eight solids")
    seen, operations, strict = set(), set(), []
    for step_no, row in enumerate(rows):
        step = row["step"]
        path = folder / step
        n = 1221 + 2 * step_no
        receipt = read(path / "commit.json")
        preview = read(path / "preview.json")
        op = receipt["operation_id"]
        require(re.fullmatch(r"equipment-[0-9a-f]+-\d+-\d+", op) and op not in operations,
                "invalid operation id")
        operations.add(op)
        require(receipt["status"] == "verified" and preview["status"] == "previewed"
                and row["objects"] == 8 and row["resumed"] == n + 1 and row["session"] == n
                and receipt["session"] == receipt["changes"]["written"] == n
                and preview["source"]["session"] == receipt["changes"]["previous"] == n - 1,
                "invalid operation or resume session")
        before = journal(path, receipt, preview)
        if step == "create":
            require(before == digest(origin["sha256"]), "wrong 1220 input")
        strict.append(check_diff(read(path / "diff.json"), row, sessions))
        check_runtime(root / "native" / ("primitives-" + step), pins, seen,
                      expected_commands(step, False, creation))
        instructions = read(path / "ops.json")["ops"]
        require(len(instructions) == (9 if step == "create" else 8), "unexpected operation count")
        for side in SIDES:
            log = check_runtime(root / side / ("primitives-resume-" + step), pins, seen,
                                expected_commands(step, True, creation))
            group = read(capture / f"{side}-{step}.json")
            require(group["selected_session_number"] == n + 1 and group["refno"]["display"] == ids[0]["refno"]
                    and group["noun_name"] == "SUBE" and field(group, "DESC") == "CHECK-" + step,
                    "native continuation was not saved")
            if step == "remove":
                require("Members unset" in log, "non-empty final group")
            else:
                require([s for s in log if s.startswith("Ref =")] == ["Ref =" + x["refno"] for x in ids[1:]],
                        "unexpected native member references")
                require([s for s in log if s.startswith("Type ")] == ["Type " + noun for noun in DIMENSIONS],
                        "unexpected native member types")
                positions = [f"Position E {i * 300}mm N 100mm U 100mm" if step == "position"
                             else "Position E 0mm N 0mm U 0mm" for i in range(1, 9)]
                require([s for s in log if s.startswith("Position ")] == positions,
                        "unexpected native member positions")
            for i, noun in enumerate(DIMENSIONS, 1):
                rid = ids[i]["refno"]
                prefix = f"{side}-{noun}"
                original = creation[i]
                require(original["noun"] == noun and original["name"] == "/PRIM-" + noun,
                        "wrong primitive declaration")
                if step != "create":
                    instruction = instructions[i-1]
                    require(instruction["refno"] == "/PRIM-" + noun
                            and instruction["op"] == ("delete" if step == "remove" else "set"),
                            "wrong primitive edit")
                if step == "remove":
                    reason = checked(path / (prefix + ".err")).read_text(encoding="utf-8-sig").strip()
                    require(reason == f"extract element: element not found: RefNo({rid})"
                            and not checked(path / (prefix + ".json")).read_bytes(), "ambiguous removal")
                    continue
                live = read(path / (prefix + ".json"))
                saved = read(folder / "history" / f"{side}-{step}-{noun}.json")
                check_shape(live, noun, rid, n, step, i)
                check_shape(saved, noun, rid, n, step, i)
                for key, value in original["attrs"].items():
                    name, _, changed = DIMENSIONS[noun]
                    expected = changed if key == name and step != "create" else float(value)
                    require(field(live, key) == expected, f"unexpected {noun} {key}")
                require(live["attributes"] == saved["attributes"], "historical attributes changed")
    require(len(list((folder / "history").glob("*.json"))) == 64, "unexpected historical files")
    return {"strict": sum(strict), "total": len(strict), "resumes": 10, "native_runs": len(seen),
            "historical": 64, "deleted": 16, "latest": 1230}


def collect(root, descriptor, schema):
    folder = checked(root / "primitives")
    dst = checked(folder / "readback")
    if os.name == "nt":
        drive = root.resolve().drive.upper()
        require(len(drive) == 2 and drive[0] in "DEFGHIJKLMNOPQRSTUVWXYZ" and drive[1] == ":",
                "use a non-system local directory")
    require(sha(descriptor) == digest(read(folder / "inputs.json")[2]["Hash"]), "descriptor changed")
    ids = read(folder / "create/commit.json")["changes"]["inserted"]
    src = read(folder / "create/preview.json")["source"]
    require(src["session"] == 1220, "unexpected origin")
    require(not dst.exists(), "readback already captured")
    for step in STEPS:
        item = folder / step
        receipt = read(item / "commit.json")
        op = receipt["operation_id"]
        require(re.fullmatch(r"equipment-[0-9a-f]+-\d+-\d+", op), "invalid operation id")
        require(sha(item / op / "backup.db") == read(item / "preview.json")["source"]["sha256"],
                "invalid backup file")
    with tempfile.TemporaryDirectory(dir=folder, prefix=".capture-") as scratch:
        staged = Path(scratch) / "readback"
        staged.mkdir()
        capture_sessions(root, descriptor, schema, ids, src, staged)
        audit(root, capture_dir=staged)
        staged.rename(dst)


def capture_sessions(root, descriptor, schema, ids, src, dst):
    write(dst / "baseline.json", {"sha256": digest(src["sha256"]), "session": 1220})
    for side in SIDES:
        db = checked(root / side / "AvevaMarineSample/ams000/ams8000_0001")
        before = sha(db)
        history = json.loads(subprocess.check_output([descriptor, "sessions", "--db", db], timeout=120))
        rows = [{key: x[key] for key in ("sesno", "page", "end_page", "previous_page")}
                | {"reason": x["tail"]["reason"]} for x in history["sessions"][:11]]
        report = dst / f"{side}-sessions.json"
        write(report, {"sha256": before, "newest": history["newest"], "sessions": rows})
        load_sessions(report)
        for i, step in enumerate(STEPS):
            obj = subprocess.check_output([descriptor, "extract", "--db", db, "--schema", schema,
                                           "--session", str(1222 + 2*i), "--refno", ids[0]["refno"]], timeout=120)
            write(dst / f"{side}-{step}.json", json.loads(obj))
        require(sha(db) == before, "database changed during readback")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--capture", type=Path, metavar="DESCRIPTOR")
    parser.add_argument("--schema", type=Path)
    args = parser.parse_args()
    try:
        if args.capture:
            if args.schema is None:
                parser.error("--capture requires --schema")
            collect(args.root, args.capture, args.schema)
        result = audit(args.root)
        print(json.dumps(result, indent=2))
        sys.exit(0 if result["strict"] == result["total"] else 1)
    except (OSError, ValueError, TypeError, KeyError, IndexError, AttributeError, subprocess.SubprocessError) as exc:
        parser.exit(2, f"UNJUDGED: {exc}\n")
