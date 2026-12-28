"""Pin a separate native X5 preparation before the scored creation batch."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import struct

from write_evidence import document_hash, load, require, RULES_SHA256
from write_session_pages import PAGE, check_row, descriptor, indexed_cache, session, word
from write_g1_create import audit, ROUNDS, TARGET


def regular(path):
    require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_nlink == 1,
            f"linked or missing seed file {path.name}")
    return path


def digest(path):
    with regular(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate_pin(pin):
    require(isinstance(pin, dict) and pin.get("format") in ("x5-native-seed/1", "x5-native-seed/2")
            and pin.get("branch") == TARGET and type(pin.get("session")) is int and pin["session"] == 243
            and type(pin.get("dbno")) is int and pin["dbno"] == 7999
            and type(pin.get("cache")) is int and 0 <= pin["cache"] < 2**32 and pin["cache"] != 1
            and type(pin.get("round")) is int and 1 <= pin["round"] <= 20
            and all(isinstance(pin.get(k), str) and re.fullmatch("[0-9a-f]{64}", pin[k])
                    for k in ("batch", "database", "project", "preflight", "core", "reader"))
            and isinstance(pin.get("token"), str) and re.fullmatch("[0-9a-f]{32}", pin["token"])
            and (pin["format"] == "x5-native-seed/1" or
                 (isinstance(pin.get("start_sha256"), str) and re.fullmatch("[0-9a-f]{64}", pin["start_sha256"]))),
            "invalid frozen X5 variant")
    if "preparation_tokens" in pin:
        tokens = pin["preparation_tokens"]
        require(isinstance(tokens, list) and len(tokens) == len(ROUNDS)
                and all(isinstance(t, str) and re.fullmatch("[0-9a-f]{32}", t) for t in tokens)
                and len(set(tokens)) == len(tokens) and tokens[pin["round"]-1] == pin["token"],
                "invalid X5 preparation tokens")


def project_identity(project):
    require(project.is_dir() and project.resolve(strict=True) == project, "invalid seed project")
    files = {}
    for path in project.rglob("*"):
        require(not path.is_symlink() and not getattr(path, "is_junction", lambda: False)(),
                "linked seed project entry")
        if path.is_file():
            name = path.relative_to(project).as_posix().lower()
            require(name not in files and not name.endswith(".e3dio-pending"), "duplicate or pending seed file")
            files[name] = digest(path)
    require({"ams000/ams7999_0001", "ams000/amssys", "ams000/amscom",
             "evarsavevamarinesample.bat"} <= files.keys(), "incomplete X5 seed project")
    return document_hash(files)


def snapshot(project, expected=1):
    """Observe the primary extent before any edit can extend the previous tail."""
    db = project / "ams000/ams7999_0001"
    pending = db.parent / ".ams7999_0001.e3dio-pending"
    require(not os.path.lexists(pending), "unresolved X5 publication")
    data = regular(db).read_bytes()
    head = session(data, descriptor(data, 7999), 243)
    prior = session(data, head["previous_page"], 242)
    base, reason = struct.unpack_from(">2I", data, head["page"] * PAGE + 0x7F0)
    cache = indexed_cache(data, head, prior)
    require(base == 242 and reason != 15, "invalid X5 starting session")
    require(type(expected) is int and cache == expected, "wrong X5 seed physical session or indexed cache")
    identity = hashlib.sha256(data).hexdigest()
    require(digest(db) == identity and not os.path.lexists(pending), "X5 source changed during inspection")
    return dict(format="x5-start/1", database=identity, cache=cache,
                head=head, base_sesno=base, reason=reason)


def check_start(record, *, variant=None):
    require(isinstance(record, dict) and set(record) ==
            {"format", "database", "cache", "head", "base_sesno", "reason"}
            and record.get("format") == "x5-start/1"
            and isinstance(record.get("database"), str)
            and re.fullmatch("[0-9a-f]{64}", record["database"])
            and type(record.get("cache")) is int and 0 <= record["cache"] < 2**32
            and type(record.get("base_sesno")) is int and record["base_sesno"] == 242
            and type(record.get("reason")) is int and 0 <= record["reason"] < 2**32
            and record["reason"] != 15, "invalid X5 starting receipt")
    head = record.get("head")
    require(isinstance(head, dict) and set(head) == {"sesno", "page", "previous_page", "end_page", "index_root"}
            and all(word(v) for v in head.values()) and head["sesno"] == 243
            and 1 < head["previous_page"] < head["page"] <= head["end_page"]
            and 1 < head["index_root"] < head["page"], "invalid X5 initial header")
    if variant is None:
        require(record["cache"] == 1, "wrong X5 baseline cache")
    else:
        require(record["cache"] == variant["cache"] and record["database"] == variant["database"]
                and document_hash(record) == variant.get("start_sha256"), "wrong frozen X5 initial header")


def compare_start(capture, variant):
    """Bind the two extracted 243 snapshots to the one pre-edit observation."""
    source = load(regular(capture / "source-243.json"))
    check_start(source, variant=variant)
    originals = []
    for side in ("native", "writer"):
        folder = capture / side / "243"
        copy = load(regular(folder / "source-243.json"))
        require(document_hash(copy) == document_hash(source), "different X5 source copies")
        row = load(regular(folder / "session.json"))
        check_row(row, source["head"])
        require(all(type(row["tail"][k]) is int and row["tail"][k] == source[k]
                    for k in ("base_sesno", "reason")), "wrong X5 initial session tail")
        branch = load(regular(folder / "BRAN.json"))
        desc = [f["value"] for f in branch["attributes"] if f["name"] == "DESC"]
        require(desc == [{"kind": "unset"}], "edited X5 starting description")
        record = load(regular(folder / "record.json"))
        require(record["description"] == desc[0] and type(record["cache"]) is int
                and record["cache"] == source["cache"], "wrong X5 initial record")
        originals.append(document_hash(branch))
    require(originals[0] == originals[1], "X5 starting extracts differ")
    return source


def check_frozen_start(source, baseline):
    require(baseline is not None, "missing frozen X5 baseline")
    check_start(baseline)
    require(document_hash(source) == document_hash(baseline), "wrong frozen X5 baseline")


def validate_inputs(inputs):
    """Old seed receipts can be checked offline but cannot approve a new continuation."""
    if "x5_baseline" in inputs:
        check_start(inputs["x5_baseline"])
    if "x5_variant" in inputs:
        pin = inputs["x5_variant"]
        validate_pin(pin)
        require(pin["format"] == "x5-native-seed/2", "recompute the X5 variant from its preparation")
        if "x5_baseline" in inputs:
            require(pin["database"] != inputs["x5_baseline"]["database"], "same X5 baseline and variant")


def verify_source(project, pin):
    validate_pin(pin)
    initial = snapshot(project, pin["cache"])
    require(initial["database"] == pin["database"] and project_identity(project) == pin["project"],
            "X5 variant source changed")
    if pin["format"] == "x5-native-seed/2":
        check_start(initial, variant=pin)


def prepare(source, preflight, *, baseline=False):
    from write_g1_policy import check_preflight, check_runtime, PREFLIGHT
    files = {n: regular(preflight / n) for n in PREFLIGHT}
    pins = {n: {"sha256": digest(p)} for n, p in files.items()}
    originals = load(files["inputs.json"])
    require(isinstance(originals, list) and len(originals) == 10, "invalid preparation inputs")
    hashes = {name: originals[i]["Hash"].lower()
              for name, i in (("core",1), ("core3d",2), ("reader",4), ("writer",5))}
    hashes["exemptions"] = RULES_SHA256
    check_preflight(files, hashes, originals[0]["Hash"].lower())
    batch, rounds = audit(source, pins, check_runtime, hashes, originals, preparation=True)
    selected = next(((int(n), row) for n, row in rounds.items() if row["passed"] is baseline), None)
    require(selected is not None, "no independent X5 baseline" if baseline
            else "no independent non-1 X5 variant available")
    number, row = selected
    native, writer = row["cache"]
    require((native == 1) is baseline and writer == 1, "first result is not the required X5 sample")
    group = "first-0" if baseline else "first-1"
    meta = load(source / f"round-{number}.json")
    location = source / "live" / Path(*meta["directory"].split("\\"))
    original = load(regular(location / "e3d-v2-branch.json"))
    require([f["status"]["kind"] for f in original["attributes"] if f["name"] == "CACHID"] ==
            ["decoded_explicit"], "missing explicit native variant")
    project = source / group / "e3d/AvevaMarineSample"
    initial = snapshot(project, native)
    receipt = source / group / "native-seed.json"
    archive = load(regular(receipt))
    require(type(archive.get("round")) is int and archive["round"] == number
            and archive["token"] == row["token"] and archive["database"] == initial["database"]
            and archive["project"] == project_identity(project), "unbound X5 variant original")
    require(all(digest(files[n]) == pins[n]["sha256"] for n in files)
            and (batch, rounds) == audit(source, pins, check_runtime, hashes, originals, preparation=True),
            "X5 preparation changed during inspection")
    require(initial == snapshot(project, native) and archive == load(regular(receipt)),
            "X5 original changed after preparation")
    if baseline:
        check_start(initial)
        return initial
    return dict(format="x5-native-seed/2", dbno=7999, branch=TARGET, session=243,
                start_sha256=document_hash(initial),
                round=number, token=row["token"], cache=native, preflight=document_hash(pins),
                preparation_tokens=[rounds[str(n)]["token"] for n in ROUNDS],
                batch=batch, database=archive["database"], project=archive["project"],
                core=hashes["core"], reader=hashes["reader"])


def main():
    from write_candidate import local
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    pin = actions.add_parser("prepare")
    pin.add_argument("--baseline", action="store_true", help="select the first matching preparation round")
    pin.add_argument("--source", type=Path, required=True)
    pin.add_argument("--preflight", type=Path, required=True)
    for task in ("capture", "check", "snapshot"):
        cmd = actions.add_parser(task)
        cmd.add_argument("--project", type=Path, required=True)
        if task != "capture":
            cmd.add_argument("--pin", type=Path, required=task == "check")
    args = parser.parse_args()
    try:
        if args.action == "prepare":
            item = prepare(local(args.source), local(args.preflight), baseline=args.baseline)
        elif args.action == "snapshot":
            pin = load(regular(local(args.pin))) if args.pin else None
            require(not args.pin or isinstance(pin, dict), "invalid X5 pin document")
            if pin is None or pin.get("format") == "x5-start/1":
                item = snapshot(local(args.project))
                if pin is not None:
                    check_frozen_start(item, pin)
            else:
                validate_inputs({"x5_variant": pin})
                item = snapshot(local(args.project), pin["cache"])
                check_start(item, variant=pin)
        elif args.action == "capture":
            project = local(args.project)
            item = dict(project=project_identity(project), database=digest(project / "ams000/ams7999_0001"))
        else:
            item = load(regular(local(args.pin)))
            verify_source(local(args.project), item)
        print(json.dumps(item, ensure_ascii=False, indent=2))
    except (OSError, TypeError, ValueError, KeyError, AttributeError, IndexError, OverflowError,
            RuntimeError, struct.error) as error:
        parser.exit(2, f"BLOCKED {error}\n")


if __name__ == "__main__":
    main()
