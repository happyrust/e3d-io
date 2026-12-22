"""Reopen a complete native offset or turn capture before scoring any of its rows."""
import shutil
import struct
import tempfile
from pathlib import Path, PureWindowsPath

import compare_reconnect
import compare_turn
from write_evidence import SHA, document_hash, load, require, strict_result
from write_g1_move import digest
from write_runtime_evidence import check_launch

HERE = Path(__file__).resolve().parent
ROUTES = {"reconnect": ("head-offset", "tail-offset"), "reorient": ("head", "tail")}
ROLES = {7997: ("peer", 523), 8000: ("design", 1214)}


def layout(kind, end):
    require(kind in ROUTES and end in ROUTES[kind], "unknown route capture")
    if kind == "reconnect":
        return [(None, 2, "native/change", "export")]
    return [(step, n, f"native/{step}-change", step)
            for n, step in enumerate(compare_turn.STEPS, 1)]


def inventory(kind, end):
    steps = layout(kind, end)
    yield "preflight-sha256.json"
    if kind == "reconnect":
        yield from compare_reconnect.files(end)
    else:
        yield from compare_turn.files()
    for _, _, change, export in steps:
        for launch in (change, "native/" + export, "writer/" + export):
            for name in ("runtime.jsonl", "tty.pid", "run.mac"):
                yield f"{launch}/{name}"


def snapshot(source, kind, end, *, copy_to=None):
    hashes = {}
    for name in inventory(kind, end):
        path = source / name
        hashes[name] = digest(path)
        if copy_to is not None:
            dest = copy_to / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            with path.open("rb") as inp, dest.open("xb") as out:
                shutil.copyfileobj(inp, out, 1024 * 1024)
    return hashes


def _macro(path, template, launch):
    actual = path.read_text(encoding="utf-8-sig").strip()
    # The launch directory is embedded by Invoke-DemoPipeMacro before execution.
    before, marker, after = template.strip().partition("@DIR@")
    require(marker and actual.startswith(before), f"wrong route macro {launch}")
    suffix = after.split("@DIR@", 1)[0].splitlines()[0]
    directory, sep, _ = actual[len(before):].partition(suffix)
    recorded = PureWindowsPath(directory)
    require(sep and recorded.is_absolute() and len(recorded.drive) == 2
            and recorded.drive[0].upper() in "DEFGHIJKLMNOPQRSTUVWXYZ" and ".." not in recorded.parts
            and recorded.parts[-2:] == PureWindowsPath(launch).parts
            and actual == template.strip().replace("@DIR@", directory),
            f"wrong route macro or output path {launch}")
    return recorded.parents[1]


def _offset_macros(end):
    file = "equipment_reconnect_head_offset.mac" if end == "head-offset" else "equipment_reconnect_offset.mac"
    change = (HERE / file).read_text(encoding="utf8")
    targets = compare_reconnect.route_data(end)[0]
    old, new = "=" + targets[2], "=" + targets[0 if end == "head-offset" else 1]
    export = (HERE / "equipment_export.mac").read_text(encoding="utf8").replace(old, new)
    export = export.replace("$P GEOMETRY-START",
                            f"$P ELEMENT {old}\n{old}\nQ REFNO\nQ OWNER\nQ ATT\n$P GEOMETRY-START")
    return change, export.replace("$P CHECK-DONE", f"{old}\nCHECK CE\n$P CHECK-DONE")


def _templates(source, kind, end):
    if kind == "reconnect":
        return {None: _offset_macros(end)}
    result = {}
    with tempfile.TemporaryDirectory(prefix="g1-turn-") as tmp:
        expected = Path(tmp)
        compare_turn.prepare(expected, end)
        for step in compare_turn.STEPS:
            require(load(source / step / "ops.json") == load(expected / step / "ops.json"),
                    f"wrong route input {step}")
            pair = []
            for name in ("change.mac", "export.mac"):
                text = (expected / step / name).read_text(encoding="ascii")
                require((source / step / name).read_text(encoding="ascii") == text,
                        f"wrong route template {step}/{name}")
                pair.append(text)
            result[step] = pair
    return result


def validate(source, kind, end, checked, *, expected=None):
    steps = layout(kind, end)
    proof = checked.g1["preflight"]
    require(proof and checked.token, "route requires a read-only preflight")
    hashes = snapshot(source, kind, end)
    identity = document_hash(hashes)
    require(expected is None or identity == expected, "route evidence digest mismatch")
    require(load(source / "preflight-sha256.json") == {k: v["sha256"] for k, v in proof.items()},
            "wrong route preflight")
    templates = _templates(source, kind, end)
    rows, launches = {}, set()
    root = None
    prefix = f"routes/{kind}/{end}/"
    for step, number, change, export in steps:
        change_macro, export_macro = templates[step]
        for name, template in ((change, change_macro), ("native/" + export, export_macro),
                               ("writer/" + export, export_macro)):
            launch = source / name
            token = check_launch((launch / "runtime.jsonl").read_bytes(), (launch / "tty.pid").read_bytes(),
                                 checked.pins["core"], checked.pins["core3d"], macro="run.mac")
            require(token not in launches, "reused route process")
            launches.add(token)
            path = _macro(launch / "run.mac", template, name)
            if root is None:
                root = path
            require(path == root, "mixed route launch roots")
        step_path = step + "/" if step else ""
        for db, (role, base) in ROLES.items():
            key = f"{kind}/{checked.g1['environment']}/{end}/{step_path}{db}"
            names = {"comparison": f"{step_path}{role}.json", "runtime_log": f"{change}/runtime.jsonl",
                     "pid_file": f"{change}/tty.pid"}
            pair = load(source / names["comparison"])
            require(type(pair["content"]["base_session"]) is int and pair["content"]["base_session"] == base,
                    f"wrong route base session {key}")
            for field, side in (("input_a", "native"), ("input_b", "writer")):
                require(PureWindowsPath(pair[field].removeprefix("\\\\?\\")) ==
                        root / side / "AvevaMarineSample/ams000" / f"ams{db}_0001",
                        f"wrong route database {key}")
            require(strict_result(pair, base + number, key), f"route comparison failed {key}")
            rows[key] = dict(route_sha256=identity, dbno=db, session=base + number,
                             **{field: dict(file=prefix + file, sha256=hashes[file]) for field, file in names.items()})
    try:
        if kind == "reconnect":
            compare_reconnect.check(source, end)
        else:
            compare_turn.check(source, end)
    except (IndexError, OverflowError, ZeroDivisionError, struct.error, StopIteration, AssertionError) as exc:
        raise ValueError("malformed route capture") from exc
    require(snapshot(source, kind, end) == hashes, "route evidence changed during inspection")
    return dict(route_sha256=identity, rows=rows, runs=len(launches))


def collect(folder, source, kind, end, checked):
    layout(kind, end)
    require(not folder.is_relative_to(source) and not source.is_relative_to(folder),
            "overlapping route source and candidate")
    target = folder / "routes" / kind / end
    for path in (target.parent.parent, target.parent):
        require(not path.is_symlink() and path.resolve() == path, "linked route destination")
    require(not target.exists() and not target.is_symlink(), "route capture already present")
    with tempfile.TemporaryDirectory(dir=folder, prefix=".collect-route-") as tmp:
        stage = Path(tmp) / end
        hashes = snapshot(source, kind, end, copy_to=stage)
        result = validate(stage, kind, end, checked, expected=document_hash(hashes))
        require(snapshot(source, kind, end) == hashes, "route source changed during collection")
        target.parent.mkdir(parents=True, exist_ok=True)
        stage.rename(target)
    return result


def check_step(folder, row, checked, cache):
    key = row["case"]
    kind, _, end, *_ = key.split("/")
    require(isinstance(row.get("route_sha256"), str) and SHA.fullmatch(row["route_sha256"]),
            f"missing route originals {key}")
    if (kind, end) not in cache:
        cache[kind, end] = validate(folder / "routes" / kind / end, kind, end, checked,
                                    expected=row["route_sha256"])
    expected = cache[kind, end]["rows"][key]
    require(all(row[field]["sha256"].lower() == value["sha256"] if isinstance(value, dict)
                else row[field] == value for field, value in expected.items()),
            f"wrong route capture or runtime {key}")
