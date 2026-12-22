"""Bind the publication, native change, reopen and both database comparisons to one G1 operation."""
from pathlib import Path, PureWindowsPath
import re
import shutil
import tempfile

from write_change_publication import files, publication
from write_evidence import document_hash, load, require, strict_result, SHA
from write_g1_move import digest
from write_runtime_evidence import check_launch

MODES = ("copy", "isolated-in-place")
PARTS = {7997: "peer", 8000: "design"}
RUNS = ("native/change", "native/reopen", "writer/reopen")


def inventory(source):
    yield from files(source)
    yield "preflight-sha256.json"
    yield "design.json"
    yield "peer.json"
    for step in RUNS:
        for file in ("runtime.jsonl", "tty.pid", "run.mac", "attributes.log"):
            yield step + "/" + file
    for side in ("native", "writer"):
        yield side + "/reopen/check.log"


def snapshot(source, *, copy_to=None):
    hashes = {}
    for name in inventory(source):
        original = source / name
        hashes[name] = digest(original)
        if copy_to is not None:
            target = copy_to / name
            target.parent.mkdir(parents=True, exist_ok=True)
            with original.open("rb") as src, target.open("xb") as dst:
                shutil.copyfileobj(src, dst, 1024 * 1024)
    return hashes


def _error(line, *, check=False):
    if "PML-ERR" in line.upper() or re.match(r"^\s*\(\d+,\s*\d+\)", line):
        return True
    return check and bool(re.match(r"^\s*[A-Z]\s*\d+\b", line))


def _native(source, action, op, checked):
    seen = set()
    for name in RUNS:
        folder = source / name
        token = check_launch((folder / "runtime.jsonl").read_bytes(), (folder / "tty.pid").read_bytes(),
                             checked.pins["core"], checked.pins["core3d"], macro="run.mac")
        require(token not in seen, "reused change launch")
        seen.add(token)
        macro = (folder / "run.mac").read_text(encoding="utf-8-sig").splitlines()
        lines = (folder / "attributes.log").read_text(encoding="utf-8-sig").splitlines()
        marker = f"G1-CHANGE {action} {op} {name}"
        require(macro.count("$P " + marker) == 1 and lines.count(marker) == 1 and lines[-1] == marker
                and not any(_error(line) for line in lines), f"wrong change launch marker {name}")
        if name == "native/change":
            require(any(line.strip().upper() == "SAVEWORK" for line in macro[:macro.index("$P " + marker)]),
                    "missing native save")
        else:
            require(any(line.strip().upper() == "CHECK CE" for line in macro[:macro.index("$P " + marker)]),
                    "missing CHECK CE command")
    def reopen(side):
        folder = source / side / "reopen"
        checks = (folder / "check.log").read_text(encoding="utf-8-sig").splitlines()
        require(checks and checks[-1] == "CHECK-DONE" and checks.count("CHECK-DONE") == 1
                and "*--* NO DATA INCONSISTENCIES *--*" in checks and not any(_error(line, check=True) for line in checks),
                f"missing CHECK CE {side}")
        attrs = (folder / "attributes.log").read_text(encoding="utf-8-sig").splitlines()[:-1]
        require(any(line.strip() for line in attrs), f"empty change readback {side}")
        return attrs, checks
    require(reopen("native") == reopen("writer"), "change reopen differs")


def validate(source, action, mode, checked, *, expected=None):
    from write_g1_policy import change_bases
    bases = change_bases(checked.inputs)
    require(action in bases and mode in MODES, "missing frozen change bases or unknown mode")
    proof = checked.g1["preflight"]
    require(checked.token and proof, "missing change preflight")
    hashes = snapshot(source)
    identity = document_hash(hashes)
    require(expected is None or expected == identity, "change evidence digest mismatch")
    require(load(source / "preflight-sha256.json") == {k: v["sha256"] for k, v in proof.items()},
            "change preflight mismatch")
    try:
        op = publication(source, action, mode, bases[action])
        _native(source, action, op, checked)
    except (IndexError, StopIteration, OverflowError, UnicodeError) as exc:
        raise ValueError("malformed project change capture") from exc
    preview, receipt = (load(source / name) for name in ("preview.json", "commit.json"))
    writer = PureWindowsPath(receipt.get("output", preview["root"]).removeprefix("\\\\?\\"))
    require(writer.is_absolute() and ".." not in writer.parts, "invalid change destination")
    native = None
    rows = {}
    for db, role in PARTS.items():
        key = f"change/{checked.g1['environment']}/{action}/{mode}/{db}"
        names = {"comparison": f"{role}.json", "runtime_log": "native/change/runtime.jsonl",
                 "pid_file": "native/change/tty.pid"}
        pair = load(source / names["comparison"])
        base = bases[action][str(db)]
        require(type(pair["content"]["base_session"]) is int and pair["content"]["base_session"] == base,
                f"wrong change base session {key}")
        relative = PureWindowsPath(f"AvevaMarineSample/ams000/ams{db}_0001")
        left, right = (PureWindowsPath(pair[f].removeprefix("\\\\?\\")) for f in ("input_a", "input_b"))
        require(left.is_absolute() and ".." not in left.parts and left.parts[-3:] == relative.parts
                and right == writer / relative and left != right, f"wrong change database {key}")
        if native is None:
            native = left.parents[2]
        require(left == native / relative, "mixed native change projects")
        tables = ("CLAIM", "SPAMAP") if action == "move-multi" else ()
        require(strict_result(pair, base+1, key, tables), f"failed project change comparison {key}")
        rows[key] = dict(change_sha256=identity, operation_id=op, prior_session=base, dbno=db, session=base+1,
                         **{field: dict(file=f"changes/{action}/{mode}/{file}", sha256=hashes[file])
                            for field, file in names.items()})
    require(snapshot(source) == hashes, "change capture changed during audit")
    return dict(change_sha256=identity, operation_id=op, rows=rows)


def collect(folder, source, action, mode, checked):
    from write_g1_policy import ACTIONS
    require(action in ACTIONS and mode in MODES, "invalid change scenario")
    require(not folder.is_relative_to(source) and not source.is_relative_to(folder),
            "overlapping change source and candidate")
    target = folder / "changes" / action / mode
    require(target.resolve() == target and not target.exists() and not target.is_symlink(),
            "linked or existing change destination")
    with tempfile.TemporaryDirectory(dir=folder, prefix=".collect-change-") as tmp:
        dest = Path(tmp) / mode
        hashes = snapshot(source, copy_to=dest)
        result = validate(dest, action, mode, checked, expected=document_hash(hashes))
        require(snapshot(source) == hashes, "change source changed during collection")
        target.parent.mkdir(parents=True, exist_ok=True)
        dest.rename(target)
    return result


def check_step(folder, row, checked, cache):
    key = row["case"]
    _, _, action, mode, _ = key.split("/")
    require(isinstance(row.get("change_sha256"), str) and SHA.fullmatch(row["change_sha256"]),
            f"missing change originals {key}")
    if (action, mode) not in cache:
        cache[action, mode] = validate(folder / "changes" / action / mode, action, mode, checked,
                                       expected=row["change_sha256"])
    wanted = cache[action, mode]["rows"][key]
    require(all(row[field]["sha256"].lower() == value["sha256"] if isinstance(value, dict)
                else row[field] == value for field, value in wanted.items()), f"wrong change capture {key}")
