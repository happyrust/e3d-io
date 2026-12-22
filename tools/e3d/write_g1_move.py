"""Bind eight G1 move results to one private, independently pinned capture."""
import hashlib
from pathlib import Path, PureWindowsPath
import re
import shutil
import struct
import tempfile

from move_first_save import PAIRS, relative
from verify_equipment_move_evidence import OFFSETS, IDS, HISTORY, SIDES, audit as audit_move
from write_evidence import document_hash, load, require, SHA


def regular(path):
    require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_nlink == 1,
            f"linked or missing move evidence {path.name}")
    return path


def digest(path):
    with regular(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def source_identity(rows):
    """Ignore the original drive prefix, retain every relative path including other subprojects."""
    require(isinstance(rows, list) and rows, "missing move project files")
    paths = [PureWindowsPath(row["Path"]) for row in rows]
    marker = PureWindowsPath(relative(7997))
    roots = [p.parents[2] for p in paths if p.is_absolute() and p.parts[-3:] == marker.parts]
    require(len(roots) == 1, "missing or duplicate move database")
    source, = roots
    hashes = {}
    for path, row in zip(paths, rows):
        require(path.is_absolute() and path.is_relative_to(source) and ".." not in path.parts
                and path != source and SHA.fullmatch(row["Hash"]), "invalid move source or digest")
        key = path.relative_to(source).as_posix().lower()
        require(key not in hashes, "duplicate move source")
        hashes[key] = row["Hash"].lower()
    require(all(relative(n).as_posix().lower() in hashes for n, _, _ in PAIRS),
            "missing move participant")
    return document_hash(hashes)


def inventory(reference, archive):
    """Construct names from constants and validated basenames only. Never open a report path."""
    for name in ("preflight-sha256.json", "inputs.json", "pins.json", "events.json",
                 "first-save-pin.json", "preview.json", "commit.json", "recovery.json"):
        yield name, reference / name
    plan = load(regular(reference / "preview.json"))
    op = plan["operation_id"]
    basename = PureWindowsPath(plan["plan"]).name
    require(re.fullmatch(r"equipment-[a-f0-9]+-\d+-\d+", op)
            and re.fullmatch(r"move-[0-9a-f]{64}\.json", basename), "invalid move operation")
    for file in (basename, "journal.jsonl"):
        name = f"state/{op}/{file}"
        yield name, reference / name
    for n, role, _ in PAIRS:
        for i in range(len(OFFSETS)):
            name = f"{role}-{i}.json"
            yield name, reference / name
    for side in SIDES:
        for i in range(len(OFFSETS)):
            for kind in ("move", "export"):
                if kind == "move" and not i and side == "writer":
                    continue
                files = ["run.mac", "tty.pid", "runtime.jsonl", "attributes.log"]
                if kind == "export":
                    files += ["pipe.rvm", "check.log", "states.json", "spatial.json"]
                    files += [f"{prefix}{ref}.json" for ref in IDS for prefix in ("", "map-")]
                    if i < len(OFFSETS) - 1:
                        files += [f"historical-{ref}.json" for ref in HISTORY]
                for file in files:
                    name = f"{side}/{kind}-{i}/{file}"
                    yield name, reference / name
    for name in ("capture.json", *(relative(n).as_posix() for n, _, _ in PAIRS)):
        yield "first-save/" + name, archive / name


def snapshot(reference, archive, *, copy_to=None):
    hashes = {}
    for name, path in inventory(reference, archive):
        hashes[name] = digest(path)
        if copy_to is not None:
            dest = copy_to / name
            dest.parent.mkdir(exist_ok=True, parents=True)
            with regular(path).open("rb") as src, dest.open("xb") as dst:
                shutil.copyfileobj(src, dst, length=1024 * 1024)
    return hashes


def validate(reference, archive, first, checked, *, expected=None):
    require(isinstance(first, str) and re.fullmatch("[0-9a-f]{64}", first),
            "independent first-save digest required")
    proof = checked.g1["preflight"]
    require(proof and checked.token and load(regular(reference / "preflight-sha256.json")) ==
            {k: v["sha256"] for k, v in proof.items()}, "wrong move preflight")
    require(digest(archive / "capture.json") == first and
            load(archive / "capture.json")["format"] == "ams-first-save/2",
            "missing or stale move first-save receipt")
    runtime = load(regular(reference / "pins.json"))
    require(isinstance(runtime, list) and len(runtime) == 8 and all(
        PureWindowsPath(runtime[i]["Path"]) == PureWindowsPath(checked.originals[j]["Path"])
        and runtime[i]["Hash"].lower() == checked.originals[j]["Hash"].lower()
        for i, j in enumerate((5, 4, 3, 0, 1, 2))) and
        runtime[6]["Hash"].lower() == checked.pins["exemptions"], "wrong move runtime or launcher")
    inputs = load(regular(reference / "inputs.json"))
    require(checked.inputs.get("move_source_sha256") == source_identity(inputs),
            "missing or different frozen move source")
    hashes = snapshot(reference, archive)
    identity = document_hash(hashes)
    require(expected is None or identity == expected, "move evidence digest mismatch")
    try:
        result = audit_move(reference, first_save_sha256=first, archive=archive)
    except (IndexError, OverflowError, struct.error) as error:
        raise ValueError("malformed move evidence") from error
    require(result["first_save_files"] and len(result["first_save_files"]) == 2
            and len(result["sessions"]) == 8 and result["runs"] == 15,
            "incomplete move audit")
    # The preview must refer to the entire prepared project, not only the two edited databases.
    plan = load(reference / "preview.json")
    dependencies = plan["dependencies"]["files"]
    require(all(not PureWindowsPath(name).drive and not PureWindowsPath(name).root
                and ".." not in PureWindowsPath(name).parts for name in dependencies),
            "invalid move dependency path")
    planned = [{"Path": str(PureWindowsPath("D:/project") / name), "Hash": val["sha256"]}
               for name, val in dependencies.items()]
    require(source_identity(planned) == checked.inputs["move_source_sha256"],
            "preview differs from frozen move source")
    require(snapshot(reference, archive) == hashes, "move evidence changed during inspection")
    links = {}
    for i, offset in enumerate(OFFSETS):
        for n, role, number in PAIRS:
            key = f"move/{checked.g1['environment']}/{offset}/{n}"
            names = {"comparison": f"{role}-{i}.json", "runtime_log": f"native/move-{i}/runtime.jsonl",
                     "pid_file": f"native/move-{i}/tty.pid"}
            links[key] = dict(move_sha256=identity, first_save_sha256=first, dbno=n, session=number+i,
                              **{field: dict(file="move/" + f, sha256=hashes[f]) for field, f in names.items()})
    return dict(move_sha256=identity, first_save_sha256=first, strict=result["strict"], rows=links,
                sessions=result["sessions"], previous_page_differences=result["previous_page_differences"],
                runs=result["runs"], history=result["history"], checks=result["checks"])


def collect(folder, source, archive, first, checked):
    target = folder / "move"
    require(not target.exists() and not target.is_symlink(), "move capture already present")
    require(not any(p.is_relative_to(folder) or folder.is_relative_to(p) for p in (source, archive)),
            "overlapping move source and candidate")
    require(checked.token and checked.g1["preflight"], "missing move preflight")
    require(checked.inputs.get("move_source_sha256"), "missing frozen move source")
    require(digest(archive / "capture.json") == first, "wrong independent first-save digest")
    size = sum(regular(path).stat().st_size for _, path in inventory(source, archive))
    require(shutil.disk_usage(folder).free > size + 128 * 2**20, "insufficient room for move evidence")
    with tempfile.TemporaryDirectory(dir=folder, prefix=".collect-move-") as tmp:
        stage = Path(tmp) / "move"
        hashes = snapshot(source, archive, copy_to=stage)
        # Validate an optional backup before dropping it from the portable subset.
        preview = load(regular(stage / "preview.json"))
        require(re.fullmatch(r"equipment-[a-f0-9]+-\d+-\d+", preview["operation_id"]), "invalid move operation")
        for n, _, _ in PAIRS:
            backup = source / "state" / preview["operation_id"] / f"backup-{n}.db"
            if backup.exists() or backup.is_symlink():
                deps = preview["dependencies"]["files"]
                expected, = [v["sha256"] for k, v in deps.items() if PureWindowsPath(k) == PureWindowsPath(relative(n))]
                require(digest(backup) == expected, "damaged move backup")
        result = validate(stage, stage / "first-save", first, checked, expected=document_hash(hashes))
        require(snapshot(source, archive) == hashes, "move source changed during collection")
        stage.rename(target)
    return result


def check_step(folder, row, checked, cached):
    key = row["case"]
    require("move_sha256" in row and "first_save_sha256" in row, f"missing move originals {key}")
    require(isinstance(row["move_sha256"], str) and SHA.fullmatch(row["move_sha256"]),
            f"invalid move evidence digest {key}")
    if cached is None:
        cached = validate(folder / "move", folder / "move/first-save", row["first_save_sha256"],
                          checked, expected=row["move_sha256"])
    expected = cached["rows"][key]
    require(all(row[k]["sha256"].lower() == v["sha256"] if isinstance(v, dict) else row[k] == v
                for k, v in expected.items()), f"wrong move round or runtime {key}")
    for diff in cached["previous_page_differences"]:
        if (diff["dbno"], diff["session"]) == (row["dbno"], row["session"]):
            checked.diagnostics[key] = {"PREVSP": [
                f"native {diff['native']}, writer {diff['writer']}, delta {diff['delta_pages']} pages"]}
    return cached
