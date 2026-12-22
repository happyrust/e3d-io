"""G1 evidence rules shared by candidate recording, local inspection and paired audit."""
import hashlib
import json
from pathlib import Path, PureWindowsPath
import re
from typing import NamedTuple

from write_evidence import document_hash, input_pair, load, obj, pinned_file, require


ENVIRONMENTS = ("primary", "secondary")
DBS = (7997, 8000)
ACTIONS = ("disconnect-head", "disconnect-tail", "delete-branch", "delete-pipe", "move-multi")
PREFLIGHT = ("preflight.json", "inputs.json", "read.log", "runtime.jsonl", "runner.pid")


def file_hash(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verifier_hash():
    tools = Path(__file__).resolve().parents[1]
    paths = (tools / "mission/check_write_g1.py", Path(__file__).resolve(),
             *(tools / "e3d" / name for name in (
                 "write_candidate.py", "write_evidence.py", "write_g1_x5.py", "write_g1_create.py", "write_x5_seed.py",
                 "compare_edits.py", "verify_cache_steps.py", "compare_demo_pipe.py")))
    paths += tuple(tools / "e3d" / name for name in (
        "write_g1_move.py", "verify_equipment_move_evidence.py", "move_first_save.py",
        "write_history_pages.py", "write_session_pages.py", "verify_pipe_evidence.py",
        "compare_equipment.py", "compare_extended.py", "copy_project_compressed.py", "equipment_export.mac"))
    paths += tuple(tools / "e3d/parity_cases/project/x5-v2" / n for n in ("project.json", "e3d.pml", "dbs.txt"))
    return document_hash({p.name: file_hash(p) for p in paths})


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
    return {"g1_environment": env, "expected": list(cases), "required_tables": {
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
    require(all(isinstance(row.get(key), str) for row in rows[1:3] for key in ("module", "sha256")),
            "invalid loaded module record")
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


def change_bases(inputs):
    """A prepared change can have its own history. Pin it before collecting results."""
    if "change_bases" not in inputs:
        return {}
    bases = inputs["change_bases"]
    require(isinstance(bases, dict) and set(bases) == set(ACTIONS)
            and all(isinstance(pair, dict) and set(pair) == {str(db) for db in DBS}
                    and all(type(n) is int and 0 < n < 0xffffffff for n in pair.values())
                    for pair in bases.values()), "invalid frozen change bases")
    return bases


def x5_inputs(folder, g1, pins):
    preflight = g1["preflight"]
    require(preflight is not None, "X5 requires a read-only preflight")
    originals = load(pinned_file(folder, preflight["inputs.json"]))
    return preflight, check_runtime, pins, originals


def check_rows(folder, env, claims, checked, paired):
    expected = dict(scenarios(env))
    captures, comparisons, operations = paired if paired is not None else (set(), set(), {})
    bases = change_bases(checked.inputs)
    pins = checked.pins
    changes = {}
    launches = {}
    samples = {}
    batch = None
    create_mode = None
    move = None
    for row, comparison in claims:
        require(checked.token is not None, "business result without read-only preflight")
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
            require(bases and bases[key.split("/")[2]][str(dbno)] == prior,
                    f"missing or different frozen change bases {key}")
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
        actual = comparison["content"].get("base_session")
        require(type(actual) is int and actual == base, f"wrong base session {key}")
        paths = input_pair(comparison, key)
        require(all(PureWindowsPath(p).name.lower() == f"ams{dbno}_0001" for p in paths),
                f"wrong physical database {key}")
        canonical = [str(PureWindowsPath(p)).lower().removeprefix("\\\\?\\") for p in paths]
        sides = {(session, path) for path in canonical}
        fingerprint = document_hash(comparison)
        require(len(sides) == 2, f"identical inputs {key}")
        if key.startswith(f"x5/{env}/create/"):
            repeated = "x5_create_sha256" in row
            require(create_mode is None or create_mode == repeated, f"mixed X5 round sources {key}")
            create_mode = repeated
            if repeated:
                from write_g1_create import audit, verify_round
                if batch is None:
                    batch = audit(folder / "x5/create", *x5_inputs(folder, checked.g1, pins))
                # The V2 runner restores both working paths between rounds.
                token = verify_round(row, batch, captures)
                pin = checked.inputs.get("x5_variant")
                require(not pin or (pin["batch"] != batch[0] and pin["token"] != token),
                        "X5 preparation reused for scoring")
                sides = {(session, path, token) for path in canonical}
                fingerprint = (fingerprint, token)
            else:
                require(not any(len(path.parts) >= 5 and path.parts[-5] == "live"
                                for path in map(PureWindowsPath, canonical)),
                        f"missing X5 round evidence {key}")
        require(captures.isdisjoint(sides) and fingerprint not in comparisons, f"reused comparison {key}")
        captures.update(sides)
        comparisons.add(fingerprint)
        if key.startswith(f"move/{env}/"):
            from write_g1_move import check_step as check_move
            move = check_move(folder, row, checked, move)
        if key.startswith(f"x5/{env}/resume/"):
            from write_g1_x5 import check_step
            detail = check_step(folder, row, samples, *x5_inputs(folder, checked.g1, pins),
                                variant=checked.inputs.get("x5_variant"),
                                baseline=checked.inputs.get("x5_baseline"))
            if detail:
                checked.diagnostics[key] = detail


def check_scope(doc):
    env = doc["g1_environment"]
    require(env in ENVIRONMENTS and all(doc.get(k) == v for k, v in policy(env).items())
            and not doc.get("not_applicable"), "wrong G1 scope or table requirements")
    return env


class Checked(NamedTuple):
    inputs: dict
    g1: dict
    pins: dict
    token: str | None
    project: list | None
    diagnostics: dict
    originals: list


def check_manifest(folder, doc, claims, *, paired=None):
    """Apply the same G1 rules before recording a result and during later audits."""
    env = check_scope(doc)
    pins = {k: info["sha256"] for k, info in doc["pins"].items()}
    inputs = load(pinned_file(folder, doc["pins"]["inputs"]))
    from write_x5_seed import validate_inputs
    validate_inputs(inputs)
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
    originals = load(files["inputs.json"]) if token else []
    checked = Checked(inputs, g1, pins, token, project, {}, originals)
    check_rows(folder, env, claims, checked, paired)
    return checked
