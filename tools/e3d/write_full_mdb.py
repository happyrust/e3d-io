"""Build or independently verify a detached flat MDB. Never edit the source project."""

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
    "APS": ("AvevaPlantSample", tty.APS_EVARS),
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


def member_key(row):
    code, number = row["project"], row["file_number"]
    require(
        code in PROJECTS
        and type(number) is int
        and 0 < number <= 0x3FFFF
        and type(row["dbno"]) is int
        and 0 < row["dbno"] <= 0x3FFFF
        and type(row["styp"]) is int
        and row["styp"] in KINDS
        and isinstance(row["name"], str)
        and row["name"].startswith("*"),
        f"unsupported DB identity, type or project: {row.get('dbno')}",
    )
    return code, number


def members(binding, *, project="AMS", fixed=True):
    header = binding["declaration"]
    rows = binding["databases"]
    require(
        binding["project"] == project
        and header["complete"] is True
        and not header["problems"]
        and header["named_matches"] == 1
        and not header["dbset_entries"]
        and header["undecoded"] == 0
        and header["curd_entries"] == header["decoded"] == len(rows) == binding["bound"]
        and binding["unbound"] == 0
        and not binding["problems"]
        and not binding["header_mismatches"]
        and not binding["resolver"]["problems"]
        and binding["resolver"]["pins"] == len(rows)
        and isinstance(binding["sites"], list)
        and rows
        and binding["design_databases"] == sum(r["styp"] == 1 for r in rows),
        "incomplete flat MDB declaration or binding",
    )
    if fixed:
        require(
            project == "AMS"
            and len(rows) == 71
            and binding["design_databases"] == 29
            and len(binding["sites"]) == 39,
            "unexpected AMS fixture",
        )
    require(len({x["dbno"] for x in rows}) == len(rows), "duplicate DB number")
    result = []
    for r in rows:
        member_key(r)
        require(
            type(r["header_dbno"]) is int and r["dbno"] == r["header_dbno"] and r["path"],
            "unbound or mismatched DB",
        )
        result.append(
            {k: r[k] for k in ("dbno", "file_number", "project", "name", "styp", "declared_project")}
        )
    return result


def profile(args):
    code = getattr(args, "code", "AMS")
    source = getattr(args, "from_mdb", "/ALL")
    target = getattr(args, "new_mdb", NAME)
    require(
        code in PROJECTS
        and all(re.fullmatch(r"/[A-Z][A-Z0-9_]{0,15}", n) for n in (source, target))
        and source != target,
        "invalid project or MDB names",
    )
    system = f"{PROJECTS[code][0]}/{code.lower()}000/{code.lower()}sys"
    return code, source, target, system, (code, source) == ("AMS", "/ALL")


def check_member_path(base, row, p):
    code, number = member_key(row)
    require(
        local(p).is_file()
        and p.parent == base / PROJECTS[code][0] / (code + "000")
        and re.fullmatch(code + r"0*" + str(number) + r"(?:_0001)?", p.name, re.I),
        "member outside declared project",
    )
    # A second extent must be refused before constructing the output, not skipped.
    if p.name.lower().endswith("_0001"):
        sibling = re.compile(re.escape(p.name[:-4]) + r"[0-9]{4,}", re.I)
        require(
            not any(x != p and sibling.fullmatch(x.name) for x in p.parent.iterdir()),
            f"multi-extent database {row['dbno']}",
        )
    return p


def binding(args, base, name):
    code, _, _, _, fixed = profile(args)
    b = query(args.mdb, "bind", "--root", base, "--project", code, "--schema", args.schema, name)
    require(
        b["declaration"]["mdb"] == name and Path(b["project_dir"]) == base / PROJECTS[code][0],
        "wrong declaration origin",
    )
    members(b, project=code, fixed=fixed)
    for row in b["databases"]:
        check_member_path(base, row, Path(row["path"]))
    return b


def membership(args, root, sysfile, ref):
    fields = query(
        args.reader,
        "extract",
        "--db",
        root / sysfile,
        "--schema",
        args.schema,
        "--template-type",
        "SYST",
        "--refno",
        ref,
    )
    attrs = obj(
        (v["name"], v["value"]) for v in fields["attributes"] if v["name"] in ("CURD", "DBLS", "NAME")
    )
    curd = [v["display"] for v in attrs["CURD"]]
    dbls = [v["display"] for v in attrs["DBLS"]]
    require(
        curd and len(curd) == len(set(curd)) and len(dbls) == len(set(dbls)) and set(curd) <= set(dbls),
        "inconsistent current or registered membership",
    )
    return attrs["NAME"], curd, dbls


def deferred(args, ref):
    code, _, _, sysfile, _ = profile(args)
    hidden = query(
        args.reader,
        "extract",
        "--db",
        args.source / sysfile,
        "--schema",
        args.schema,
        "--template-type",
        "SYST",
        "--refno",
        ref,
    )
    h = obj(
        (v["name"], v["value"])
        for v in hidden["attributes"]
        if v["name"] in ("DBNO", "NAME", "STYP", "PROJ", "FINO")
    )
    require(hidden["noun_name"] == "DB", "only direct DB membership is supported")
    ext = h.get("PROJ") or None
    row = dict(
        dbno=h["DBNO"],
        file_number=h.get("FINO") or h["DBNO"],
        project=ext or code,
        name=h["NAME"],
        styp=h["STYP"]["raw"],
        declared_project=ext,
    )
    owner, number = member_key(row)
    parent = local(args.source / PROJECTS[owner][0] / (owner.lower() + "000"))
    found = [
        p for p in parent.iterdir() if re.fullmatch(owner + r"0*" + str(number) + r"(?:_0001)?", p.name, re.I)
    ]
    require(len(found) == 1, f"missing or ambiguous deferred DB {number}")
    row["file"] = check_member_path(args.source, row, found[0]).relative_to(args.source).as_posix()
    return row


def inventory(args):
    code, name, target, sysfile, fixed = profile(args)
    decl = query(args.mdb, "declare", "--sys", args.source / sysfile, "--schema", args.schema, name)
    require(
        decl["complete"] is True
        and not decl["problems"]
        and decl["named_matches"] == 1
        and decl["dbset_entries"] == 0,
        "incomplete or indirect declaration (DBSET not supported)",
    )
    unsupported = sorted({str(r["styp"]) for r in decl["databases"] if r["styp"] not in KINDS})
    require(not unsupported, "unsupported STYP: " + ", ".join(unsupported))
    names = query(args.mdb, "mdbs", "--sys", args.source / sysfile, "--schema", args.schema)["mdbs"]
    require(not any(row["name"].upper() == target for row in names), "destination MDB name in use")
    b = binding(args, args.source, name)
    rows = members(b, project=code, fixed=fixed)
    for r, src in zip(rows, b["databases"], strict=True):
        r["file"] = Path(src["path"]).relative_to(args.source).as_posix()
    stored, curd, dbls = membership(args, args.source, sysfile, b["declaration"]["root"])
    require(
        stored == name
        and len(curd) == len(rows)
        and curd == [v["element"] for v in decl["databases"]]
        and [r["dbno"] for r in rows] == [v["dbno"] for v in decl["databases"]],
        "wrong current DB order",
    )
    active = set(curd)
    rows.extend(deferred(args, r) for r in dbls if r not in active)
    require(
        len(rows) == len(dbls) == len({r["file"].casefold() for r in rows}) == len({r["dbno"] for r in rows}),
        "duplicate database or file",
    )
    if fixed:
        require(
            len(dbls) == 72
            and rows[-1]["dbno"] == 1
            and rows[-1]["name"] == "*MASTER/AMS_DESI01"
            and rows[-1]["project"] == "AMS"
            and rows[-1]["file_number"] == rows[-1]["styp"] == 1,
            "unrecognized deferred AMS DB",
        )
    support = {}
    for owner in sorted({code, *(r["project"] for r in rows)}):
        project, pin = PROJECTS[owner]
        evars = Path(project) / ("evars" + project + ".bat")
        require(input_hash(args.source / evars) == pin, "unverified evars " + project)
        support[evars.as_posix()] = pin
        for suffix in ("sys", "com", "mis"):
            p = Path(project) / (owner.lower() + "000") / (owner.lower() + suffix)
            support[p.as_posix()] = input_hash(args.source / p)
    for r in rows:
        path = args.source / r["file"]
        r.update(source_sha256=input_hash(path), source_bytes=path.stat().st_size)
    return dict(current=curd, registered=dbls, sites=b["sites"], members=rows, support=support)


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
    code, original, target, sysfile, fixed = profile(args)
    new = binding(args, out, target)
    old = binding(args, out, original)
    current = base["members"][: len(base["current"])]
    expected = [
        {k: v for k, v in row.items() if k not in ("file", "source_bytes", "source_sha256")}
        for row in current
    ]
    require(
        members(old, project=code, fixed=fixed) == members(new, project=code, fixed=fixed) == expected
        and new["sites"] == old["sites"] == base["sites"]
        and new["declaration"]["root"] != old["declaration"]["root"],
        "wrong ordered MDB binding",
    )
    for source, row in zip(current, new["databases"], strict=True):
        require(regular(out / source["file"]) == Path(row["path"]), "unexpected bound file")
    for declared, name in ((old, original), (new, target)):
        require(
            membership(args, out, sysfile, declared["declaration"]["root"])
            == (name, base["current"], base["registered"]),
            "written membership differs",
        )
    return dict(
        name=target,
        refno=new["declaration"]["root"],
        sys_session=new["declaration"]["sys_sesno"],
        current=len(expected),
        registered=len(base["registered"]),
        sites=len(new["sites"]),
        sys_sha256=digest(out / sysfile),
    )


def prepare(args):
    cli.safe_environment()
    for name in ("bin", "source", "schema"):
        require(local(getattr(args, name)).is_dir(), "input directory missing")
    args.mdb = regular(args.bin / BINARIES[0])
    args.reader = regular(args.bin / BINARIES[1])
    args.writer = regular(args.bin / BINARIES[2])
    require(os.name == "nt", "Windows offline materialization only")
    require(tty.design_idle(), "Design must be idle")
    profile(args)
    if getattr(args, "action", None) == "preflight":
        return
    require(
        args.out is not None
        and args.out.is_absolute()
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
    code, original, target_mdb, sysfile, fixed = profile(args)
    project = out / "project"
    if write:
        project.mkdir()
        for name, pin in base["support"].items():
            if name == sysfile:
                continue
            dest = project / name
            dest.parent.mkdir(exist_ok=True, parents=True)
            copy_one(args.source / name, dest, pin)
        reg = query(
            args.mdb,
            "register",
            "--sys",
            args.source / sysfile,
            "--out",
            project / sysfile,
            "--schema",
            args.schema,
            "--from",
            original,
            "--name",
            target_mdb,
        )
        require(
            reg["current"] == len(base["current"])
            and reg["registered"] == len(base["registered"])
            and reg["name"] == target_mdb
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
        all(digest(project / p) == h for p, h in base["support"].items() if p != sysfile),
        "changed system dependency",
    )
    mounted = bind_result(args, project, base)
    unit = None
    if fixed:
        unit = create_unit(args, out / "new-db") if write else verify_unit(args, out / "new-db")
    require(
        inventory(args) == base and programs == {name: digest(args.bin / name) for name in BINARIES},
        "source or tool changed during run",
    )
    require(tty.design_idle(), "Design started while collecting evidence")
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
        format=FORMAT if fixed else "flat-mdb-snapshot/1",
        **({} if fixed else dict(project=code, from_mdb=original)),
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


def preflight(args, base):
    """Probe the whole source, including deferred members and the live CLAIM tree."""
    for member in base["members"]:
        require(tty.design_idle(), "Design must be idle during preflight")
        path = args.source / member["file"]
        try:
            checked = query(args.mdb, "preflight", "--source", path)
            require(
                checked["format"] == "e3d-snapshot-input/1"
                and checked["dbno"] == member["dbno"]
                and checked["kind"] == KINDS[member["styp"]]
                and checked["inventory"]["records"] > 0
                and checked["history_preserved"] is False
                and input_hash(path) == member["source_sha256"],
                "inconsistent snapshot input",
            )
        except tty.ERRORS as error:
            raise ValueError(f"DB {member['dbno']}: {error}") from error
    require(tty.design_idle(), "Design started during preflight")
    print(
        json.dumps(
            dict(
                project=args.code,
                mdb=args.from_mdb,
                registered=len(base["registered"]),
                current=len(base["current"]),
                sites=len(base["sites"]),
                kinds=Counter(KINDS[r["styp"]] for r in base["members"]),
                scope="flat-current-snapshot",
                history_preserved=False,
            )
        ),
        flush=True,
    )


def build(args):
    programs = prepare(args)
    require(not os.path.lexists(args.out), "output must be new")
    base = inventory(args)
    preflight(args, base)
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
                tty.design_idle()
                and local(temp).parent == args.out.parent
                and temp.name.startswith(".e3dio-building-"),
                f"inspect retained staging root: {temp}",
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
    parser.add_argument("action", choices=("build", "verify", "preflight"))
    parser.add_argument("--project", dest="code", choices=sorted(PROJECTS), default="AMS")
    parser.add_argument("--from", dest="from_mdb", default="/ALL")
    parser.add_argument("--name", dest="new_mdb", default=NAME)
    parser.add_argument("--out", type=Path)
    for name in ("bin", "source", "schema"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    try:
        if args.action == "preflight":
            prepare(args)
            preflight(args, inventory(args))
            return
        result = build(args) if args.action == "build" else verify(args)
        print(json.dumps({"mdb": result["mdb"], "totals": result["totals"]}))
    except tty.ERRORS as e:
        parser.exit(2, f"BLOCKED: {e}\n")


if __name__ == "__main__":
    main()
