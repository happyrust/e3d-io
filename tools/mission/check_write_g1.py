"""Generate and audit the two independent G1 native runs for the pinned AMS baseline.

Run from this checkout. No executable in a submitted bundle is ever launched.
The results concern native comparisons only, never overall release approval.
"""
import argparse
from collections import Counter
import json
from pathlib import Path, PureWindowsPath
from typing import NamedTuple
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "e3d"))
import write_candidate as candidate
from write_evidence import document_hash, input_pair, load, obj, pinned_file, require

ENVIRONMENTS = ("primary", "secondary")
DBS = (7997, 8000)
ACTIONS = ("disconnect-head", "disconnect-tail", "delete-branch", "delete-pipe", "move-multi")
PREFLIGHT = ("preflight.json", "inputs.json", "read.log", "runtime.jsonl", "runner.pid")


class Shared(NamedTuple):
    commit: str
    source: str
    inputs: str
    normalized_inputs: str
    writer: str
    reader: str
    schema: str
    exemptions: str


def verifier_hash():
    root = Path(__file__).resolve().parents[1]
    paths = (Path(__file__).resolve(), root / "e3d/write_candidate.py", root / "e3d/write_evidence.py")
    return document_hash({p.name: candidate.digest(p) for p in paths})


# The common history is the session before the two copies diverge, not
# necessarily the session immediately preceding the compared result.
class Scenario(NamedTuple):
    dbno: int
    session: int | None
    base: int | None


def scenarios(env):
    """Bind each comparison to its database, business session and common history."""
    require(env in ENVIRONMENTS, "unknown environment")
    for n in range(1, 21):
        yield f"x5/{env}/create/{n:02}", Scenario(7999, 243, 242)
    for start in ("baseline", "variant"):
        for session in range(244, 249):
            yield f"x5/{env}/resume/{start}/{session}", Scenario(7999, session, 243)
    initial = {7997: 523, 8000: 1214}
    for i, offset in enumerate((50, 100, 25, 0)):
        for db, common in initial.items():
            yield f"move/{env}/{offset}/{db}", Scenario(db, common + 2 + i, common)
    for end in ("head", "tail"):
        for db, common in initial.items():
            yield f"reconnect/{env}/{end}-offset/{db}", Scenario(db, common + 2, common)
        for i, step in enumerate(("create", "turn", "return")):
            for db, common in initial.items():
                yield f"reorient/{env}/{end}/{step}/{db}", Scenario(db, common + 1 + i, common)
    # Change fixtures may start after a fresh, separately recorded setup.
    for action in ACTIONS:
        for mode in ("copy", "isolated-in-place"):
            for db in DBS:
                yield f"change/{env}/{action}/{mode}/{db}", Scenario(db, None, None)


def policy(env):
    cases = dict(scenarios(env))
    require(len(cases) == 74, "incomplete G1 definition")
    return {"expected": list(cases), "required_tables": {
        key: ["CLAIM", "SPAMAP"] for key in cases
        if key.startswith("move/") or "/move-multi/" in key
    }}


def check_runtime(trace, pid_file, pins, *, preflight=False):
    """Audit the guarded launcher's four records. Never follow paths in the trace."""
    rows = [json.loads(line, object_pairs_hook=obj)
            for line in trace.read_text(encoding="utf-8-sig").splitlines()]
    require(len(rows) == 4 and all(type(row) is dict for row in rows)
            and type(rows[-1].get("exit")) is int and rows[-1] == {"exit": 0},
            "missing or failed runtime exit")
    name = rows[0].get("macro")
    require(isinstance(name, str) and (name == "read.mac" if preflight
            else name.lower() != "read.mac" and PureWindowsPath(name).name == name
            and name.lower().endswith(".mac")), "wrong runtime macro")
    pid = rows[0].get("pid")
    require(type(pid) is int and pid > 0 and pid_file.read_text(encoding="utf-8-sig").strip() == str(pid),
            "wrong runtime process id")
    modules = {row["module"].lower(): row["sha256"].lower() for row in rows[1:3]}
    require(modules == {"core.dll": pins["core"], "core3d.dll": pins["core3d"]},
            "missing or mismatched loaded module")
    return pid, name.lower()


def check_preflight(files, pins, des, *, selected=None):
    """Cross-check the output of test_x5_runtime.ps1 without following its recorded paths."""
    proof = load(files["preflight.json"])
    inputs = load(files["inputs.json"])
    lines = [s.strip() for s in files["read.log"].read_text(encoding="utf-8-sig").splitlines()]
    token = proof["token"]
    require(proof["ready"] is True and type(proof["session"]) is int and proof["session"] == 242
            and type(proof["runner_exit"]) is int and proof["runner_exit"] == 0
            and re.fullmatch("[0-9a-f]{32}", token), "invalid TTY preflight")
    begin, end = f"PARITY-BEGIN {token}", f"PARITY-END {token}"
    require([s for s in lines if re.match(r"PARITY-(BEGIN|END)\b", s)] == [begin, end],
            "invalid TTY markers")
    body = lines[lines.index(begin) + 1:lines.index(end)]
    refs = [s for s in body if re.match(r"(?i)Ref(?:\s|$)", s)]
    types = [s for s in body if re.match(r"(?i)Type(?:\s|$)", s)]
    require(len(refs) == len(types) == 1 and re.fullmatch(r"Ref\s+=24383/66458", refs[0])
            and re.fullmatch(r"(?i)Type\s+PIPE", types[0])
            and not any(re.search(r"(?i)PML-ERR|^\(\d+,\d+\)", s) for s in lines),
            "wrong TTY object or error")
    require(isinstance(inputs, list) and len(inputs) == 10, "incomplete TTY pins")
    paths = [PureWindowsPath(row["Path"]) for row in inputs]
    hashes = [row["Hash"].lower() for row in inputs]
    require(all(p.is_absolute() and ".." not in p.parts for p in paths)
            and len(set(paths)) == 10 and all(re.fullmatch("[0-9a-f]{64}", h) for h in hashes),
            "invalid TTY inputs")
    install = PureWindowsPath(proof["install"])
    project = paths[6].parent
    require(paths[:3] == [install / n for n in ("des.exe", "core.dll", "Core3D.dll")]
            and paths[4:6] == [paths[4].parent / n for n in ("e3d-descriptor.exe", "e3d-write.exe")]
            and paths[6].name.lower() == "evarsavevamarinesample.bat"
            and paths[7:] == [project / "ams000" / n for n in ("ams7999_0001", "amssys", "amscom")],
            "wrong TTY input paths")
    require(hashes[:3] == [des, pins["core"], pins["core3d"]]
            and hashes[4:6] == [pins["reader"], pins["writer"]]
            and [proof[k].lower() for k in ("core_sha256", "core3d_sha256")] == hashes[1:3],
            "TTY version mismatch")
    if selected is not None:
        require([install, *paths[4:6]] == [PureWindowsPath(p) for p in selected],
                "preflight differs from selected install or binaries")
    check_runtime(files["runtime.jsonl"], files["runner.pid"], pins, preflight=True)
    return token, hashes[6:]


def freeze(folder, env, repo, writer, reader, schema, inputs, install, preflight=None):
    folder = candidate.local(folder)
    require(folder.parent.is_dir() and not folder.exists(), "choose a fresh bundle directory")
    inputs = candidate.local(inputs)
    input_hash = candidate.digest(inputs)
    meta = load(inputs)
    require(isinstance(meta, dict) and meta and "g1" not in meta, "expected original input manifest")
    des_path = candidate.local(install / "des.exe")
    des = candidate.digest(des_path)
    require(meta.get("runtime_des", des) == des, "unexpected des.exe")
    sources = dict(writer=writer, reader=reader, schema=schema, core=install / "core.dll",
                   core3d=install / "Core3D.dll", exemptions=candidate.RULES)
    identity = dict(environment=env, des=des, preflight=None,
                    verifier=verifier_hash(), inputs=input_hash)
    require(input_hash == candidate.digest(inputs), "input changed during freeze")
    if preflight:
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
        result = candidate.freeze(folder, dict(sources, inputs=augmented), policy(env), commit, source_hash)
    if preflight:
        (folder / "preflight").mkdir()
        for name, path in files.items():
            with (folder / "preflight" / name).open("xb") as out:
                out.write(path.read_bytes())
            pinned_file(folder, identity["preflight"][name])
    require(candidate.digest(des_path) == des and candidate.digest(inputs) == input_hash,
            "runtime or input changed during freeze")
    return result


def verify_one(folder, env, expected_id, captures, comparisons, operations):
    folder = candidate.local(folder)
    manifest = candidate.local(folder / "manifest.json")
    before = candidate.digest(manifest)
    result = candidate.inspect(folder)
    doc = load(manifest)
    require(result["candidate"] == expected_id == candidate.identity(doc), "wrong frozen candidate")
    plan = policy(env)
    require(all(doc.get(k) == v for k, v in plan.items()) and not doc.get("not_applicable"),
            "wrong G1 scope or table requirements")
    pins = {k: info["sha256"] for k, info in doc["pins"].items()}
    inputs = load(pinned_file(folder, doc["pins"]["inputs"]))
    g1 = inputs.pop("g1")
    require(re.fullmatch("[0-9a-f]{64}", g1["inputs"]), "invalid input identity")
    require(g1["environment"] == env and g1["verifier"] == verifier_hash(),
            "wrong environment or verifier")
    require(re.fullmatch("[0-9a-f]{64}", g1["des"]) and inputs.get("runtime_des", g1["des"]) == g1["des"],
            "invalid des.exe pin")
    token = project = None
    if g1["preflight"] is not None:
        require(set(g1["preflight"]) == set(PREFLIGHT), "incomplete preflight")
        files = {n: pinned_file(folder, g1["preflight"][n]) for n in PREFLIGHT}
        token, project = check_preflight(files, pins, g1["des"])
    check_rows(folder, env, doc, token, captures, comparisons, operations, pins)
    require(candidate.digest(manifest) == before and candidate.inspect(folder) == result
            and candidate.digest(manifest) == before, "candidate changed during audit")
    shared = Shared(result["commit"], result["source_sha256"], g1["inputs"], document_hash(inputs),
                    *(pins[k] for k in ("writer", "reader", "schema", "exemptions")))
    result.update(preflight="PASS" if token else "BLOCKED", counts=dict(Counter(result["cases"].values())),
                  core=pins["core"], core3d=pins["core3d"])
    return result, shared, token, project


def check_rows(folder, env, doc, token, captures, comparisons, operations, pins):
    expected = dict(scenarios(env))
    changes = {}
    starts = {}
    launches = {}
    for item in doc["results"]:
        row = load(pinned_file(folder, item))
        if row["status"] != "PASS":
            continue
        require(token is not None, "business result without read-only preflight")
        key = row["case"]
        dbno, session, base = expected[key]
        require(type(row.get("dbno")) is int and row["dbno"] == dbno, f"wrong DBNO {key}")
        if session is None:
            group = key.rsplit("/", 1)[0]
            op = row["operation_id"]
            prior = row["prior_session"]
            require(isinstance(op, str) and op.strip() and type(prior) is int and prior > 0,
                    f"invalid change identity {key}")
            require(op == op.strip() and changes.setdefault(group, op) == op
                    and operations.setdefault(op, group) == group,
                    f"mixed or repeated change operation {key}")
            require(starts.setdefault((key.split("/")[2], dbno), prior) == prior,
                    f"different copy and in-place bases {key}")
            session = prior + 1
            base = prior
        require(row["session"] == session, f"wrong business session {key}")
        require("runtime_log" in row and "pid_file" in row, f"missing runtime evidence {key}")
        launch = check_runtime(pinned_file(folder, row["runtime_log"]),
                               pinned_file(folder, row["pid_file"]), pins)
        # A single native run can cover a DB pair or a branch continuation.
        # Each fresh creation requires its own process even at session 243.
        run = key if "/create/" in key and key.startswith("x5/") else key.rsplit("/", 1)[0]
        require(launches.setdefault(launch, run) == run, f"reused runtime trace {key}")
        comparison = load(pinned_file(folder, row["comparison"]))
        actual = comparison["content"].get("base_session")
        require(type(actual) is int and actual == base, f"wrong base session {key}")
        paths = input_pair(comparison, key)
        require(all(PureWindowsPath(p).name.lower() == f"ams{dbno}_0001" for p in paths),
                f"wrong physical database {key}")
        canonical = [str(PureWindowsPath(p)).lower().removeprefix("\\\\?\\") for p in paths]
        sides = {(session, path) for path in canonical}
        fingerprint = document_hash(comparison)
        require(len(sides) == 2, f"identical inputs {key}")
        require(captures.isdisjoint(sides) and fingerprint not in comparisons, f"reused comparison {key}")
        captures.update(sides)
        comparisons.add(fingerprint)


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    make = sub.add_parser("freeze")
    make.add_argument("--env", choices=ENVIRONMENTS, required=True)
    make.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[2])
    for key in ("folder", "writer", "reader", "schema", "inputs", "install", "preflight"):
        make.add_argument("--" + key, type=Path, required=key != "preflight")
    audit = sub.add_parser("verify")
    for key in ENVIRONMENTS:
        audit.add_argument("--" + key, type=Path, required=True)
        audit.add_argument("--" + key + "-id", required=True)
    args = vars(parser.parse_args())
    try:
        action = args.pop("action")
        result = freeze(**args) if action == "freeze" else verify(**args)
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0 if action == "freeze" else {"PASS": 0, "FAIL": 1, "BLOCKED": 2}[result["status"]]
    except (OSError, KeyError, ValueError, TypeError, AttributeError, RuntimeError,
            subprocess.CalledProcessError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
