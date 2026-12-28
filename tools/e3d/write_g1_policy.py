"""G1 evidence rules shared by candidate recording, local inspection and paired audit."""
import hashlib
from pathlib import Path, PureWindowsPath
import re
from typing import NamedTuple

from write_evidence import SHA, document_hash, input_pair, load, pinned_file, require
from write_runtime_evidence import check_launch


ENVIRONMENTS = ("primary", "secondary")
DBS = (7997, 8000)
ACTIONS = ("disconnect-head", "disconnect-tail", "delete-branch", "delete-pipe", "move-multi")
PREFLIGHT = ("preflight.json", "inputs.json", "read.log", "runtime.jsonl", "runner.pid")


def file_hash(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verifier_hash():
    tools = Path(__file__).resolve().parents[1]
    paths = (tools / "mission/check_write_g1.py", tools / "mission/check_write_readiness.py",
             tools / "e3d/project_runtime.ps1", tools / "e3d/test_x5_runtime.ps1",
             tools / "e3d/project_parity.ps1", tools / "e3d/trace_x5_sessions.ps1",
             Path(__file__).resolve(),
             *(tools / "e3d" / name for name in (
                 "write_runtime_evidence.py", "x5_runtime.ps1",
                 "write_candidate.py", "write_evidence.py", "write_g1_x5.py", "write_g1_create.py", "write_x5_seed.py",
                 "compare_edits.py", "verify_cache_steps.py", "write_x5_geometry.py", "compare_demo_pipe.py")))
    paths += tuple(tools / "e3d" / name for name in (
        "write_g1_move.py", "verify_equipment_move_evidence.py", "move_first_save.py",
        "write_history_pages.py", "write_session_pages.py", "verify_pipe_evidence.py",
        "compare_equipment.py", "compare_extended.py", "copy_project_compressed.py", "equipment_export.mac"))
    paths += tuple(tools / "e3d/parity_cases/project/x5-v2" / n for n in ("project.json", "e3d.pml", "dbs.txt"))
    paths += tuple(tools / "e3d" / name for name in (
        "write_g1_changes.py", "write_change_publication.py", "write_g1_capture.py", "write_change_facts.py", "write_move_space.py", "write_change_macro.py",
        "write_g1_routes.py", "compare_turn.py", "compare_rotate.py", "compare_reconnect.py",
        "pipe_equipment.json", "equipment_reconnect_head_offset.mac", "equipment_reconnect_offset.mac",
        "reconnect_head_offset.json", "reconnect_equipment_offset.json",
        "rotate_export.mac", "demo_runtime.ps1", "verify_reconnect.ps1", "verify_turn.ps1"))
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


def check_runtime(trace, pid_file, pins, *, preflight=False, creation=False):
    require(not (preflight and creation), "ambiguous runtime scenario")
    macro = "read.mac" if preflight else "e3d.mac" if creation else "run.mac"
    return check_launch(trace.read_bytes(), pid_file.read_bytes(), pins["core"], pins["core3d"], macro=macro)


def check_native_source(inputs):
    """Local inventory may explain a blocked candidate, never support a native run."""
    scope = inputs.get("scope", "")
    kind = inputs.get("format", "")
    require(isinstance(scope, str) and scope.strip().upper() != "LOCAL_ONLY"
            and isinstance(kind, str) and not kind.strip().lower().startswith(
                ("e3d-local-", "e3d-io-local-", "local-only-", "e3d-g1-readiness/"))
            and inputs.get("native") != "NOT_RUN"
            and inputs.get("historical_acceptance") != "NOT_RUN"
            and inputs.get("historical_1198_acceptance") != "NOT_RUN",
            "local diagnostics cannot qualify a native preflight")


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
    require(hashes[3] not in hashes[:3] + hashes[4:], "launcher reused another TTY input")
    reviewed = proof.get("runner_sha256")
    require(isinstance(reviewed, str) and reviewed.lower() == hashes[3],
            "missing or changed launcher digest in preflight")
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
    move = None
    routes = {}
    change_captures = {}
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
        creation = key.startswith(f"x5/{env}/create/")
        actual = comparison["content"].get("base_session")
        require(type(actual) is int and actual == base, f"wrong base session {key}")
        paths = input_pair(comparison, key)
        require(all(PureWindowsPath(p).name.lower() == f"ams{dbno}_0001" for p in paths),
                f"wrong physical database {key}")
        canonical = [str(PureWindowsPath(p)).lower().removeprefix("\\\\?\\") for p in paths]
        sides = {(session, path) for path in canonical}
        fingerprint = document_hash(comparison)
        require(len(sides) == 2, f"identical inputs {key}")
        if creation:
            require(isinstance(row.get("x5_create_sha256"), str) and SHA.fullmatch(row["x5_create_sha256"]),
                    f"missing X5 round evidence {key}")
        launch = check_runtime(pinned_file(folder, row["runtime_log"]),
                               pinned_file(folder, row["pid_file"]), pins, creation=creation)
        # A single native run can cover a DB pair or a branch continuation.
        # Each fresh creation requires its own process even at session 243.
        run = key if creation else key.rsplit("/", 1)[0]
        require(launches.setdefault(launch, run) == run, f"reused runtime trace {key}")
        if creation:
            from write_g1_create import scored_batch, verify_round
            if batch is None:
                batch = scored_batch(folder / "x5/create", x5_inputs(folder, checked.g1, pins),
                                     checked.inputs.get("x5_variant"))
            token = verify_round(row, batch, captures)
            # Only the shared V2 runner restores both working paths between rounds.
            if token is not None:
                sides = {(session, path, token) for path in canonical}
                fingerprint = (fingerprint, token)
        require(captures.isdisjoint(sides) and fingerprint not in comparisons, f"reused comparison {key}")
        captures.update(sides)
        comparisons.add(fingerprint)
        if key.startswith("change/"):
            from write_g1_changes import check_step as check_change
            check_change(folder, row, checked, change_captures)
        if key.startswith(("reconnect/", "reorient/")):
            from write_g1_routes import check_step as check_route
            check_route(folder, row, checked, routes)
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
        check_native_source(inputs)
        require(set(g1["preflight"]) == set(PREFLIGHT), "incomplete preflight")
        files = {n: pinned_file(folder, g1["preflight"][n]) for n in PREFLIGHT}
        token, project = check_preflight(files, pins, g1["des"])
    originals = load(files["inputs.json"]) if token else []
    checked = Checked(inputs, g1, pins, token, project, {}, originals)
    check_rows(folder, env, claims, checked, paired)
    return checked
