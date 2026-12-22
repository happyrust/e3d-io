"""Local X5 session 246 control. This never launches E3D or changes native expectations."""
import argparse
import json
import math
from pathlib import Path
import shutil
import subprocess
import sys

from copy_project_compressed import check_path
from test_equipment_move import manifest, safe_env, save, sha, space
from write_evidence import load, obj, require
from write_session_pages import check_row, descriptor, session


HERE = Path(__file__).resolve().parent
SCHEMA = HERE.parents[1] / "schema/e3d31"
BRANCH = "24383/101743"
ELBOW = "24383/101744"
DB = Path("AvevaMarineSample/ams000/ams7999_0001")
CATALOGUES = (7000, 6890, 5052, 5053, 7351, 5054)


def vector(x):
    require(type(x) is list and len(x) == 3 and all(
        type(v) in (int, float) and math.isfinite(v) for v in x), "invalid coordinates")
    return x


def measure(member, branch, tail, tail_direction):
    """Check P2 against TPOS/TDIR independently of the branch segment verdict."""
    for item, ref, noun in ((member, ELBOW, "ELBO"), (branch, BRANCH, "BRAN")):
        require(item["refno"] == ref and item["noun"] == noun and type(item["sesno"]) is int
                and item["sesno"] == 246 and item["rules"] == "confirmed", "wrong geometry source")
    points = member["p_points"]
    require(len(points) == 2 and all(type(v["number"]) is int for v in points)
            and [v["number"] for v in points] == [1, 2]
            and all(v["bore_mm"] == 65 for v in points), "wrong elbow ports")
    inlet, leave = points
    pos = vector(leave["position_mm"])
    axis = vector(leave["direction"])
    entry = vector(inlet["position_mm"])
    require(math.dist(entry, [10705, 9341.29, -4004.8]) < 1e-5
            and math.dist(vector(inlet["direction"]), [-1, 0, 0]) < 1e-9
            and math.dist(pos, [10800, 9436.29, -4004.8]) < 1e-5
            and math.dist(axis, [0, 1, 0]) < 1e-9, "unexpected X5 elbow ports")
    delta = [a - b for a, b in zip(vector(tail), pos)]
    direction = vector(tail_direction)
    require(abs(math.hypot(*direction) - 1) < 1e-9 and abs(math.hypot(*axis) - 1) < 1e-9,
            "non-unit port direction")
    along = sum(a*b for a, b in zip(delta, axis))
    lateral = math.hypot(*(a - along*b for a, b in zip(delta, axis)))
    facing = sum(a*b for a, b in zip(direction, axis))
    connected = along > 0 and lateral < 1e-5 and abs(facing + 1) < 1e-9
    expected_tail = [10800, 11541.29, -4004.8] if connected else [13000, 9341.29, -4004.8]
    require(math.dist(tail, expected_tail) < 1e-5
            and math.dist(direction, [0, -1, 0] if connected else [-1, 0, 0]) < 1e-9,
            "unexpected X5 tail")
    legs = branch["segments"]
    require(len(legs) == 2 and branch["needs_unconfirmed"] is None, "incomplete branch geometry")
    head, = [s for s in legs if s["entry"] == "head"]
    tube, = [s for s in legs if s["entry"] == "tube"]
    require(head["holds"] is True and head["refno"] == BRANCH and tube["refno"] == ELBOW
            and tube["holds"] is connected, "port and segment disagree")
    require(len(head["ends_mm"]) == len(tube["ends_mm"]) == 2
            and math.dist(vector(head["ends_mm"][0]), entry) < 1e-5
            and math.dist(vector(head["ends_mm"][1]), [10000, 9341.29, -4004.8]) < 1e-5,
            "wrong X5 inlet endpoints")
    require(math.dist(vector(tube["ends_mm"][0]), tail) < 1e-5
            and math.dist(vector(tube["ends_mm"][1]), pos) < 1e-5, "wrong tube endpoints")
    return dict(outlet_mm=pos, outlet_axis=axis, tail_mm=tail, tail_axis=direction,
                along_mm=along, lateral_mm=lateral, facing_dot=facing, connected=connected)


def check_index(report, n, connected):
    """The temporary elbow has a body entry and, only for a valid leave, a tube."""
    require(type(report.get("sesno")) is int and report["sesno"] == n
            and report.get("refno") == ELBOW, "wrong spatial session or object")
    expected = ([0, 1] if connected else [0]) if n == 246 else []
    entries = report["entries"]
    require(type(entries) is list and all(
        type(row) is list and len(row) == 11 and all(type(word) is int for word in row)
        and row[1:3] == [24383, 101744] for row in entries), "malformed elbow entries")
    keys = sorted(row[3] for row in entries)
    require(keys == expected, "unexpected elbow body or tube keys")
    return keys


def operations(aligned):
    elbow = dict(op="insert", owner=BRANCH, id="el", noun="ELBO", attrs={
        "DELDSG": "FALS", "NAME": "/V2-VERIFY-ELBO", "POSI": "true", "ORIL": "true",
        "SPRE": "=13245/838941", "LSTU": "=13245/838807", "ARRI": "1", "LEAV": "2",
        "POS": "10800 9341.29 -4004.8", "ORI": "0 0 0"})

    def change(**attrs):
        return dict(op="set", refno=BRANCH, attrs=attrs)

    insert, remove = [elbow], [dict(op="delete", refno=ELBOW)]
    if aligned:
        insert.insert(0, change(TPOS="10800 11541.29 -4004.8", TDIR="0 -1 0"))
        remove.append(change(TPOS="13000 9341.29 -4004.8", TDIR="-1 0 0"))
    return [[change(DESC="V2-EQUAL-INPUT")], [change(TPOS="13000 9341.29 -4004.8")],
            insert, remove, [change(DESC="V2-REOPENED")]]


def run(binary, source, output):
    safe_env()
    for path in (binary, source, output, SCHEMA):
        check_path(path)
    for path in (binary, source, HERE.parents[1]):
        require(not output.is_relative_to(path) and not path.is_relative_to(output),
                "overlapping input and output")
    require(not output.exists() and output.parent.is_dir(), "fresh output directory required")
    writer, reader = (binary / name for name in ("e3d-write.exe", "e3d-descriptor.exe"))
    fixture = HERE / "parity_cases/project/x5-v2/project.json"
    for path in (writer, reader, fixture, source / DB, (source / DB).parent):
        check_path(path)
    inputs = {p: sha(p) for p in (writer, reader, fixture)}
    original = source / DB
    files = manifest(original.parent)
    size = sum((original.parent / k).stat().st_size for k in files)
    space(output.parent, 2*size + 128*1024**2)
    output.mkdir()

    def command(name, args):
        cp = subprocess.run(list(map(str, args)), cwd=output, capture_output=True, timeout=600)
        (output / (name + ".stdout")).write_bytes(cp.stdout)
        (output / (name + ".stderr")).write_bytes(cp.stderr)
        require(cp.returncode == 0, f"{name} returned {cp.returncode}")

    def query(name, args):
        command(name, [reader, *args])
        return json.loads((output / (name + ".stdout")).read_bytes(), object_pairs_hook=obj)

    require(query("source", ["sessions", "--db", original])["newest"] == 242, "need AMS 7999 at 242")
    start = load(fixture)
    results = []
    for aligned in (False, True):
        name = "aligned" if aligned else "original"
        work = output / name
        db = work / DB
        shutil.copytree(original.parent, db.parent)
        require(manifest(db.parent) == files, "bad copy")
        cats = [s for n in CATALOGUES for s in ("--catalogue", db.parent / f"ams{n}_0001")]
        steps = []
        for n, actions in enumerate([start["ops"]["ops"], *operations(aligned)], 243):
            tag = f"{name}-{n}"
            path = work / f"ops-{n}.json"
            save(path, {"ops": actions})
            args = [writer, "project-apply", "--root", work, "--project", "AMS", "--mdb", "/ALL",
                    "--schema", SCHEMA, "--target", start["target"] if n == 243 else BRANCH, "--ops", path]
            before = sha(db)
            command(tag + "-preview", [*args, "--dry-run", "--report", work / f"preview-{n}.json"])
            require(sha(db) == before, "preview altered input")
            command(tag + "-save", [*args, "--report", work / f"commit-{n}.json"])
            history = query(tag + "-sessions", ["sessions", "--db", db])
            current, prior = history["sessions"][:2]
            data = db.read_bytes()
            check_row(current, session(data, descriptor(data, 7999), n))
            require(history["newest"] == n and current["previous_page"] == prior["page"]
                    and current["tail"]["base_sesno"] == n-1, "unexpected history")
            attrs = query(tag + "-branch", ["extract", "--db", db, "--session", n, "--refno", BRANCH,
                                            "--schema", SCHEMA])
            require(attrs["refno"]["display"] == BRANCH and attrs["noun_name"] == "BRAN"
                    and type(attrs["selected_session_number"]) is int
                    and attrs["selected_session_number"] == n, "wrong X5 branch extraction")
            values = obj((v["name"], v["value"]) for v in attrs["attributes"]
                         if v["name"] in ("NAME", "CACHID", "TPOS", "TDIR"))
            require(values["NAME"] == "/E3DIO-X5-V2-BRAN" and type(values["CACHID"]) is int,
                    "wrong branch or missing CACHID")
            step = dict(session=n, page=current["page"], previous_page=current["previous_page"],
                        cache=values["CACHID"], sha256=sha(db))
            if n == 246:
                def geometry(ref):
                    return query(tag + "-" + ref.split("/")[1], [
                        "branch-geometry", "--db", db, "--schema", SCHEMA, "--refno", ref, *cats])
                step["geometry"] = measure(geometry(ELBOW), geometry(BRANCH), values["TPOS"], values["TDIR"])
                require(step["geometry"]["connected"] is aligned, "unexpected leave geometry")
            if n >= 247:
                require(values["TPOS"] == [13000, 9341.29, -4004.8] and values["TDIR"] == [-1, 0, 0],
                        "tail not restored after removing elbow")
            steps.append(step)
        for step in steps:
            n = step["session"]
            if n >= 245:
                spatial = query(f"{name}-{n}-spatial", ["spamap", "--db", db, "--refno", ELBOW,
                                                       "--session", n])
                step["elbow_spamap_keys"] = check_index(spatial, n, aligned)
            hist = query(f"{name}-historical-{n}", ["extract", "--db", db, "--schema", SCHEMA,
                                                    "--refno", BRANCH, "--session", n])
            require(hist == load(output / f"{name}-{n}-branch.stdout"), "historical branch changed")
        require(sha(db) == steps[-1]["sha256"], "readback changed the database")
        results.append(dict(control=name, steps=steps))
    require(all([s["cache"] for s in row["steps"]] == [1, 1, 1, 2, 3, 3] for row in results),
            "unexpected local X5 cache sequence")
    require(files == manifest(original.parent) and all(sha(p) == v for p, v in inputs.items()), "input drift")
    report = dict(format="e3d-local-x5-geometry/1", native="NOT_RUN", writer=inputs[writer],
                  reader=inputs[reader], input=files[original.name], fixture=inputs[fixture], results=results)
    save(output / "observations.json", report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("bin", "source", "out"):
        parser.add_argument("--" + option, type=Path, required=True)
    args = parser.parse_args()
    try:
        print(json.dumps(run(args.bin, args.source, args.out), indent=2))
    except (ValueError, OSError, TypeError, KeyError, IndexError, OverflowError, subprocess.SubprocessError) as exc:
        parser.exit(2, f"UNJUDGED: {exc}\n")
