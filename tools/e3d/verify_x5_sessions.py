"""Check session-by-session X5 observations offline. Requires no native runtime."""
import argparse
import hashlib
import json
import re
from pathlib import Path


def evidence_path(path):
    if any(p.is_symlink() or (hasattr(p, "is_junction") and p.is_junction()) for p in (path, *path.parents)):
        raise ValueError(f"linked evidence: {path.name}")
    return path


def read(path):
    return json.loads(evidence_path(path).read_text(encoding="utf-8-sig"))


def check(ok, message):
    if not ok:
        raise ValueError(message)


def audit(root):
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
    changes = []
    first = None
    for trial, row in enumerate(rows, 1):
        folder = root / f"trial-{trial}"
        evidence_path(folder)
        check(folder.is_dir() and not folder.is_symlink() and folder.resolve().parent == root.resolve(), "trial path")
        check(row == read(folder / "result.json") and type(row["trial"]) is int and row["trial"] == trial, "summary mismatch")
        token = row["token"]
        check(re.fullmatch("[0-9a-f]{32}", token) and token not in tokens, "bad trial identity")
        tokens.add(token)
        log = evidence_path(folder / "read.log").read_text(encoding="utf-8-sig")
        check(re.findall(r"^PARITY-(?:BEGIN|END).*$", log, re.M) ==
              [f"PARITY-BEGIN {token}", f"PARITY-END {token}"] and not re.search(r"^ *\(\d+,\d+\)|PML-ERR", log, re.M), "TTY markers")
        history = read(folder / "sessions.json")
        check(history["newest"] == 259 and len(row["steps"]) == 17, "session range")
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
        page_size = int.from_bytes(data[52:56], "big") * 4
        check(page_size == 2048, "unexpected page size")
        for n, step in enumerate(steps, 243):
            action = step["action"]
            if action == "pos":
                x = 25000 - x
            check(step["session"] == n and step["east_mm"] == x, "session or position mismatch")
            h = history["sessions"][259-n]
            prev = history["sessions"][260-n]
            check(h["sesno"] == n and prev["sesno"] == n-1 and h["previous_page"] == prev["page"]
                  and h["tail"]["base_sesno"] == n-1 and h["tail"]["reason"] != 15, "history mismatch")
            branch = read(folder / f"branch-{n}.json")
            check(branch["selected_session_number"] == n and branch["refno"]["display"] == "24383/101743"
                  and branch["noun_name"] == "BRAN" and branch["format_word_10"] & 0x3fff == 0, "branch identity")
            attrs = {}
            for field in branch["attributes"]:
                name = field["name"]
                if name in {"CACHID","NAME","DESC","TPOS","TDIR","HPOS","HSTU"}:
                    check(name not in attrs, "duplicate field")
                    attrs[name] = field
            cache = attrs["CACHID"]
            check(cache["status"]["kind"] == "decoded_explicit" and cache["storage_type_code"] == 3
                  and cache["hash"] == 0x03bf50d7 and cache["storage"]["storage_words"] == 1
                  and type(cache["value"]) is int and cache["value"] == step["cachid"], "cache shape or value")
            check(attrs["NAME"]["value"] == "/E3DIO-X5-V2-BRAN" and attrs["HSTU"]["value"]["display"] == "13245/838807"
                  and attrs["TPOS"]["value"] == [x,9341.29,-4004.8] and attrs["TDIR"]["value"] == [-1,0,0]
                  and attrs["HPOS"]["value"] == [10000,9341.29,-4004.8], "geometry")
            if n > 243:
                check(attrs["DESC"]["value"] == f"CACHE-STEP-{n}", "step not saved")
                markers.append(f"STEP {n} {action} {x}")
            start, end = prev["end_page"] * page_size, h["end_page"] * page_size
            signature = bytes.fromhex("03bf50d70c000001") + cache["value"].to_bytes(4, "big")
            check(0 < start < end <= len(data) and data[start:end].count(signature) == 1, "raw cache not unique in session")
        macro = evidence_path(folder / "run.mac").read_text(encoding="utf-8-sig").splitlines()
        check(macro[0]=="ONERROR CONTINUE" and re.fullmatch(r'ALPHA LOG "[^"]+/trial-' + str(trial) + r'/read[.]log" OVER', macro[1]) and macro[2]=="$P PARITY-BEGIN "+token and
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
    return {"trials":len(rows),"readbacks":len(rows)*17,"observations":changes}


if __name__ == "__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    try:
        print(json.dumps(audit(parser.parse_args().root), indent=2))
    except (OSError, ValueError, TypeError, KeyError, IndexError, OverflowError, AttributeError) as error:
        parser.exit(2, f"UNJUDGED: {error}\n")
