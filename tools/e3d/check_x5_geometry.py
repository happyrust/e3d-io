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
from write_history_pages import check_geometry_history
from write_x5_geometry import (
    ALIGNED_TAIL, BRANCH, DIRECTION_TOL, ELBOW, HEAD, ORIGINAL_TAIL, POSITION_TOL,
    check_head, elbow_keys, measure_legs,
)


HERE = Path(__file__).resolve().parent
SCHEMA = HERE.parents[1] / "schema/e3d31"
DB = Path("AvevaMarineSample/ams000/ams7999_0001")
CATALOGUES = (7000, 6890, 5052, 5053, 7351, 5054)


def measure(member, branch, tail, tail_direction, *, head=HEAD, head_direction=(1, 0, 0)):
    attrs = dict(HPOS=head, HDIR=list(head_direction), TPOS=tail, TDIR=tail_direction)
    legs = measure_legs(attrs, member, branch, catalogue=True)
    require(math.dist(head, HEAD) < POSITION_TOL and math.dist(attrs["HDIR"], [1, 0, 0]) < DIRECTION_TOL
            and legs["head"].connected and legs["head"].holds, "wrong X5 inlet")
    tube = legs["tube"]
    connected = tube.connected
    require(tube.holds == connected, "port and segment disagree")
    expected_tail = ALIGNED_TAIL if connected else ORIGINAL_TAIL
    require(math.dist(tail, expected_tail) < POSITION_TOL
            and math.dist(tail_direction, [0, -1, 0] if connected else [-1, 0, 0]) < DIRECTION_TOL,
            "unexpected X5 tail")
    leave = member["p_points"][1]
    return dict(outlet_mm=leave["position_mm"], outlet_axis=leave["direction"], tail_mm=tail,
                tail_axis=tail_direction, along_mm=tube.along_mm, lateral_mm=tube.lateral_mm,
                facing_dot=tube.facing_dot, connected=connected)


def check_index(report, n, connected):
    keys = elbow_keys(report, n, aligned=connected)
    if n == 246:
        require((1 in keys) == connected, "unexpected elbow body or tube keys")
    return keys


def operations(aligned):
    from verify_cache_steps import writer_ops

    edits = [writer_ops(n, aligned) for n in range(244, 248)]
    edits.append([dict(op="set", refno=BRANCH, attrs=dict(DESC="V2-REOPENED"))])
    return edits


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
                         if v["name"] in ("NAME", "CACHID", "HPOS", "HDIR", "TPOS", "TDIR"))
            require(values["NAME"] == "/E3DIO-X5-V2-BRAN" and type(values["CACHID"]) is int,
                    "wrong branch or missing CACHID")
            step = dict(session=n, page=current["page"], previous_page=current["previous_page"],
                        cache=values["CACHID"], sha256=sha(db))
            if n == 246:
                def geometry(ref):
                    return query(tag + "-" + ref.split("/")[1], [
                        "branch-geometry", "--db", db, "--schema", SCHEMA, "--refno", ref, *cats])
                step["geometry"] = measure(geometry(ELBOW), geometry(BRANCH), values["TPOS"], values["TDIR"],
                                           head=values["HPOS"], head_direction=values["HDIR"])
                require(step["geometry"]["connected"] is aligned, "unexpected leave geometry")
            if n >= 247:
                require(values["TPOS"] == [13000, 9341.29, -4004.8] and values["TDIR"] == [-1, 0, 0],
                        "tail not restored after removing elbow")
            steps.append(step)
        spatial_reports, heads = {}, {}
        for step in steps:
            n = step["session"]
            head = query(f"{name}-{n}-head-spatial", ["spamap", "--db", db, "--refno", BRANCH,
                                                      "--session", n])
            check_head(head, n)
            heads[n] = head
            if n >= 245:
                spatial = query(f"{name}-{n}-spatial", ["spamap", "--db", db, "--refno", ELBOW,
                                                       "--session", n])
                step["elbow_spamap_keys"] = check_index(spatial, n, aligned)
                spatial_reports[n] = spatial
            hist = query(f"{name}-historical-{n}", ["extract", "--db", db, "--schema", SCHEMA,
                                                    "--refno", BRANCH, "--session", n])
            require(hist == load(output / f"{name}-{n}-branch.stdout"), "historical branch changed")
        check_geometry_history(data, history["sessions"], steps, spatial_reports, heads)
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
