"""Check session-by-session X5 observations offline. Requires no native runtime."""
import argparse
import hashlib
import json
import re
import struct
from pathlib import Path

from write_evidence import load, document_hash, obj
from write_session_pages import PAGE, cache_in_session, descriptor


def evidence_path(path):
    if any(p.is_symlink() or (hasattr(p, "is_junction") and p.is_junction()) for p in (path, *path.parents)):
        raise ValueError(f"linked evidence: {path.name}")
    if path.is_file() and path.stat().st_nlink != 1:
        raise ValueError(f"hard-linked evidence: {path.name}")
    return path


def read(path):
    return load(evidence_path(path))


def check(ok, message):
    if not ok:
        raise ValueError(message)


def check_runtime(folder, row, pins):
    capture = evidence_path(folder / "runtime.jsonl").read_bytes()
    pid_data = evidence_path(folder / "runner.pid").read_bytes()
    check(hashlib.sha256(capture).hexdigest().upper() == row["runtime_sha256"]
          and hashlib.sha256(pid_data).hexdigest().upper() == row["pid_sha256"], "changed runtime evidence")
    lines = [json.loads(line, object_pairs_hook=obj) for line in capture.decode("utf-8-sig").splitlines()]
    check(len(lines) == 4 and all(type(line) is dict for line in lines)
          and lines[0]["macro"] == "run.mac" and type(lines[0]["pid"]) is int and lines[0]["pid"] > 0
          and pid_data.decode("utf-8-sig").strip() == str(lines[0]["pid"])
          and type(lines[-1].get("exit")) is int and lines[-1] == {"exit": 0}, "bad runtime identity")
    modules = {m["module"].lower(): m["sha256"].lower() for m in lines[1:3]}
    check(modules == {name: pins[name].lower() for name in ("core.dll", "core3d.dll")}, "wrong loaded modules")
    return lines[0]["pid"]


def audit(root, *, require_runtime=False):
    evidence_path(root)
    inputs = read(root / "inputs.json")
    check(isinstance(inputs, list) and all(isinstance(pin, dict) for pin in inputs), "invalid input manifest")
    pins = {Path(x["Path"].replace("\\", "/")).name.lower(): x["Hash"] for x in inputs}
    check(len(pins)==len(inputs), "duplicate input")
    for name in ("des.exe", "core.dll", "core3d.dll", "e3d-descriptor.exe", "ams7999_0001"):
        check(re.fullmatch("[0-9A-Fa-f]{64}", pins.get(name, "")), f"missing identity {name}")
    rows = read(root / "summary.json")
    check(isinstance(rows, list) and 1 <= len(rows) <= 40, "incomplete observations")
    check(len(list(root.glob("trial-*"))) == len(rows), "inconsistent trial count")
    tokens = set()
    has_runtime = require_runtime or any(
        "runtime_sha256" in row or "pid_sha256" in row
        or (root / f"trial-{i}" / "runtime.jsonl").exists()
        or (root / f"trial-{i}" / "runner.pid").exists() for i, row in enumerate(rows, 1))
    if has_runtime:
        check(len(inputs) == 9 and {"amssys", "amscom", "evarsavevamarinesample.bat"} <= pins.keys()
              and all(re.fullmatch("[0-9a-fA-F]{64}", value) for value in pins.values()), "incomplete runtime inputs")
    launches = set()
    changes = []
    first = None
    for trial, row in enumerate(rows, 1):
        folder = root / f"trial-{trial}"
        evidence_path(folder)
        check(folder.is_dir() and not folder.is_symlink() and folder.resolve().parent == root.resolve(), "trial path")
        check(document_hash(row) == document_hash(read(folder / "result.json")) and type(row["trial"]) is int and row["trial"] == trial, "summary mismatch")
        if has_runtime:
            identity = check_runtime(folder, row, pins)
            check(identity not in launches, "reused trial runtime")
            launches.add(identity)
        token = row["token"]
        check(re.fullmatch("[0-9a-f]{32}", token) and token not in tokens, "bad trial identity")
        tokens.add(token)
        log = evidence_path(folder / "read.log").read_text(encoding="utf-8-sig")
        check(re.findall(r"^PARITY-(?:BEGIN|END).*$", log, re.M) ==
              [f"PARITY-BEGIN {token}", f"PARITY-END {token}"] and not re.search(r"^ *\(\d+,\d+\)|PML-ERR", log, re.M), "TTY markers")
        history = read(folder / "sessions.json")
        check(type(history["newest"]) is int and history["newest"] == 259
              and history["db_num"] == 7999 and history["db_type"] == "DESI"
              and len(history["sessions"]) >= 18 and len(row["steps"]) == 17, "session range")
        steps = row["steps"]
        expected = ["base","desc","dir","pos","pos","dir","pos","pos","desc"] + ["pos"] * 8
        if steps[3]["action"] == "same":
            expected[3:5] = ["same","same"]
        check([s["action"] for s in steps] == expected, "unexpected operation sequence")
        key = (row["source_round"], steps[0]["cachid"], tuple(expected))
        check(type(key[0]) is int and key[0]>0, "invalid source round")
        if first is None:
            first = key
        check(first == key, "mixed trials")
        x = 12000
        markers = []
        raw_file = evidence_path(folder / "ams7999_0001")
        check(not raw_file.is_symlink() and raw_file.is_file(), "missing database")
        data = raw_file.read_bytes()
        check(hashlib.sha256(data).hexdigest().upper() == row["database_sha256"], "database digest")
        check(descriptor(data, 7999) == history["sessions"][0]["page"], "wrong database head")
        for n, step in enumerate(steps, 243):
            action = step["action"]
            if action == "pos":
                x = 25000 - x
            check(all(type(step[k]) is int for k in ("session", "east_mm", "cachid"))
                  and step["session"] == n and step["east_mm"] == x, "session or position mismatch")
            h = history["sessions"][259-n]
            prev = history["sessions"][260-n]
            check(h["sesno"] == n and prev["sesno"] == n-1 and h["previous_page"] == prev["page"]
                  and type(h["tail"]["base_sesno"]) is int and h["tail"]["base_sesno"] == n-1
                  and type(h["tail"]["reason"]) is int and h["tail"]["reason"] != 15, "history mismatch")
            branch = read(folder / f"branch-{n}.json")
            check(type(branch["selected_session_number"]) is int and branch["selected_session_number"] == n
                  and branch["refno"]["display"] == "24383/101743"
                  and branch["noun_name"] == "BRAN" and type(branch["format_word_10"]) is int
                  and branch["format_word_10"] & 0x3fff == 0, "branch identity")
            attrs = {}
            for field in branch["attributes"]:
                name = field["name"]
                if name in {"CACHID","NAME","DESC","TPOS","TDIR","HPOS","HSTU"}:
                    check(name not in attrs, "duplicate field")
                    attrs[name] = field
            cache = attrs["CACHID"]
            check(cache["status"]["kind"] == "decoded_explicit" and cache["storage_type_code"] == 3
                  and type(cache["storage_type_code"]) is int
                  and type(cache["hash"]) is int and cache["hash"] == 0x03bf50d7
                  and type(cache["storage"]["storage_words"]) is int and cache["storage"]["storage_words"] == 1
                  and type(cache["value"]) is int and cache["value"] == step["cachid"], "cache shape or value")
            check(attrs["NAME"]["value"] == "/E3DIO-X5-V2-BRAN" and attrs["HSTU"]["value"]["display"] == "13245/838807"
                  and attrs["TPOS"]["value"] == [x,9341.29,-4004.8] and attrs["TDIR"]["value"] == [-1,0,0]
                  and attrs["HPOS"]["value"] == [10000,9341.29,-4004.8], "geometry")
            if n > 243:
                check(attrs["DESC"]["value"] == f"CACHE-STEP-{n}", "step not saved")
                markers.append(f"STEP {n} {action} {x}")
            cache_in_session(data, h, prev, cache["value"])
            base, reason = struct.unpack_from(">2I", data, h["page"] * PAGE + 0x7F0)
            check((base, reason) == (h["tail"]["base_sesno"], h["tail"]["reason"]),
                  "session tail differs from raw page")
        macro = evidence_path(folder / "run.mac").read_text(encoding="utf-8-sig").splitlines()
        check(len(macro) >= 6 and macro[0]=="ONERROR CONTINUE" and re.fullmatch(r'ALPHA LOG "[^"]+/trial-' + str(trial) + r'/read[.]log" OVER', macro[1]) and macro[2]=="$P PARITY-BEGIN "+token and
              macro[-3:]==["$P PARITY-END "+token,"ALPHA LOG END","FINISH"], "wrong macro identity")
        body = []
        for step in steps[1:]:
            n, action, east = step["session"], step["action"], step["east_mm"]
            commands = ["/E3DIO-X5-V2-BRAN", f"DESC 'CACHE-STEP-{n}'"]
            if action in {"pos","same"}:
                commands.append(f"TPOS E {east} N 9341.29 D 4004.8")
            elif action == "dir":
                commands.append("TDIR W")
            for command in [*commands, "SAVEWORK"]:
                body.extend([command, "handle any", f"  $P PML-ERR {n} $!!error.text", "endhandle"])
            body.extend([f"$P STEP {n} {action} {east}", "Q DESC", "Q TPOS", "Q REFNO"])
        check(macro[3:-3] == body, "wrong macro body")
        check(re.findall(r"^STEP .*$", log, re.M) == markers, "wrong TTY step sequence")
        observed = [line.strip() for line in log.splitlines() if line.strip()]
        expected_log = [f"PARITY-BEGIN {token}", "BRANCH /E3DIO-X5-V2-BRAN"]
        for step in steps[1:]:
            n, action, east = step["session"], step["action"], step["east_mm"]
            expected_log.extend([f"STEP {n} {action} {east}", f"Description CACHE-STEP-{n}",
                                 f"Tposition E {east}mm N 9341mm D 4005mm", "Ref =24383/101743"])
        expected_log.append(f"PARITY-END {token}")
        check(observed == expected_log, "wrong native readback")
        changes.append({"trial":trial,"start":steps[0]["cachid"],"final":steps[-1]["cachid"],
                        "changed_sessions":[s["session"] for a,s in zip(steps,steps[1:]) if s["cachid"]!=a["cachid"]]})
    return {"trials":len(rows),"readbacks":len(rows)*17,"observations":changes,
            "runtime_evidence": "checked" if has_runtime else "legacy_unverified"}


if __name__ == "__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--require-runtime", action="store_true", help="require actual launch records on every trial")
    try:
        args = parser.parse_args()
        print(json.dumps(audit(args.root, require_runtime=args.require_runtime), indent=2))
    except (OSError, ValueError, TypeError, KeyError, IndexError, OverflowError, AttributeError) as error:
        parser.exit(2, f"UNJUDGED: {error}\n")
