"""Build or independently verify one detached AMS MDB. Never edit the source project."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import local, regular, digest
from pml_fixture import tree_files, input_hash
from write_evidence import require, load, obj

# Native launch executes the project scripts. Never use arbitrary evars from a supplied folder.
PROJECTS = {
    "AMS": ("AvevaMarineSample", "6c72d8eef6a03515b295eb3ae99eeb01030c6ac37b87526f4c7035f0d96b69e3"),
    "ACP": ("AvevaCatalogue", "804cd1bc7ac0f96a82b298d0400187c0f3b8b47f3bc3bf917f53c6d2f40a8972"),
    "APS": ("AvevaPlantSample", "27eb1aee66c01c6497851e6e80334ebe5b734367bb8d556534ec40f292edb1cb"),
    "SCB": ("SCB", "eb51af2eb9671c3dc0ca0b54573d8694b60cefd2b94a968f65e2a145e60ed242"),
    "ZDJ": ("ZDJ", "c8f2b4495aff720e58e123160f873e1e2beb15994a7f328b8ab129a5a5531438"),
}
KINDS = {1: "DESI", 2: "CATA", 4: "PROP", 7: "PADD", 8: "DICT"}
SYS = "AvevaMarineSample/ams000/amssys"
EMPTY = "AvevaMarineSample/ams000/ams7998_0001"
NAME = "/E3DIO"
BINARIES = ("e3d-mdb.exe", "e3d-descriptor.exe", "e3d-write.exe")
FORMAT = "ams-rebuilt-mdb/1"


def run(tool, *args):
    proc = subprocess.run(
        [str(tool), *map(str, args)], cwd=tempfile.gettempdir(), timeout=1800, capture_output=True
    )
    require(
        proc.returncode == 0,
        f"{Path(tool).name} {args[0]}: {proc.returncode} "
        + (proc.stderr or proc.stdout)[:500].decode("utf8", "replace"),
    )
    return proc.stdout


def query(tool, *args):
    return json.loads(run(tool, *args), object_pairs_hook=obj)


def members(binding):
    header = binding["declaration"]
    rows = binding["databases"]
    require(
        binding["project"] == "AMS"
        and header["complete"]
        and not header["problems"]
        and header["named_matches"] == 1
        and not header["dbset_entries"]
        and header["undecoded"] == 0
        and header["curd_entries"] == header["decoded"] == len(rows) == binding["bound"] == 71
        and binding["unbound"] == 0
        and not binding["problems"]
        and not binding["header_mismatches"]
        and not binding["resolver"]["problems"]
        and binding["resolver"]["pins"] == len(rows)
        and binding["design_databases"] == 29
        and isinstance(binding["sites"], list)
        and len(binding["sites"]) == 39,
        "incomplete or different AMS /ALL declaration",
    )
    require(len({x["dbno"] for x in rows}) == len(rows), "duplicate DB number")
    result = []
    for r in rows:
        require(
            r["styp"] in KINDS
            and r["project"] in PROJECTS
            and type(r["dbno"]) is int
            and r["dbno"] == r["header_dbno"]
            and r["path"],
            "unbound or mismatched DB",
        )
        result.append(
            {k: r[k] for k in ("dbno", "file_number", "project", "name", "styp", "declared_project")}
        )
    return result


def binding(args, base, name):
    b = query(args.mdb, "bind", "--root", base, "--project", "AMS", "--schema", args.schema, name)
    require(
        b["declaration"]["mdb"] == name and Path(b["project_dir"]) == base / PROJECTS["AMS"][0],
        "wrong declaration origin",
    )
    members(b)
    for row in b["databases"]:
        p = local(Path(row["path"]))
        code = row["project"]
        require(
            p.parent == base / PROJECTS[code][0] / (code + "000")
            and p.is_file()
            and re.fullmatch(code + r"0*" + str(row["file_number"]) + r"(?:_0001)?", p.name, re.I),
            "member outside declared project",
        )
    return b


def inventory(args):
    b = binding(args, args.source, "/ALL")
    fixed = {}
    for code, (project, pin) in PROJECTS.items():
        evars = Path(project) / ("evars" + project + ".bat")
        require(input_hash(args.source / evars) == pin, "unverified evars " + project)
        fixed[evars.as_posix()] = pin
        for suffix in ("sys", "com", "mis"):
            p = Path(project) / (code.lower() + "000") / (code.lower() + suffix)
            fixed[p.as_posix()] = input_hash(args.source / p)
    rows = members(b)
    for r, source in zip(rows, b["databases"], strict=True):
        r.update(file=Path(source["path"]).relative_to(args.source).as_posix())
    fields = query(
        args.reader,
        "extract",
        "--db",
        args.source / SYS,
        "--schema",
        args.schema,
        "--template-type",
        "SYST",
        "--refno",
        b["declaration"]["root"],
    )
    attrs = obj((v["name"], v["value"]) for v in fields["attributes"] if v["name"] in ("CURD", "DBLS"))
    curd = [v["display"] for v in attrs["CURD"]]
    dbls = [v["display"] for v in attrs["DBLS"]]
    require(
        len(curd) == len(set(curd)) == 71 and len(dbls) == len(set(dbls)) == 72 and set(curd) < set(dbls),
        "unexpected registered/current membership",
    )
    (extra,) = set(dbls) - set(curd)
    hidden = query(
        args.reader,
        "extract",
        "--db",
        args.source / SYS,
        "--schema",
        args.schema,
        "--template-type",
        "SYST",
        "--refno",
        extra,
    )
    h = obj(
        (v["name"], v["value"])
        for v in hidden["attributes"]
        if v["name"] in ("DBNO", "NAME", "STYP", "PROJ", "FINO")
    )
    require(
        hidden["noun_name"] == "DB"
        and h["DBNO"] == 1
        and h["STYP"]["raw"] == 1
        and not h["PROJ"]
        and h["NAME"] == "*MASTER/AMS_DESI01"
        and h.get("FINO") in (None, 0, 1),
        "unrecognized deferred DB",
    )
    rows.append(
        dict(
            dbno=1,
            file_number=1,
            project="AMS",
            name=h["NAME"],
            styp=1,
            declared_project=None,
            file="AvevaMarineSample/ams000/ams0001_0001",
        )
    )
    require(
        len({r["file"].lower() for r in rows}) == len({r["dbno"] for r in rows}) == 72,
        "duplicate participant",
    )
    for r in rows:
        path = args.source / r["file"]
        r.update(source_sha256=input_hash(path), source_bytes=path.stat().st_size)
    return dict(current=curd, registered=dbls, sites=b["sites"], members=rows, support=fixed)


def copy_one(source, dest, expected):
    local(dest.parent)
    with local(source).open("rb") as src, dest.open("xb") as dst:
        shutil.copyfileobj(src, dst, 1024 * 1024)
    require(digest(dest) == expected, "support file changed")


def facts(args, src, dest, member, write):
    mode = "rebuild" if write else "verify-rebuild"
    rep = query(args.mdb, mode, "--source", src, "--out", dest)
    require(
        rep["verified"] is True
        and rep["dbno"] == member["dbno"]
        and rep["kind"] == KINDS[member["styp"]]
        and rep["output_session"] == 2
        and rep["inventory"]["records"] > 0
        and rep["history_preserved"] is False,
        "inconsistent snapshot result",
    )
    result = dict(rep, output_sha256=digest(dest), output_bytes=dest.stat().st_size)
    require(result["output_sha256"] != member["source_sha256"] and not src.samefile(dest), "source reused")
    if rep["kind"] == "DESI":
        check = query(
            args.reader, "compare-db", src, dest, "--schema", args.schema, "--include-spatial", "--limit", 3
        )
        require(
            check["pass"] is True
            and check["total_diffs"] == 0
            and check["elements_a"] == check["elements_b"]
            and check["reverse_edges_a"] == check["reverse_edges_b"]
            and check["spatial_entries_a"] == check["spatial_entries_b"] == rep["inventory"]["spatial"]
            and check["unreachable_a"] == check["unreachable_b"]
            and check["session_a"] == rep["source_session"]
            and check["session_b"] == 2,
            "DESI model drift",
        )
        result["comparison"] = {k: v for k, v in check.items() if k not in ("db_a", "db_b")}
    return result


def bind_result(args, out, base):
    new = binding(args, out, NAME)
    old = binding(args, out, "/ALL")
    expected = [
        {k: v for k, v in row.items() if k not in ("file", "source_bytes", "source_sha256")}
        for row in base["members"][:-1]
    ]
    require(
        members(old) == members(new) == expected
        and new["sites"] == old["sites"] == base["sites"]
        and new["declaration"]["root"] != old["declaration"]["root"],
        "wrong ordered MDB binding",
    )
    for source, row in zip(base["members"], new["databases"]):
        require(regular(out / source["file"]) == Path(row["path"]), "unexpected bound file")
    doc = query(
        args.reader,
        "extract",
        "--db",
        out / SYS,
        "--schema",
        args.schema,
        "--template-type",
        "SYST",
        "--refno",
        new["declaration"]["root"],
    )
    attrs = obj((v["name"], v["value"]) for v in doc["attributes"] if v["name"] in ("CURD", "DBLS", "NAME"))
    require(
        attrs["NAME"] == NAME
        and [v["display"] for v in attrs["CURD"]] == base["current"]
        and [v["display"] for v in attrs["DBLS"]] == base["registered"],
        "written membership differs",
    )
    return dict(
        name=NAME,
        refno=new["declaration"]["root"],
        sys_session=new["declaration"]["sys_sesno"],
        current=len(expected),
        registered=len(base["registered"]),
        sites=len(new["sites"]),
        sys_sha256=digest(out / SYS),
    )


def prepare(args):
    cli.safe_environment()
    for name in ("bin", "source", "schema"):
        require(local(getattr(args, name)).is_dir(), "input directory missing")
    args.mdb = regular(args.bin / BINARIES[0])
    args.reader = regular(args.bin / BINARIES[1])
    args.writer = regular(args.bin / BINARIES[2])
    require(os.name == "nt", "Windows offline materialization only")
    require(not tty.design_processes(), "Design must be idle")
    require(
        args.out.is_absolute()
        and args.out.name not in ("", ".", "..")
        and re.fullmatch("[A-Za-z0-9_-]+", args.out.name),
        "use a simple new output folder",
    )
    local(args.out.parent)
    for path in (args.source, args.schema, args.bin, Path(tempfile.gettempdir())):
        require(
            not args.out.is_relative_to(path) and not path.is_relative_to(args.out),
            "overlapping input/output",
        )
    return {name: digest(args.bin / name) for name in BINARIES}


def verify_unit(args, folder, n=3, east=1000):
    db = regular(folder / "ams7998_0001")
    request = regular(Path(__file__).parent / "mdb_unit.jsonl")
    lines = [
        json.loads(line, object_pairs_hook=obj) for line in request.read_text(encoding="utf8").splitlines()
    ]
    require(
        lines[0] == dict(e3dio_dump=1, db_type="DESI", dbno=7998) and len(lines) == 7,
        "wrong engineering input",
    )
    with tempfile.TemporaryDirectory() as t:
        data = local(Path(t)) / "dump.jsonl"
        run(args.reader, "dump", "--db", db, "--schema", args.schema, "--session", n, "--out", data)
        raw = [
            json.loads(line, object_pairs_hook=obj)
            for line in regular(data).read_text(encoding="utf8").splitlines()
        ]
    require(
        raw[0]["session"] == n and raw[0]["dbno"] == 7998 and raw[0]["db_type"] == "DESI",
        "wrong unit session",
    )
    ids = {}
    for i, (expected, observed) in enumerate(zip(lines[1:], raw[1:], strict=True), 1):
        owner = expected["owner"]
        if owner.startswith("@"):
            owner = "=" + ids[owner[1:]]
        attrs = expected["attrs"].copy()
        if expected["id"] == "pump" and n == 4:
            attrs.update(POS=f"{east} 2000 300", DESC="P101 NATIVE SAVED")
        require(
            observed["refno"] == f"24382/{i}"
            and observed["owner"] == owner
            and observed["noun"] == expected["noun"]
            and observed["name"] == expected["name"]
            and observed["attrs"] == attrs,
            "unit object, placement or hierarchy mismatch",
        )
        ids[expected["id"]] = observed["refno"]
    require(
        raw[4]["spamap"] == [dict(k=0, flags=2, aabb=[east - 600, 1750, 300, east + 600, 2250, 400])]
        and raw[6]["spamap"] == [dict(k=0, flags=2, aabb=[4400, 1400, 300, 5600, 2600, 2100])],
        "wrong equipment world bounds",
    )
    return dict(
        session=n, objects=len(ids), sha256=digest(db), request_sha256=digest(request), records=raw[1:]
    )


def create_unit(args, folder):
    folder.mkdir()
    db = folder / "ams7998_0001"
    run(
        args.writer,
        "create",
        "--db",
        db,
        "--dbno",
        7998,
        "--sub-type",
        1,
        "--user",
        "e3dio",
        "--creation-info",
        "E3D-IO fresh process unit",
    )
    before = digest(db)
    require(db.stat().st_size == 20480, "expected a newly created ten-page DB")
    params = [
        "load",
        "--db",
        db,
        "--dump",
        Path(__file__).parent / "mdb_unit.jsonl",
        "--schema",
        args.schema,
        "--spatial",
        "require",
        "--user",
        "e3dio",
        "--comment",
        "First engineering model",
    ]
    run(args.writer, *params, "--dry-run")
    require(digest(db) == before, "unit preview wrote data")
    run(args.writer, *params)
    return verify_unit(args, folder)


def evaluate(args, out, base, programs, *, write):
    project = out / "project"
    if write:
        project.mkdir()
        for name, pin in base["support"].items():
            if name == SYS:
                continue
            dest = project / name
            dest.parent.mkdir(exist_ok=True, parents=True)
            copy_one(args.source / name, dest, pin)
        reg = query(
            args.mdb,
            "register",
            "--sys",
            args.source / SYS,
            "--out",
            project / SYS,
            "--schema",
            args.schema,
            "--from",
            "/ALL",
            "--name",
            NAME,
        )
        require(
            reg["current"] == 71
            and reg["registered"] == 72
            and reg["name"] == NAME
            and reg["written"] == reg["previous"] + 1,
            "invalid new declaration",
        )
    results = []
    for i, member in enumerate(base["members"], 1):
        path = member["file"]
        result = facts(args, args.source / path, project / path, member, write)
        results.append(result)
        print(i, member["dbno"], result["kind"], result["inventory"]["records"], flush=True)
    require(
        {p.relative_to(project).as_posix().casefold() for p in tree_files(project)}
        == {p.casefold() for p in [*base["support"], *(r["file"] for r in base["members"])]},
        "unexpected project file",
    )
    require(
        all(digest(project / p) == h for p, h in base["support"].items() if p != SYS),
        "changed system dependency",
    )
    mounted = bind_result(args, project, base)
    unit = create_unit(args, out / "new-db") if write else verify_unit(args, out / "new-db")
    require(
        inventory(args) == base and programs == {name: digest(args.bin / name) for name in BINARIES},
        "source or tool changed during run",
    )
    require(not tty.design_processes(), "Design started while collecting evidence")
    comparisons = [v["comparison"] for v in results if v["kind"] == "DESI"]
    totals = dict(
        by_kind=dict(Counter(v["kind"] for v in results)),
        records=sum(v["inventory"]["records"] for v in results),
        elements=sum(c["elements_a"] for c in comparisons),
        attributes=sum(c["attribute_rows_compared"] for c in comparisons),
        spatial=sum(c["spatial_entries_a"] for c in comparisons),
        reverse=sum(c["reverse_edges_a"] for c in comparisons),
        output_bytes=sum(r["output_bytes"] for r in results),
    )
    return dict(
        format=FORMAT,
        programs=programs,
        source=base,
        results=results,
        mdb=mounted,
        unit=unit,
        totals=totals,
        history_preserved=False,
        production_accepted=False,
        g1_accepted=False,
    )


def build(args):
    programs = prepare(args)
    require(not os.path.lexists(args.out), "output must be new")
    base = inventory(args)
    required = sum((args.source / n).stat().st_size for n in base["support"]) + sum(
        n["source_bytes"] for n in base["members"]
    )
    require(shutil.disk_usage(args.out.parent).free > 2 * required + 2**30, "insufficient space")
    temp = local(Path(tempfile.mkdtemp(prefix=".e3dio-building-", dir=args.out.parent)))
    try:
        result = evaluate(args, temp, base, programs, write=True)
        cli.save(temp / "manifest.json", result)
        require(not os.path.lexists(args.out), "output appeared")
        temp.rename(args.out)
    finally:
        if temp.exists():
            require(
                local(temp).parent == args.out.parent and temp.name.startswith(".e3dio-building-"),
                "unexpected staging root",
            )
            for _ in tree_files(temp):
                pass
            shutil.rmtree(temp)
    return result


def verify(args):
    programs = prepare(args)
    out = local(args.out)
    manifest = load(regular(out / "manifest.json"))
    require(manifest["programs"] == programs, "wrong binary set")
    actual = evaluate(args, out, inventory(args), programs, write=False)
    require(
        json.dumps(actual, sort_keys=True, allow_nan=False)
        == json.dumps(manifest, sort_keys=True, allow_nan=False),
        "manifest differs from rebuilt evidence",
    )
    return actual


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("action", choices=("build", "verify"))
    for name in ("bin", "source", "schema", "out"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    try:
        result = build(args) if args.action == "build" else verify(args)
        print(json.dumps({"mdb": result["mdb"], "totals": result["totals"]}))
    except tty.ERRORS as e:
        parser.exit(2, f"BLOCKED: {e}\n")


if __name__ == "__main__":
    main()
