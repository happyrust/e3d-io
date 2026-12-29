"""Independent read-only Design sessions on snapshots, not on the two mutable comparison chains."""

import math
import re
import secrets

import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import regular, digest
from pml_snapshot import DESIGN, identity
from pml_session import session_page, verify_stamp
from pml_route import (
    BENDS,
    BRANCH_ID,
    TUBE_NAME,
    ELBOW_NAME,
    direction,
    xyz,
    number_mm,
    parse_log,
    equal,
    compare,
)
from write_evidence import require, obj, reference_dbno
from write_x5_geometry import (
    BRANCH as X5,
    ELBOW,
    HEAD,
    ORIGINAL_TAIL,
    ALIGNED_TAIL,
    INLET,
    OUTLET,
    check_head,
    elbow_keys,
    measure_legs,
)
from write_session_pages import PAGE, descriptor, session
from managed_layout import sha
from pathlib import Path
import os
from managed_cache_trials import NAME, DB

EQUIPMENT = "24381/57737"
ELBOW_NAME_X5 = "/V2-VERIFY-ELBO"
EXPECTED_DESC = "V2-EQUAL-INPUT"


def read_program(folder, token, number):
    require(re.fullmatch("[0-9a-f]{32}", token), "invalid read token")
    require(243 <= number <= 248 or 1216 <= number <= 1219, "unsupported readback")
    if number > 1000:
        body = cli.render("create", token, folder)
        extra = "$P MOVED-EQUIPMENT\n=" + EQUIPMENT + "\nQ REFNO\nQ POS\n"
        return body.replace("$P CHECK-BEGIN", extra + "$P CHECK-BEGIN").encode("ascii")
    lines = [
        f'ALPHA LOG "{folder.as_posix()}/attributes.log" OVER',
        "PREC 6 DP",
        f"$P READ-BEGIN {token}",
        "Q PROJ",
        "Q MDB",
        NAME,
        "Q REFNO",
        "Q SESSION",
        "Q NAME",
        "Q DESC",
        "Q HPOS",
        "Q TPOS",
        "Q HDIR",
        "Q TDIR",
        "Q HBOR",
        "Q TBOR",
        "Q HCON",
        "Q TCON",
        "Q HREF",
        "Q TREF",
        "Q HSTU",
        "Q MEM",
        "$P CE-BEGIN",
        "CHECK CE",
        "$P CE-END",
    ]
    if number == 246:
        lines.extend([ELBOW_NAME_X5, "Q REFNO", "Q POS", "Q ORI", "Q ARRI", "Q LEAV", "Q SPRE", "Q LSTU"])
        lines.extend(f"Q P{p} {k}" for p in (1, 2) for k in ("POS WRT /*", "DIR WRT /*", "BORE", "CONN"))
    return ("\n".join([*lines, f"$P READ-END {token}", "ALPHA LOG END", "FINISH"]) + "\n").encode("ascii")


def stamp(data, db, n):
    page = descriptor(data, db)
    head = session(data, page, n)
    return session_page(
        data[page * PAGE : (page + 1) * PAGE], n, page, head["previous_page"], head["end_page"]
    )


def expected_x5(n, aligned):
    turned = aligned and n == 246
    fields = dict(
        NAME=NAME,
        DESC="unset" if n == 243 else "V2-REOPENED" if n == 248 else EXPECTED_DESC,
        HPOS=HEAD,
        TPOS=ALIGNED_TAIL if turned else ORIGINAL_TAIL if n >= 245 else [12000, 9341.29, -4004.8],
        HDIR=[1, 0, 0],
        TDIR=[0, -1, 0] if turned else [-1, 0, 0],
        HBOR=65,
        TBOR=65,
        HCON="FBD",
        TCON="FBD",
        HREF="0/0",
        TREF="0/0",
        HSTU="13245/838807",
        MEMBERS=[ELBOW] if n == 246 else [],
    )
    result = {X5: fields}
    if n == 246:
        result[ELBOW] = dict(
            NAME=ELBOW_NAME_X5,
            POS=[10800, 9341.29, -4004.8],
            ORI=[0, 0, 0],
            ARRI=1,
            LEAV=2,
            SPRE="13245/838941",
            LSTU="13245/838807",
            P1_POS=INLET,
            P2_POS=OUTLET,
            P1_DIR=[-1, 0, 0],
            P2_DIR=[0, 1, 0],
            P1_BORE=65,
            P2_BORE=65,
        )
    return result


def parse_x5(raw, token, n, detail):
    lines = [" ".join(s.split()) for s in raw.decode("utf-8-sig").splitlines() if s.strip()]
    require(
        len(lines) >= 29
        and lines[0] == "READ-BEGIN " + token
        and lines[-1] == "READ-END " + token
        and lines[1] == "Number ProjAMS"
        and lines[5:10]
        == ["ID ProjAMS", "MDB: /ALL", "BRANCH " + NAME, "Ref =" + X5, "Db MASTER/DESIGN, number 7999"]
        and lines[10:12] == [f"Last saved session number {n}", f"Session {n}:"]
        and not any(re.search(r"^\(\d+,\d+\)|PML-ERR", v, re.I) for v in lines),
        "invalid branch readback",
    )
    verify_stamp(lines[12], detail, 7999)
    fields = {}
    for line, (key, label, parse) in zip(
        lines[13:26],
        [
            ("NAME", "Name", str),
            ("DESC", "Description", str),
            ("HPOS", "Hposition", xyz),
            ("TPOS", "Tposition", xyz),
            ("HDIR", "Hdirection", direction),
            ("TDIR", "Tdirection", direction),
            ("HBOR", "Hbore", number_mm),
            ("TBOR", "Tbore", number_mm),
            ("HCON", "Hconnect", str),
            ("TCON", "Tconnect", str),
            ("HREF", "Href", lambda v: "0/0" if v == "Nulref" else v),
            ("TREF", "Tref", lambda v: "0/0" if v == "Nulref" else v),
            ("HSTU", "Hstube", lambda v: "13245/838807" if v == TUBE_NAME else v),
        ],
        strict=True,
    ):
        name, value = line.split(" ", 1)
        require(name == label, "missing or reordered X5 field " + label)
        fields[key] = parse(value)
    require(
        lines[2].startswith("Name ")
        and lines[3].startswith("Description ")
        and lines[4].startswith("Message "),
        "invalid AMS heading",
    )
    require(lines.count("CE-BEGIN") == lines.count("CE-END") == 1, "invalid CE delimiters")
    lo, hi = lines.index("CE-BEGIN"), lines.index("CE-END")
    members = lines[26:lo]
    require(
        members in (["Members unset"], ["Members", "1 ELBO 1 " + ELBOW_NAME_X5]),
        "unexpected X5 member list",
    )
    fields["MEMBERS"] = [] if len(members) == 1 else [ELBOW]
    observed = {X5: fields}
    ce = [
        s
        for s in lines[lo + 1 : hi]
        if not re.fullmatch(r"Date \d{1,2} [A-Za-z]{3} \d{4} Time \d\d:\d\d", s)
    ]
    expected = ["BRANCH " + NAME, "A 10 HEAD REFERENCE NOT SET", "B 10 TAIL REFERENCE NOT SET"]
    if n != 246:
        expected.append("C540 THIS BRANCH HAS NO COMPONENTS")
    expected.append("END")
    require(ce and ce[-1] == "END" and [v for v in ce if v in expected] == expected, "incomplete CE check")
    extra = [v for v in ce if v not in expected]
    suffix = lines[hi + 1 : -1]
    if n == 246:
        require(
            len(suffix) == 16 and suffix[:2] == ["ELBOW " + ELBOW_NAME_X5, "Ref =" + ELBOW],
            "wrong X5 elbow",
        )
        labels, vals = zip(*(s.split(" ", 1) for s in suffix[2:]))
        require(
            labels
            == (
                "Position",
                "Orientation",
                "Arrive",
                "Leave",
                "Spref",
                "Lstube",
                *(("Pposition", "Pdirection", "Ppbore", "Ppconnect") * 2),
            ),
            "wrong P point sequence",
        )
        elbow = dict(
            NAME=ELBOW_NAME_X5,
            POS=xyz(vals[0]),
            ORI=[0, 0, 0] if vals[1] == "Y is N and Z is U" else vals[1],
            ARRI=int(vals[2]),
            LEAV=int(vals[3]),
            SPRE="13245/838941" if vals[4] == ELBOW_NAME else vals[4],
            LSTU="13245/838807" if vals[5] == TUBE_NAME else vals[5],
        )
        for i in (1, 2):
            j = 6 + (i - 1) * 4
            elbow[f"P{i}_POS"] = xyz(vals[j])
            elbow[f"P{i}_DIR"] = direction(vals[j + 1])
            elbow[f"P{i}_BORE"] = number_mm(vals[j + 2])
            require(vals[j + 3] == "BWD", "wrong port connection")
        observed[ELBOW] = elbow
    else:
        require(not suffix, "unexpected post-CE text")
    return observed, extra


def extract(args, path, n, ref):
    value = cli.query(
        args.reader, "extract", "--db", path, "--schema", args.schema, "--refno", ref, "--session", n
    )
    require(
        value["refno"]["display"] == ref and value["selected_session_number"] == n, "unrelated extraction"
    )
    return obj(
        (v["name"], v["value"])
        for v in value["attributes"]
        if v["name"]
        in (
            "NAME",
            "DESC",
            "HPOS",
            "TPOS",
            "HDIR",
            "TDIR",
            "HBOR",
            "TBOR",
            "HCON",
            "TCON",
            "HREF",
            "TREF",
            "HSTU",
            "CACHID",
            "ARRI",
            "LEAV",
            "SPRE",
            "LSTU",
            "POS",
            "ORI",
        )
    )


def disk_x5(args, project, n, aligned, physical):
    path = project / DB
    fields = extract(args, path, n, X5)
    require(fields.pop("CACHID") == physical["cache"], "cache identity mismatch")
    if fields["DESC"] == {"kind": "unset"}:
        fields["DESC"] = "unset"
    for k in ("HCON", "TCON"):
        fields[k] = fields[k]["text"]
    for k in ("HSTU", "HREF", "TREF"):
        fields[k] = fields[k]["display"]
    facts = cli.query(
        args.reader,
        "change-facts",
        "--db",
        path,
        "--schema",
        args.schema,
        "--base-session",
        n - 1,
        "--refnos",
        X5 + "," + ELBOW,
    )
    require(
        facts["session"] == n
        and facts["after"][X5]["lookup"] == X5
        and facts["after"][X5]["record"]["owner"] == "24383/66458",
        "wrong X5 name/owner",
    )
    fields["MEMBERS"] = facts["after"][X5]["record"]["members"]
    result = {X5: fields}
    check_head(dict(sesno=n, refno=X5, entries=physical["branch_map"]), n)
    keys = elbow_keys(dict(sesno=n, refno=ELBOW, entries=physical["elbow_map"]), n, aligned=aligned)
    geo = dict(keys=keys)
    if n == 246:
        elbow = facts["after"][ELBOW]
        require(elbow["record"]["owner"] == X5 and elbow["lookup"] == ELBOW, "unrelated elbow")
        attrs = dict(NAME=elbow["record"]["name"], **elbow["record"]["attrs"])
        cats = [
            x
            for k in (7000, 6890, 5052, 5053, 5054)
            for x in ("--catalogue", project / f"ams000/ams{k}_0001")
        ]
        member, owner = [
            cli.query(
                args.reader, "branch-geometry", "--db", path, "--schema", args.schema, "--refno", ref, *cats
            )
            for ref in (ELBOW, X5)
        ]
        legs = measure_legs(fields, member, owner, catalogue=True)
        require(legs["head"].connected and legs["head"].holds, "bad inlet")
        tube = legs["tube"]
        geo.update(
            connected=tube.connected, holds=tube.holds, along_mm=tube.along_mm, lateral_mm=tube.lateral_mm
        )
        for p in member["p_points"]:
            prefix = f"P{p['number']}_"
            for k, f in [("DIR", "direction"), ("POS", "position_mm"), ("BORE", "bore_mm")]:
                attrs[prefix + k] = p[f]
        result[ELBOW] = attrs
    else:
        require(facts["after"][ELBOW]["record"] is None and not keys, "elbow still present")
    return result, geo


def compare_three(expected, disk, pml):
    comparisons = compare(expected, pml)
    for row in comparisons:
        field = row["field"]
        actual = disk[row["refno"]][field]
        row["disk"] = actual
        row["matched"] = (
            row["matched"] and equal(row["expected"], actual, field) and equal(row["actual"], actual, field)
        )
    return comparisons


def x5_result(n, aligned, raw, token, detail, disk, geo):
    observed, extra = parse_x5(raw, token, n, detail)
    fields = compare_three(expected_x5(n, aligned), disk, observed)
    negative = n == 246 and not aligned
    if negative:
        ok = (
            not geo["connected"]
            and not geo["holds"]
            and math.isclose(geo["lateral_mm"], 2200, rel_tol=0, abs_tol=1e-5)
            and geo["keys"] == [0]
            and extra == ["ELBOW 1 " + ELBOW_NAME_X5, "E710 BAD LEAVE GEOMETRY"]
        )
    elif n == 246:
        ok = (
            not extra
            and geo["connected"]
            and geo["holds"]
            and geo["keys"] == [0, 1]
            and abs(geo["along_mm"] - 2105) < 1e-5
        )
    else:
        ok = not extra and not geo["keys"]
    matched = all(r["matched"] for r in fields)
    return dict(
        comparisons=fields,
        geometry=geo,
        ce_extra=extra,
        negative=negative,
        ce=1,
        matched=matched,
        control_ok=ok and matched,
        engineering=ok and matched and not negative,
    )


def move_expected(ev, lift):
    from copy import deepcopy

    records = deepcopy(ev["expected"])
    for ref, field in [
        (BRANCH_ID, "TPOS"),
        (BENDS[-1], "POS"),
        (BENDS[-1], "P1_POS"),
        (BENDS[-1], "P2_POS"),
        ("24381/57801", "P1_POS"),
    ]:
        records[ref][field][2] += lift
    records[EQUIPMENT] = dict(POS=[596.16, -9475.14, -5111 + lift])
    return records


def move_views(args, project, ev, lift, heads):
    expected = move_expected(ev, lift)
    facts = {}
    for db, path in DESIGN.items():
        refs = [ref for ref in expected if reference_dbno(ref) == int(db)]
        facts[db] = cli.query(
            args.reader,
            "change-facts",
            "--db",
            project / path,
            "--schema",
            args.schema,
            "--base-session",
            heads[db] - 1,
            "--refnos",
            ",".join(refs),
        )
        require(facts[db]["session"] == heads[db], "stale move snapshot")
    spec = cli.read_specs(args.reader, project / DESIGN["8000"], args.schema, heads["8000"])
    points = cli.query(
        regular(args.bin / "pml_points.exe"),
        project.parent,
        args.schema,
        *(r for r, v in expected.items() if "P1_POS" in v),
    )
    return cli.check_views(expected, facts, points, spec)


def move_result(raw, token, ev, lift, heads, details, disk):
    lines = raw.decode("utf-8-sig").splitlines()
    require(lines.count("MOVED-EQUIPMENT") == 1, "missing equipment query")
    i = lines.index("MOVED-EQUIPMENT")
    require(
        lines[i + 1 : i + 3] == ["EQUIPMENT /-RX-CCV-002ZK", "Ref =" + EQUIPMENT]
        and lines[i + 3].startswith("Position ")
        and lines[i + 4] == "CHECK-BEGIN",
        "wrong moved object",
    )
    observed = parse_log(
        ("\n".join(lines[:i] + lines[i + 4 :]) + "\n").encode(), "create", token, heads, details
    )
    observed[EQUIPMENT] = dict(POS=xyz(lines[i + 3][9:]))
    fields = compare_three(move_expected(ev, lift), disk, observed)
    ok = all(r["matched"] for r in fields)
    return dict(comparisons=fields, negative=False, matched=ok, control_ok=ok, engineering=ok, ce=3)


def reopen(args, project, out, n, files):
    """Only the isolated query root is writable by Design; no SAVEWORK in this macro."""
    require(
        tty.design_idle()
        and project.parent.parent == Path(os.environ["TEMP"])
        and project.parent.name.startswith("e3dio-pml-"),
        "not idle or not a private TTY root",
    )
    token = secrets.token_hex(16)
    stage = cli.fresh(project.parent / ("read-" + token))
    body = read_program(stage, token, n)
    require(b"SAVEWORK" not in body.upper(), "unsafe query")
    program = stage / "run.mac"
    with program.open("xb") as f:
        f.write(body)
    before = {k: identity(project / k) for k in files}
    hashes = {k: digest(project / k) for k in files}
    try:
        with tty.query_inputs(args.source, project, _diagnostic_db=DB if n < 1000 else None):
            pid = tty.launch(args.install, args.entry, project, program, body, args.host)
    finally:
        for name in ("run.mac", "driver.json", "attributes.log"):
            if (stage / name).is_file():
                with (out / name).open("xb") as f:
                    f.write(regular(stage / name).read_bytes())
    override = regular(project.parent / "custom_evars.bat")
    require(tty.design_idle() and override.read_bytes() == tty.CUSTOM_EVARS, "unfinished read")
    override.unlink()
    after = {k: identity(project / k) for k in files}
    check_read(before, after)
    raw = regular(out / "attributes.log").read_bytes()
    return dict(token=token, pid=pid, log_sha256=sha(raw), before=before, after=after, sha256=hashes), raw


def check_read(before, after):
    require(before.keys() == after.keys(), "missing query participant")
    for key, item in before.items():
        newer = after[key]
        require(
            newer["sha256_except_expng"] == item["sha256_except_expng"]
            and type(newer["expng"]) is type(item["expng"]) is int
            and 0 <= item["expng"] <= newer["expng"] < 2**32,
            "query changed database",
        )


def install_bytes(project, name, data):
    require(
        project.parent.parent == Path(os.environ["TEMP"])
        and project.parent.name.startswith("e3dio-pml-")
        and name in (*DESIGN.values(), DB, "ams000/amssys", tty.COMMUNICATION)
        and tty.design_idle(),
        "not a private query participant",
    )
    path = regular(project / name)
    path.unlink()
    with path.open("xb") as stream:
        stream.write(data)
    require(digest(path) == sha(data), "query input copy mismatch")


def observation(args, project, ev, folder, loc, data, physical, *, capture, seen):
    """Compare each B-side snapshot to disk facts and a separate Design log."""
    name, db, n, lift, key, mode = loc
    args.reader = regular(args.bin / "e3d-descriptor.exe")
    out = cli.fresh(folder / "read") if capture else cli.local(folder / "read")
    expected = {k: sha(v) for k, v in data.items()}
    for path, buf in data.items():
        install_bytes(project, path, buf)
    if db == 7999:
        detail = stamp(data[DB], 7999, n)
        disk, geo = disk_x5(args, project, n, mode == "aligned", physical)
    else:
        heads = {k: ev["sessions"][k] + 1 + (50, 100, 25, 0).index(lift) for k in DESIGN}
        details = {k: stamp(data[path], int(k), heads[k]) for k, path in DESIGN.items()}
        disk = move_views(args, project, ev, lift, heads)
        n = heads["8000"]
    require({k: digest(project / k) for k in data} == expected, "reader changed a snapshot")
    if capture:
        for path in ("ams000/amssys", tty.COMMUNICATION):
            seed = cli.local(args.source / path).read_bytes()
            require(
                sha(seed) == cli.load(regular(args.bundle / "source.json"))[path],
                "changed query dependency",
            )
            install_bytes(project, path, seed)
        meta, raw = reopen(args, project, out, n, data.keys())
    else:
        from verify_managed_drift import check_driver

        saved = cli.load(regular(out / "result.json"))
        meta = saved["capture"]
        token, stage, raw = check_driver(out, meta, seen)
        require(
            regular(out / "run.mac").read_bytes() == read_program(stage, token, n),
            "changed read-only macro",
        )
        check_read(meta["before"], meta["after"])
        require(meta["before"] == {k: identity(project / k) for k in data}, "wrong pre-query file")
    require(meta["sha256"] == expected, "read of a different database")
    if db == 7999:
        result = x5_result(n, mode == "aligned", raw, meta["token"], detail, disk, geo)
    else:
        result = move_result(raw, meta["token"], ev, lift, heads, details, disk)
    item = dict(capture=meta, case=name, **result)
    if capture:
        cli.save(out / "result.json", item)
    else:
        from verify_managed_drift import same

        same(item, saved, "inconsistent readback result")
    return dict(
        case=name,
        pid=meta["pid"],
        fields=len(result["comparisons"]),
        ce=result["ce"],
        matched=result["matched"],
        control_ok=result["control_ok"],
        engineering=result["engineering"],
        negative=result["negative"],
        result_sha256=digest(out / "result.json"),
    )


def read_chain(root, args, data, checked, seen, *, capture):
    from check_managed_drift import private, X5 as path
    from verify_managed_drift import pairs

    cases, pins = cli.disk_inputs(args.bundle, "create")
    ev = cases["create"]
    results = []
    with private(args, pins, ev) as project:
        for loc, row, diff, states in pairs(root, data, checked, args):
            name, db, n, lift, key, mode = loc
            if db == 8000:
                moved = {DESIGN["8000"]: states[1]}
                continue
            if db == 7997:
                moved[DESIGN["7997"]] = states[1]
                files = moved
                physical = None
            else:
                files = {path: states[1]}
                physical = cli.load(regular(root / name / "layout-7999.json"))["b"]
            result = observation(
                args, project, ev, root / name, loc, files, physical, capture=capture, seen=seen
            )
            results.append(result)
            if capture:
                print("reopen", name, result["fields"], result["matched"], result["control_ok"], flush=True)
    return results
