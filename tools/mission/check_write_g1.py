"""Generate and audit the two independent G1 native runs for the pinned AMS baseline.

Run from this checkout. No executable in a submitted bundle is ever launched.
The results concern native comparisons only, never overall release approval.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
from typing import NamedTuple
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "e3d"))
import write_candidate as candidate
from write_evidence import document_hash, load, require
from write_g1_policy import (
    ENVIRONMENTS, PREFLIGHT, change_bases, check_native_source, check_preflight, policy, verifier_hash, x5_inputs,
)


class Shared(NamedTuple):
    commit: str
    source: str
    inputs: str
    normalized_inputs: str
    writer: str
    reader: str
    schema: str
    exemptions: str


def freeze(folder, env, repo, writer, reader, schema, inputs, install, preflight=None):
    folder = candidate.local(folder)
    require(folder.parent.is_dir() and not folder.exists(), "choose a fresh bundle directory")
    inputs = candidate.local(inputs)
    input_hash = candidate.digest(inputs)
    meta = load(inputs)
    require(isinstance(meta, dict) and meta and "g1" not in meta, "expected original input manifest")
    change_bases(meta)
    from write_x5_seed import validate_inputs
    validate_inputs(meta)
    if "move_source_sha256" in meta:
        from write_evidence import SHA
        require(isinstance(meta["move_source_sha256"], str) and SHA.fullmatch(meta["move_source_sha256"])
                and meta["move_source_sha256"] == meta["move_source_sha256"].lower(), "invalid move source")
    des_path = candidate.local(install / "des.exe")
    des = candidate.digest(des_path)
    require(meta.get("runtime_des", des) == des, "unexpected des.exe")
    sources = dict(writer=writer, reader=reader, schema=schema, core=install / "core.dll",
                   core3d=install / "Core3D.dll", exemptions=candidate.RULES)
    identity = dict(environment=env, des=des, preflight=None,
                    verifier=verifier_hash(), inputs=input_hash)
    require(input_hash == candidate.digest(inputs), "input changed during freeze")
    files = None
    if preflight:
        check_native_source(meta)
        source = candidate.local(preflight)
        files = {n: candidate.local(source / n) for n in PREFLIGHT}
        identity["preflight"] = {n: {"file": "preflight/" + n, "sha256": candidate.digest(p)}
                                 for n, p in files.items()}
        check_preflight(files, {k: candidate.digest(p) for k, p in sources.items()}, des,
                        selected=(des_path.parent, candidate.local(reader), candidate.local(writer)))
    commit, source_hash = candidate.source_state(repo.resolve())
    with tempfile.TemporaryDirectory(dir=folder.parent) as temp:
        augmented = candidate.local(Path(temp) / "inputs.json")
        candidate.write_json(augmented, dict(meta, g1=identity))
        result = candidate.freeze(folder, dict(sources, inputs=augmented), policy(env), commit,
                                  source_hash, preflight=files)
    require(candidate.digest(des_path) == des and candidate.digest(inputs) == input_hash,
            "runtime or input changed during freeze")
    return result


def verify_one(folder, env, expected_id, captures, comparisons, operations):
    folder = candidate.local(folder)
    manifest = candidate.local(folder / "manifest.json")
    before = candidate.digest(manifest)
    result, checked = candidate.inspect_with_policy(folder, paired=(captures, comparisons, operations))
    require(result["candidate"] == expected_id, "wrong frozen candidate")
    require(checked and checked.g1["environment"] == env, "wrong environment or verifier")
    pins, token = checked.pins, checked.token
    require(candidate.digest(manifest) == before and candidate.inspect(folder) == result
            and candidate.digest(manifest) == before, "candidate changed during audit")
    shared = Shared(result["commit"], result["source_sha256"], checked.g1["inputs"], document_hash(checked.inputs),
                    *(pins[k] for k in ("writer", "reader", "schema", "exemptions")))
    result.update(preflight="PASS" if token else "BLOCKED", counts=dict(Counter(result["cases"].values())),
                  core=pins["core"], core3d=pins["core3d"])
    return result, shared, token, checked.project


def verify(primary, secondary, primary_id, secondary_id):
    require(primary_id != secondary_id, "duplicate environment candidate")
    captures, comparisons, operations = set(), set(), {}
    a, shared, token, project = verify_one(primary, "primary", primary_id, captures, comparisons, operations)
    b, other, second, data = verify_one(secondary, "secondary", secondary_id, captures, comparisons, operations)
    require(shared == other, "different source, program, schema, inputs or comparison rules")
    require(a["core"] != b["core"], "same core.dll in both G1 environments")
    if token and second:
        require(token != second and project == data, "reused preflight or different AMS inputs")
    states = {a["status"], b["status"], a["preflight"], b["preflight"]}
    status = "FAIL" if "FAIL" in states else ("PASS" if states == {"PASS"} else "BLOCKED")
    return {"format": "e3d-g1-native/1", "status": status, "primary": a, "secondary": b,
            "writer": shared.writer, "reader": shared.reader, "schema": shared.schema,
            "inputs": shared.inputs, "exemptions": shared.exemptions}


def collect_x5(folder, source, start, expected_id):
    from write_g1_x5 import collect

    folder, source = candidate.local(folder), candidate.local(source)
    with candidate.update_lock(folder):
        result, checked = candidate.inspect_with_policy(folder)
        require(checked and result["candidate"] == expected_id, "wrong frozen candidate")
        context = x5_inputs(folder, checked.g1, checked.pins)
        if start == "create":
            from write_g1_create import collect as collect_batch
            return collect_batch(folder, source, *context, variant=checked.inputs.get("x5_variant"))
        return collect(folder, source, start, *context, variant=checked.inputs.get("x5_variant"),
                       baseline=checked.inputs.get("x5_baseline"))


def collect_move(folder, source, archive, first_save_sha256, expected_id):
    from write_g1_move import collect

    folder, source, archive = map(candidate.local, (folder, source, archive))
    with candidate.update_lock(folder):
        result, checked = candidate.inspect_with_policy(folder)
        require(checked and result["candidate"] == expected_id, "wrong frozen candidate")
        return collect(folder, source, archive, first_save_sha256, checked)


def collect_route(folder, source, kind, end, expected_id):
    from write_g1_routes import collect

    folder, source = candidate.local(folder), candidate.local(source)
    with candidate.update_lock(folder):
        result, checked = candidate.inspect_with_policy(folder)
        require(checked and result["candidate"] == expected_id, "wrong frozen candidate")
        return collect(folder, source, kind, end, checked)


def collect_change(folder, source, scenario, mode, expected_id):
    from write_g1_changes import collect

    folder, source = candidate.local(folder), candidate.local(source)
    with candidate.update_lock(folder):
        result, checked = candidate.inspect_with_policy(folder)
        require(checked and result["candidate"] == expected_id, "wrong frozen candidate")
        return collect(folder, source, scenario, mode, checked)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    make = sub.add_parser("freeze")
    make.add_argument("--env", choices=ENVIRONMENTS, required=True)
    make.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[2])
    for key in ("folder", "writer", "reader", "schema", "inputs", "install", "preflight"):
        make.add_argument("--" + key, type=Path, required=key != "preflight")
    collect = sub.add_parser("collect-x5")
    collect.add_argument("--folder", type=Path, required=True)
    collect.add_argument("--source", type=Path, required=True)
    collect.add_argument("--start", choices=("baseline", "variant", "create"), required=True)
    collect.add_argument("--expected-id", required=True)
    move = sub.add_parser("collect-move")
    for key in ("folder", "source", "archive"):
        move.add_argument("--" + key, type=Path, required=True)
    move.add_argument("--first-save-sha256", required=True)
    move.add_argument("--expected-id", required=True)
    route = sub.add_parser("collect-route")
    for key in ("folder", "source"):
        route.add_argument("--" + key, type=Path, required=True)
    route.add_argument("--kind", choices=("reconnect", "reorient"), required=True)
    route.add_argument("--end", choices=("head", "tail", "head-offset", "tail-offset"), required=True)
    route.add_argument("--expected-id", required=True)
    change = sub.add_parser("collect-change")
    for key in ("folder", "source"):
        change.add_argument("--" + key, type=Path, required=True)
    from write_g1_policy import ACTIONS
    change.add_argument("--scenario", choices=ACTIONS, required=True)
    change.add_argument("--mode", choices=("copy", "isolated-in-place"), required=True)
    change.add_argument("--expected-id", required=True)
    identify = sub.add_parser("move-source")
    identify.add_argument("--source", type=Path, required=True)
    audit = sub.add_parser("verify")
    for key in ENVIRONMENTS:
        audit.add_argument("--" + key, type=Path, required=True)
        audit.add_argument("--" + key + "-id", required=True)
    args = vars(parser.parse_args())
    try:
        action = args.pop("action")
        if action == "move-source":
            from write_g1_move import source_identity
            source = candidate.local(args["source"])
            from write_g1_capture import regular
            files = []
            for path in source.rglob("*"):
                candidate.local(path)
                if path.is_file():
                    files.append({"Path": str(path), "Hash": candidate.digest(regular(path))})
            print(json.dumps({"move_source_sha256": source_identity(files), "files": len(files)}))
            return 0
        if action in ("collect-change", "collect-route"):
            collect = collect_change if action == "collect-change" else collect_route
            result = collect(**args)
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return int(bool(result["failed"]))
        if action == "collect-move":
            result = collect_move(**args)
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return int(result["strict"] != 8)
        if action == "collect-x5":
            result = collect_x5(**args)
            print(json.dumps(result, ensure_ascii=False, indent=2))
            if args["start"] == "create":
                return int(result["passed"] != 20)
            return int(any(not step["strict"] or not step["geometry"] for step in result["steps"]))
        result = freeze(**args) if action == "freeze" else verify(**args)
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0 if action == "freeze" else {"PASS": 0, "FAIL": 1, "BLOCKED": 2}[result["status"]]
    except (OSError, KeyError, ValueError, TypeError, AttributeError, RuntimeError, ImportError,
            subprocess.CalledProcessError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
