"""Bind the publication, native change, reopen and both database comparisons to one G1 operation."""
from pathlib import PureWindowsPath
import re

from write_change_publication import files, checked_plan
from write_evidence import document_hash, load, require, strict_result, SHA
import write_g1_capture as capture
import write_change_facts as facts
import write_change_macro
import write_move_space
from write_runtime_evidence import check_launch

MODES = ("copy", "isolated-in-place")
PARTS = facts.PARTS
RUNS = ("native/change", "native/reopen", "writer/reopen")


def inventory(source):
    yield from files(source)
    yield from facts.files()
    yield from write_move_space.files(load(source / "preview.json"))
    yield "preflight-sha256.json"
    yield "design.json"
    yield "peer.json"
    for step in RUNS:
        for file in ("runtime.jsonl", "tty.pid", "run.mac", "attributes.log"):
            yield step + "/" + file
    for side in ("native", "writer"):
        yield side + "/reopen/check.log"


def originals(source):
    return ((name, source / name) for name in inventory(source))


def snapshot(source, *, copy_to=None):
    return capture.snapshot(originals(source), copy_to=copy_to)


def _error(line, *, check=False):
    if "PML-ERR" in line.upper() or re.match(r"^\s*\(\d+,\s*\d+\)", line):
        return True
    return check and bool(re.match(r"^\s*[A-Z]\s*\d+\b", line))


def _check_attributes(lines, source, name, replies):
    # Attribute equality alone could approve two logs from the same wrong object.
    rows = {}
    for role in PARTS.values():
        rows.update(load(source / name / (role + ".json"))["after"])
    starts = [i for i, line in enumerate(lines) if re.fullmatch(r"\s*Ref\s+=[0-9]+/[0-9]+\s*", line, re.I)]
    displays = {}
    for ref, start, stop in zip(replies, starts, starts[1:] + [len(lines)]):
        body = [line.strip() for line in lines[start+1:stop]]
        names = [line[5:].strip() for line in body if line.startswith("Name ")]
        if len(names) == 1 and names[0]:
            displays[ref] = names[0]
    require(len(set(displays.values())) == len(displays), "ambiguous TTY names")
    for ref, start, stop in zip(replies, starts, starts[1:] + [len(lines)]):
        body = [line.strip() for line in lines[start+1:stop]]
        record = rows[ref]["record"]
        require(record and body.count("Attributes") == 1 and body.count("Type " + record["type"]) == 1,
                f"wrong TTY type or attributes for {ref}")
        if record["name"]:
            require(body.count("Name " + record["name"]) == 1, f"wrong TTY name for {ref}")
        keys = {"BRAN": ("HREF", "TREF"), "NOZZ": ("CREF",), "TEE": ("CREF",)}
        for key in keys.get(record["type"], ()):
            expected = record["attrs"][key]
            values = [line.split(None, 1)[1] for line in body if line.lower().startswith(key.lower()+" ")]
            if expected is None:
                require(values in (["Nulref"], ["unset"]), f"wrong TTY {ref}.{key}")
            else:
                target = rows[expected]["record"]
                labels = {"=" + expected, target["name"], displays.get(expected)}
                require(len(values) == 1 and values[0] in labels,
                        f"wrong TTY {ref}.{key}")


def _native(source, action, op, checked, plan):
    if action == "move-multi":
        target = plan["equipment"]
        survivors = {target}
        for branch in plan["databases"][1]["branches"]:
            survivors.update([branch["branch"], branch["nozzle"]])
            if branch["opposite"] is not None:
                survivors.add(branch["opposite"])
    else:
        target = plan["target"]
        impact = plan["impact"]
        survivors = {edge["peer"] for edge in impact["connections"] if edge["peer"] not in impact["removed"]}
        survivors.add(impact["owner"] if impact["removed"] else target)
        if not impact["removed"]:
            original = load(source / "before/design.json")["before"][target]["record"]["attrs"]
            survivors.update(original[k] for k in ("HREF", "TREF") if original[k] is not None)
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
        commands = [line.strip().upper() for line in macro[:macro.index("$P " + marker)]]
        selected = {target} if name == "native/change" else survivors
        tail = [line.strip().upper() for line in macro[macro.index("$P " + marker)+1:] if line.strip()]
        require(tail in ([], ["FINISH"], ["ALPHA LOG END", "FINISH"]), "unexpected commands after marker")
        write_change_macro.check(commands, action, plan, selected, changing=name == "native/change")
        replies = [match[1] for line in lines if (match := re.fullmatch(r"\s*Ref\s+=([0-9]+/[0-9]+)\s*", line, re.I))]
        require(set(replies) == selected and len(replies) == len(selected),
                f"wrong change objects in {name}")
        refs = []
        for i, command in enumerate(commands):
            if command == "Q REFNO":
                require(i > 0 and commands[i-1].startswith("="), f"unbound query in {name}")
                refs.append(commands[i-1][1:])
                if name != "native/change":
                    require(commands[i+1:i+2] == ["Q ATT"], f"missing attributes for {refs[-1]}")
        require(refs == replies, f"wrong change query order in {name}")
        if name == "native/change":
            require(commands.count("SAVEWORK") == 1 and commands.index("=" + target) < commands.index("SAVEWORK")
                    and "Q REFNO" in commands[:commands.index("SAVEWORK")], "missing native save or target")
        else:
            require("CHECK CE" in commands and "SAVEWORK" not in commands,
                    "missing CHECK CE command or write during reopen")
            _check_attributes(lines, source, name, replies)
    def reopen(side):
        folder = source / side / "reopen"
        checks = (folder / "check.log").read_text(encoding="utf-8-sig").splitlines()
        require(checks and checks[-1] == "CHECK-DONE" and checks.count("CHECK-DONE") == 1
                and checks.count("*--* NO DATA INCONSISTENCIES *--*") == len(survivors)
                and not any(_error(line, check=True) for line in checks),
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
        plan = checked_plan(source, action, mode, bases[action])
        op = plan["operation_id"]
        _native(source, action, op, checked, plan)
    except (IndexError, StopIteration, OverflowError, UnicodeError) as exc:
        raise ValueError("malformed project change capture") from exc
    preview, receipt = (load(source / name) for name in ("preview.json", "commit.json"))
    writer = PureWindowsPath(receipt.get("output", preview["root"]).removeprefix("\\\\?\\"))
    require(writer.is_absolute() and ".." not in writer.parts, "invalid change destination")
    native = None
    rows = {}
    comparisons = {}
    for db, role in PARTS.items():
        key = f"change/{checked.g1['environment']}/{action}/{mode}/{db}"
        names = {"comparison": f"{role}.json", "runtime_log": "native/change/runtime.jsonl",
                 "pid_file": "native/change/tty.pid"}
        pair = load(source / names["comparison"])
        comparisons[db] = pair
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
    facts.verify(source, action, plan, receipt, comparisons)
    require(snapshot(source) == hashes, "change capture changed during audit")
    return dict(change_sha256=identity, operation_id=op, rows=rows)


def collect(folder, source, action, mode, checked):
    from write_g1_policy import ACTIONS
    require(action in ACTIONS and mode in MODES, "invalid change scenario")
    return capture.publish(
        folder, folder / "changes" / action / mode, (source,), lambda: originals(source),
        lambda stage, pin: validate(stage, action, mode, checked, expected=pin), kind="change")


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
