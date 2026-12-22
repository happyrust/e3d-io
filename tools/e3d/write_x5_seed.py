"""Pin a separate native X5 preparation before the scored creation batch."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import struct

from write_evidence import document_hash, load, require, RULES_SHA256
from write_session_pages import PAGE, descriptor, indexed_cache, session
from write_g1_create import audit, TARGET


def regular(path):
    require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_nlink == 1,
            f"linked or missing seed file {path.name}")
    return path


def digest(path):
    with regular(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate_pin(pin):
    require(isinstance(pin, dict) and pin.get("format") == "x5-native-seed/1"
            and pin.get("branch") == TARGET and type(pin.get("session")) is int and pin["session"] == 243
            and type(pin.get("dbno")) is int and pin["dbno"] == 7999
            and type(pin.get("cache")) is int and 0 <= pin["cache"] < 2**32 and pin["cache"] != 1
            and type(pin.get("round")) is int and 1 <= pin["round"] <= 20
            and all(isinstance(pin.get(k), str) and re.fullmatch("[0-9a-f]{64}", pin[k])
                    for k in ("batch", "database", "project", "preflight", "core", "reader"))
            and re.fullmatch("[0-9a-f]{32}", pin["token"]), "invalid frozen X5 variant")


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


def check_raw(file, cache):
    data = regular(file).read_bytes()
    current = session(data, descriptor(data, 7999), 243)
    previous = session(data, current["previous_page"], 242)
    base, reason = struct.unpack_from(">2I", data, current["page"] * PAGE + 0x7F0)
    require(base == 242 and reason != 15 and indexed_cache(data, current, previous) == cache,
            "wrong X5 seed physical session or indexed cache")
    return hashlib.sha256(data).hexdigest()


def verify_source(project, pin):
    validate_pin(pin)
    db = project / "ams000/ams7999_0001"
    require(check_raw(db, pin["cache"]) == pin["database"] and project_identity(project) == pin["project"],
            "X5 variant source changed")


def prepare(source, preflight):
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
    failures = [(int(n), row) for n, row in rounds.items() if not row["passed"]]
    require(failures, "no independent non-1 X5 variant available")
    number, row = failures[0]
    native, writer = row["cache"]
    require(native != 1 and writer == 1, "first nonmatching sample is not a cache variant")
    meta = load(source / f"round-{number}.json")
    location = source / "live" / Path(*meta["directory"].split("\\"))
    original = load(regular(location / "e3d-v2-branch.json"))
    require([f["status"]["kind"] for f in original["attributes"] if f["name"] == "CACHID"] ==
            ["decoded_explicit"], "missing explicit native variant")
    project = source / "first-1/e3d/AvevaMarineSample"
    file = project / "ams000/ams7999_0001"
    archive = load(regular(source / "first-1/native-seed.json"))
    require(type(archive.get("round")) is int and archive["round"] == number
            and archive["token"] == row["token"] and archive["database"] == check_raw(file, native)
            and archive["project"] == project_identity(project), "unbound X5 variant original")
    require(all(digest(files[n]) == pins[n]["sha256"] for n in files)
            and (batch, rounds) == audit(source, pins, check_runtime, hashes, originals, preparation=True),
            "X5 preparation changed during inspection")
    return dict(format="x5-native-seed/1", dbno=7999, branch=TARGET, session=243,
                round=number, token=row["token"], cache=native, preflight=document_hash(pins),
                batch=batch, database=archive["database"], project=archive["project"],
                core=hashes["core"], reader=hashes["reader"])


def main():
    from write_candidate import local
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    pin = actions.add_parser("prepare")
    pin.add_argument("--source", type=Path, required=True)
    pin.add_argument("--preflight", type=Path, required=True)
    for task in ("capture", "check"):
        cmd = actions.add_parser(task)
        cmd.add_argument("--project", type=Path, required=True)
        if task == "check":
            cmd.add_argument("--pin", type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.action == "prepare":
            item = prepare(local(args.source), local(args.preflight))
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
