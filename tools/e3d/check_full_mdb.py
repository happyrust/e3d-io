"""Design TTY checks for AMS /ALL with native handoff or read-only APS /SDNF snapshots."""

import argparse
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
import write_full_mdb as full
import pml_route
from pml_managed import plain_path
from pml_fixture import tree_files, tree_hashes
from run_managed_pml import command
from check_write_readiness import local, regular, digest
from write_evidence import load, require
from pml_snapshot import DESIGN

UNIT = [
    "/E3DIO-P101",
    "Q REFNO",
    "Q POS",
    "Q DESC",
    "Q MEM",
    "Q SESSION",
    "/E3DIO-P101-BASE",
    "Q REFNO",
    "Q XLEN",
    "Q YLEN",
    "Q ZLEN",
    "Q POS WRT /*",
    "/E3DIO-T101",
    "Q POS",
    "Q DESC",
    "/E3DIO-T101-BODY",
    "Q HEIG",
    "Q DIAM",
    "Q POS WRT /*",
]
EDIT = [
    "/E3DIO-P101",
    "DESC 'P101 NATIVE SAVED'",
    "POS E 1600 N 2000 U 300",
    "SAVEWORK",
    "Q POS",
    "Q DESC",
    "Q SESSION",
]
PIPE = "/IO-EQUIP-065/B1"
SAVE_PIPE = [PIPE, "DESC 'NATIVE ACCEPTED'", "SAVEWORK", "Q DESC", "Q SESSION", "CHECK CE"]
AFTER_PIPE = [PIPE, "Q DESC", "Q SESSION", "CHECK CE"]


def receipt(lines, code, project, mac):
    require(len(lines) == 6 and code == 0, "missing or unsuccessful Design receipt")
    return tty.check_exit("\n".join(lines).encode("ascii"), code, project, mac, mdb=full.NAME)


def launch(args, project, out, commands):
    require(tty.design_idle(), "Design is busy")
    require(
        project.parent.parent == Path(tempfile.gettempdir()) and project.parent.name.startswith("e3dio-pml-"),
        "not a private root",
    )
    token = secrets.token_hex(16)
    stage = cli.fresh(project.parent / ("read-" + token))
    mac = stage / "run.mac"
    if commands is None:
        body = cli.render("create", token, stage).encode("ascii")
    else:
        lines = [
            f'ALPHA LOG "{stage.as_posix()}/attributes.log" OVER',
            "PREC 6 DP",
            f"$P MDB-BEGIN {token}",
            "Q PROJ",
            "Q MDB",
            *commands,
            f"$P MDB-END {token}",
            "ALPHA LOG END",
            "FINISH",
        ]
        body = ("\n".join(lines) + "\n").encode("ascii")
    with mac.open("xb") as f:
        f.write(body)
    out = cli.fresh(out)
    project_code = getattr(args, "code", "AMS")
    env = tty.environment(project, args.install, mac, project_code=project_code)
    env["L3_E3D_MDB"] = full.NAME
    for code, (name, pin) in full.PROJECTS.items():
        if code not in getattr(args, "owners", full.PROJECTS):
            continue
        target = project.parent / name
        require(digest(target / f"evars{name}.bat") == pin, "unverified project setup")
        env[code + "000"] = str(local(target / (code + "000")))
    cmd = Path(os.environ["SystemRoot"]) / "System32/cmd.exe"
    require(
        tty.inspect_host(args.install, args.entry, allow_system_wer=args.allow_system_wer) == args.host
        and regular(mac).read_bytes() == body
        and not os.path.lexists(stage / "attributes.log"),
        "unsafe launch",
    )
    try:
        result = subprocess.run(
            [str(cmd), "/d", "/v:off", "/c", tty.batch_path(args.entry), mac.as_posix()],
            cwd=stage,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=300,
        )
    finally:
        for name in ("run.mac", "attributes.log"):
            if (stage / name).is_file():
                with (out / name).open("xb") as dest:
                    dest.write(regular(stage / name).read_bytes())
    pid = tty.checked_driver(
        result.stdout, result.returncode, project, mac, out, mdb=full.NAME, project_code=project_code
    )
    override = regular(project.parent / "custom_evars.bat")
    require(
        override.read_bytes() == tty.CUSTOM_EVARS and tty.design_idle() and regular(mac).read_bytes() == body,
        "changed invocation or Design did not exit",
    )
    override.unlink()
    log = regular(out / "attributes.log")
    require(0 < log.stat().st_size < 16 * 1024**2, "missing or oversized query log")
    raw = log.read_bytes()
    lines = raw.decode("utf-8-sig").splitlines()
    prefix = "E3DIO-READ" if commands is None else "MDB"
    require(
        lines[0] == prefix + "-BEGIN " + token
        and lines[-1] == prefix + "-END " + token
        and (
            lines[1] == "Number ProjAMS"
            if project_code == "AMS"
            else re.fullmatch(r"Number APS [0-9]+(?:\.[0-9]+){3}", lines[1])
        )
        and lines[5:7] == ["ID Proj" + project_code, "MDB: " + full.NAME]
        and not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", s, re.I) for s in lines),
        "unrelated session or PML error",
    )
    item = dict(pid=pid, token=token, log_sha256=digest(log), macro_sha256=digest(out / "run.mac"))
    require(regular(out / "run.mac").read_bytes() == body, "changed saved macro")
    print(out.name, pid, len(lines), flush=True)
    # The writer requires a project-only root. Archive evidence outside it before cleanup.
    require(
        local(stage).parent == project.parent and stage.name == "read-" + token and tty.design_idle(),
        "cannot remove an active or unrelated Design stage",
    )
    for _ in tree_files(stage):
        pass
    shutil.rmtree(stage)
    return item, lines[7:-1], raw


def check_unit(lines, n):
    east = 1600 if n == 4 else 1000
    desc = "P101 NATIVE SAVED" if n == 4 else "PUMP P101"
    expected = [
        "EQUIPMENT /E3DIO-P101",
        "Ref =24382/3",
        f"Position E {east}mm N 2000mm U 300mm",
        "Description " + desc,
        "Members",
        "1 BOX 1 /E3DIO-P101-BASE",
        "Db MASTER/DESI, number 7998",
        f"Last saved session number {n}",
        f"Session {n}:",
        "BOX /E3DIO-P101-BASE",
        "Ref =24382/4",
        "Xlength 1200mm",
        "Ylength 500mm",
        "Zlength 100mm",
        f"Position E {east}mm N 2000mm U 350mm",
        "EQUIPMENT /E3DIO-T101",
        "Position E 5000mm N 2000mm U 300mm",
        "Description TANK T101",
        "CYLINDER /E3DIO-T101-BODY",
        "Height 1800mm",
        "Diameter 1200mm",
        "Position E 5000mm N 2000mm U 1200mm",
    ]
    require(
        [s.strip() for s in lines if s.strip() and not s.strip().startswith("Date:")] == expected,
        "unit native position, identity, dimensions or session changed",
    )


def query_sites(sites):
    lines = []
    for site in sites:
        ref = site["site"]
        require(re.fullmatch(r"[1-9]\d*/[1-9]\d*", ref), "invalid PML selector")
        lines.extend(["$P AT " + ref, "=" + ref, "Q REFNO", "Q NAME", "Q SESSION"])
    return lines


def check_sites(lines, sites, members):
    names = {row["dbno"]: row["name"].removeprefix("*") for row in members if row["styp"] == 1}
    starts = [i for i, s in enumerate(lines) if s.startswith("AT ")]
    require(starts and len(starts) == len(sites) and starts[0] == 0, "missing site query")
    for i, end, site in zip(starts, starts[1:] + [len(lines)], sites, strict=True):
        block = lines[i:end]
        require(
            len(block) == 9
            and block[0] == "AT " + site["site"]
            and block[2] == "Ref =" + site["site"]
            and block[3] == "Name " + (site["name"] or f"SITE {site['ordinal']} of WORLD /*")
            and site["dbno"] in names
            and block[4] == f"Db {names[site['dbno']]}, number {site['dbno']}"
            and block[6:8] == ["Last saved session number 2", "Session 2:"]
            and "User: e3dio Description: Current model rebuilt by e3d-io" in block[8],
            "wrong native site/session: " + site["site"],
        )


def dependency_commands():
    # Design does not always expose DRAW references. Do not select an unavailable CE.
    commands = ["=15200/2", "Q REFNO", "Q NAME", "Q SESSION"]
    for attr in ("REFNO", "NAME", "DBNAME"):
        commands.extend([f"Q {attr} OF =15934/3", "handle any", "$P PADD-ERROR $!!error.text", "endhandle"])
    return commands


def check_dependencies(lines):
    require(
        len(lines) == 11
        and lines[:7]
        == [
            "CMPWORLD /WEIGHT-CMPW",
            "Ref =15200/2",
            "Name /WEIGHT-CMPW",
            "Db MASTER/PROP, number 7008",
            "",
            "Last saved session number 2",
            "Session 2:",
        ]
        and "User: e3dio Description: Current model rebuilt by e3d-io" in lines[7],
        "wrong native property or session",
    )
    if lines[8:] == ["Ref =15934/3", "Name /TT/Update_Project_Libraries", "Dbname MPROJECT/APPUPDPADD"]:
        return {"PROP": "MATCH", "PADD": "MATCH"}
    require(
        all(
            re.fullmatch(r"PADD-ERROR \(2,107\)\s+Undefined reference =15934/3 \(DB number 7742\)", row)
            for row in lines[8:]
        ),
        "unrecognized DRAW query result",
    )
    return {"PROP": "MATCH", "PADD": "NOT_VISIBLE_IN_DESIGN"}


def connect(args, project, out):
    before = {n: digest(regular(project.parent / n)) for n in args.participants}
    state = out / "state"
    writer = regular(args.bin / "e3d-write.exe")
    op = regular(cli.FIXTURE)
    preview = command(
        writer,
        "project-connection-preview",
        [
            "--root",
            project.parent,
            "--project",
            "AMS",
            "--mdb",
            full.NAME,
            "--schema",
            args.schema,
            "--target",
            "/1RX03-MSUP",
            "--ops",
            op,
            "--state-dir",
            state,
        ],
        out,
    )
    require(
        preview["status"] == "previewed"
        and preview["mdb"] == full.NAME
        and before == {n: digest(regular(project.parent / n)) for n in args.participants},
        "preview was not read-only",
    )
    plan = regular(Path(plain_path(preview["plan"])))
    require(
        plan.parent.parent == state
        and plan.parent.name == preview["operation_id"]
        and plan.name == "connection-" + digest(plan) + ".json",
        "unexpected plan",
    )
    result = command(
        writer, "project-connection-commit", ["--root", project.parent, "--plan", plan, "--in-place"], out
    )
    proof = cli.query(
        args.reader,
        "verify-recovery",
        "--root",
        project.parent,
        "--schema",
        args.schema,
        "--journal",
        regular(plan.parent / "journal.jsonl"),
    )
    require(
        proof["status"] == result["status"] == "verified"
        and proof["replay_allowed"] is False
        and proof["operation_id"] == result["operation_id"] == preview["operation_id"]
        and [(v["dbno"], v["session"]) for v in proof["databases"]] == [(8000, 3), (7997, 3)],
        "unverified dual commit",
    )
    after = {n: digest(regular(project.parent / n)) for n in args.participants}
    require(
        set(before) == set(after)
        and {n for n, h in before.items() if after[n] != h}
        == {"AvevaMarineSample/" + s for s in DESIGN.values()},
        "unexpected file changes",
    )
    return proof


def pipe_fields(args, project, session):
    expected = cli.expectations("create", load(regular(cli.FIXTURE)))
    facts = {}
    details = {}
    heads = {"8000": session, "7997": 3}
    for key, path in DESIGN.items():
        db = project / path
        ids = [ref for ref in expected if cli.reference_dbno(ref) == int(key)]
        facts[key] = cli.query(
            args.reader,
            "change-facts",
            "--db",
            db,
            "--schema",
            args.schema,
            "--base-session",
            heads[key] - 1,
            "--refnos",
            ",".join(ids),
        )
        details[key] = cli.query(args.reader, "sessions", "--db", db)["sessions"][0]
        require(facts[key]["session"] == details[key]["sesno"] == heads[key], "wrong saved session")
    specs = cli.read_specs(args.reader, project / DESIGN["8000"], args.schema, session)
    points = cli.query(
        regular(args.bin / "pml_points.exe"),
        project.parent,
        args.schema,
        *(r for r in expected if "P1_POS" in expected[r]),
    )
    disk = cli.check_views(expected, facts, points, specs)
    return expected, disk, heads, details


# All Q ATT, Q MEM and port rows of the control run on an independent,
# unchanged AMS /ALL input with the complete six-dictionary set.
FULL_ROWS_SHA256 = "e6c36bf93b7e19a346e41e34e05e438ec5a6dc1eeedbd798822c54205b724fd6"
FULL_ONLY_UDA = frozenset(
    (
        177,
        178,
        201,
        202,
        203,
        204,
        205,
        206,
        274,
        279,
        280,
        281,
        282,
        283,
        353,
        358,
        359,
        360,
        361,
        362,
        432,
        437,
        438,
        439,
        440,
        441,
        511,
        516,
        517,
        518,
        519,
        520,
        557,
        590,
    )
)


def full_route(raw, session):
    """Check the full native output before projecting the shared DN65 fields."""
    import hashlib

    lines = raw.decode("utf-8-sig").splitlines()
    require(
        session in (3, 4) and lines.count("ELEMENT /IO-EQUIP-065") == 1 and lines.count("CHECK-BEGIN") == 1,
        "ambiguous full-DB query",
    )
    start, end = lines.index("ELEMENT /IO-EQUIP-065"), lines.index("CHECK-BEGIN")
    section = lines[start:end]
    require(len(section) == 595, "missing or extra full-DB rows")
    reference = list(section)
    if session == 4:
        require(reference[96] == "Description NATIVE ACCEPTED", "lost native pipe change")
        reference[96] = "Description unset"
    require(
        hashlib.sha256("\n".join(reference).encode("utf8")).hexdigest() == FULL_ROWS_SHA256,
        "full Q ATT fields differ from the independent AMS /ALL control",
    )
    # Only these extra dictionary lines were absent in the small RC3 fixture.
    # The byte check above includes both occurrences of the duplicated UDA names.
    shared = [v for i, v in enumerate(section) if i not in FULL_ONLY_UDA]
    return ("\n".join(lines[:start] + shared + lines[end:]) + "\n").encode("utf8")


def launch_pipe(args, project, out, session):
    expected, disk, heads, details = pipe_fields(args, project, session)
    receipt, _, raw = launch(args, project, out, None)
    native = pml_route.parse_log(
        full_route(raw, session), "create", receipt["token"], heads, details, mdb=full.NAME
    )
    comparisons = pml_route.compare(expected, native)
    for row in comparisons:
        key = row["field"]
        value = disk[row["refno"]][key]
        row["disk"] = value
        row["matched"] = (
            row["matched"]
            and pml_route.equal(row["expected"], value, key)
            and pml_route.equal(value, row["actual"], key)
        )
    cli.save(out / "fields.json", comparisons)
    require(len(comparisons) == 107 and all(r["matched"] for r in comparisons), "cross-DB field mismatch")
    require(raw.count(b"NO DATA INCONSISTENCIES") == 3, "incomplete consistency check")
    return dict(**receipt, fields=len(comparisons), sessions=heads, ce=3, native_rows=595)


def safe_clear(folder):
    require(
        local(folder).parent == Path(tempfile.gettempdir())
        and folder.name.startswith(("e3dio-pml-", "e3dio-state-"))
        and tty.design_idle(),
        f"inspect retained folder: {folder}",
    )
    for _ in tree_files(folder):
        pass
    shutil.rmtree(folder)


def inventory_guard(path, doc):
    files = {
        v["file"]: r["output_sha256"] for v, r in zip(doc["source"]["members"], doc["results"], strict=True)
    }
    files.update(doc["source"]["support"])
    aps = doc["format"] == "flat-mdb-snapshot/1"
    system = "AvevaPlantSample/aps000/apssys" if aps else full.SYS
    require(system in files, "missing project SYS")
    files[system] = doc["mdb"]["sys_sha256"]
    require(
        len(files) == len(doc["source"]["members"]) + len(doc["source"]["support"])
        and {k.casefold(): h for k, h in files.items()}
        == {k.casefold(): h for k, h in tree_hashes(path / "project").items()},
        "unexpected MDB input file",
    )
    if not aps:
        require(digest(path / "new-db/ams7998_0001") == doc["unit"]["sha256"], "changed new DB")
    return files


def accept(args):
    cli.safe_environment()
    for path in (args.bin, args.schema, args.install, args.model):
        local(path)
    args.entry = regular(args.entry)
    args.reader = regular(args.bin / "e3d-descriptor.exe")
    args.mdb = regular(args.bin / "e3d-mdb.exe")
    args.writer = regular(args.bin / "e3d-write.exe")
    pins = load(regular(args.model / "manifest.json"))
    require(args.expected_sha256 == digest(args.model / "manifest.json"), "wrong independent model digest")
    aps = pins["format"] == "flat-mdb-snapshot/1"
    args.code, args.from_mdb = ("APS", "/SDNF") if aps else ("AMS", "/ALL")
    require(
        (
            pins.get("project") == "APS" and pins.get("from_mdb") == "/SDNF" and pins["unit"] is None
            if aps
            else pins["format"] == full.FORMAT
            and pins["mdb"]["current"] == 71
            and pins["mdb"]["registered"] == 72
        )
        and pins["programs"] == {n: digest(args.bin / n) for n in full.BINARIES}
        and pins["mdb"]["name"] == full.NAME
        and pins["history_preserved"] is False
        and pins["mdb"]["current"] == len(pins["source"]["current"])
        and pins["mdb"]["registered"] == len(pins["source"]["registered"]) == len(pins["source"]["members"]),
        "wrong input manifest",
    )
    args.owners = {args.code, *(m["project"] for m in pins["source"]["members"])}
    require(args.owners <= full.PROJECTS.keys(), "unknown dependencies")
    programs = {**pins["programs"], "pml_points.exe": digest(regular(args.bin / "pml_points.exe"))}
    args.host = tty.inspect_host(args.install, args.entry, allow_system_wer=args.allow_system_wer)
    require(not args.host["blockers"], "unsafe host or active Design")
    files = inventory_guard(args.model, pins)
    if not aps:
        pml_route.check_binding(pins["source"]["members"])
    args.participants = tuple(files)
    require(
        shutil.disk_usage(tempfile.gettempdir()).free
        > 3 * sum((args.model / "project" / n).stat().st_size for n in files) + 2**30,
        "insufficient free space",
    )
    out = cli.fresh(args.out, args.model, args.bin, args.schema, args.install, args.entry.parent)
    cli.save(out / "host.json", args.host)
    project_root = local(Path(tempfile.mkdtemp(prefix="e3dio-pml-")))
    project = project_root / full.PROJECTS[args.code][0]
    runs = {}
    try:
        for path in tree_files(args.model / "project"):
            target = project_root / path.relative_to(args.model / "project")
            target.parent.mkdir(exist_ok=True, parents=True)
            full.copy_one(path, target, digest(path))
        require(
            tree_hashes(project_root) == tree_hashes(args.model / "project"), "private root not identical"
        )
        require(full.bind_result(args, project_root, pins["source"]) == pins["mdb"], "new registration moved")
        sites = pins["source"]["sites"]
        for key in ("sites", "reopen-sites") if aps else ("sites",):
            runs[key], lines, _ = launch(args, project, out / key, query_sites(sites))
            check_sites(lines, sites, pins["source"]["members"][: pins["mdb"]["current"]])
        if not aps:
            proof_root = local(Path(tempfile.mkdtemp(prefix="e3dio-state-")))
            try:
                runs["deps"], lines, _ = launch(
                    args,
                    project,
                    out / "deps",
                    [
                        "=13245/838807",
                        "Q REFNO",
                        "Q NAME",
                        "Q SESSION",
                        "=13292/58",
                        "Q NAME",
                        "Q REFNO",
                        "Q SESSION",
                    ],
                )
                require(
                    lines[:4]
                    == [
                        "SPCOMPONENT /UAC1/CPP00124:P,65",
                        "Ref =13245/838807",
                        "Name /UAC1/CPP00124:P,65",
                        "Db LCATA/CATA, number 5053",
                    ]
                    and lines[8:12]
                    == [
                        "UDA /FQ56/UDASUP/VISIBLE",
                        "Name /FQ56/UDASUP/VISIBLE",
                        "Ref =13292/58",
                        "Db CNPESTD/DICT, number 5100",
                    ]
                    and lines.count("Last saved session number 2") == 2,
                    "wrong catalogue or dictionary",
                )
                runs["other-deps"], lines, _ = launch(
                    args, project, out / "other-deps", dependency_commands()
                )
                dependency_status = check_dependencies(lines)
                # Restore only the two participating files and the private SYS/COM login state before writing.
                require(tty.design_idle(), "unknown or busy Design state")
                for rel in (
                    full.SYS,
                    "AvevaMarineSample/ams000/amscom",
                    *("AvevaMarineSample/" + p for p in DESIGN.values()),
                ):
                    target = regular(project_root / rel)
                    target.unlink()
                    full.copy_one(args.model / "project" / rel, target, files[rel])
                proof = connect(args, project, proof_root)
                cli.save(out / "connection.json", proof)
                runs["pipe"] = launch_pipe(args, project, out / "pipe", 3)
                runs["save-pipe"], lines, _ = launch(args, project, out / "save-pipe", SAVE_PIPE)
                require(
                    "Description NATIVE ACCEPTED" in lines
                    and "Last saved session number 4" in lines
                    and lines.count("*--* NO DATA INCONSISTENCIES *--*") == 1,
                    "pipe handoff failed",
                )
                runs["reopen-pipe"] = launch_pipe(args, project, out / "reopen-pipe", 4)
                field = cli.query(
                    args.reader,
                    "extract",
                    "--db",
                    project / DESIGN["8000"],
                    "--schema",
                    args.schema,
                    "--session",
                    4,
                    "--refno",
                    pml_route.BRANCH_ID,
                )
                require(
                    [f["value"] for f in field["attributes"] if f["name"] == "DESC"] == ["NATIVE ACCEPTED"],
                    "pipe update not persisted",
                )
                runs["confirm-pipe"], lines, _ = launch(args, project, out / "confirm-pipe", AFTER_PIPE)
                require(
                    "Description NATIVE ACCEPTED" in lines
                    and "Last saved session number 4" in lines
                    and lines.count("*--* NO DATA INCONSISTENCIES *--*") == 1,
                    "pipe not reopened",
                )
                require(tty.design_idle(), "unknown or busy Design state")
                unit = regular(project_root / full.EMPTY)
                unit.unlink()
                full.copy_one(args.model / "new-db/ams7998_0001", unit, pins["unit"]["sha256"])
                require(full.verify_unit(args, unit.parent) == pins["unit"], "wrong standalone DB")
                runs["unit"], lines, _ = launch(args, project, out / "unit", UNIT)
                check_unit(lines, 3)
                runs["save-unit"], lines, _ = launch(args, project, out / "save-unit", EDIT)
                require(
                    "Description P101 NATIVE SAVED" in lines and "Last saved session number 4" in lines,
                    "native equipment save failed",
                )
                runs["reopen-unit"], lines, _ = launch(args, project, out / "reopen-unit", UNIT)
                check_unit(lines, 4)
                updated = full.verify_unit(args, unit.parent, 4, 1600)
                cli.save(out / "unit-after.json", updated)
                previous = full.verify_unit(args, unit.parent, 3)
                require(previous["records"] == pins["unit"]["records"], "lost earlier snapshot")
            finally:
                safe_clear(proof_root)
    finally:
        safe_clear(project_root)
    require(len({r["token"] for r in runs.values()}) == len(runs), "reused log")
    require(
        tty.inspect_host(args.install, args.entry, allow_system_wer=args.allow_system_wer) == args.host
        and programs == {name: digest(args.bin / name) for name in programs}
        and inventory_guard(args.model, pins) == files
        and digest(args.model / "manifest.json") == args.expected_sha256,
        "input or host changed",
    )
    result = dict(
        format="aps-sdnf-native/1" if aps else "ams-full-native/1",
        mdb=full.NAME,
        runs=runs,
        sites=len(pins["source"]["sites"]),
        model_sha256=args.expected_sha256,
        programs=programs,
        unit_after=None if aps else updated["sha256"],
        dependency_queries={} if aps else {"CATA": "MATCH", "DICT": "MATCH", **dependency_status},
        readback="MATCH",
        g1_accepted=False,
        production_accepted=False,
    )
    cli.save(out / "summary.json", result)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for name in ("model", "out", "bin", "schema", "entry", "install"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--allow-system-wer", action="store_true")
    parser.add_argument("--expected-sha256", required=True)
    try:
        result = accept(parser.parse_args())
        print("MATCH", result["mdb"], len(result["runs"]), "Design invocations", result["dependency_queries"])
    except tty.ERRORS as error:
        parser.exit(2, f"BLOCKED: {error}" + "\n")


if __name__ == "__main__":
    main()
