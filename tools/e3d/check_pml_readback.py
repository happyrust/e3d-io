"""Reopen one AMS equipment-pipe write and prepare or check a read-only PML capture."""

import argparse
from contextlib import ExitStack
import hashlib
import json
import os
import shutil
import tempfile
import zipfile
import zlib
from pathlib import Path
import re
import secrets
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "mission"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_write_readiness import (
    check_project,
    database,
    digest,
    local,
    regular,
    RUNTIMES,
    launch_check,
    check_windows,
    design_idle,
    windows_state,
)
from pml_probe import guarded_probe, inspect_probe, preflight_choice, query
import pml_managed as managed
from pml_report import audit_html
from pml_session import committed_sessions
from pml_snapshot import DBS, DESIGN, FILES, identity, inventory, pack, rebuild, workspace
from pml_route import (
    AMS_SYS,
    ORDER,
    BENDS,
    BRANCH_ID,
    CASES,
    PIPE_ID,
    ZONE,
    compare,
    macro,
    route,
    scenario,
)
from write_evidence import load, obj, require, reference_dbno
from pml_return import (
    audit_return,
    summarize,
    pack_return,
    returned_files,
    checked_capture,
    file_map,
    keep_preflight,
    receipt,
    check_states as check_states,
    verify_log,
    PREFLIGHT,
)


def save(path, value):
    with path.open("x", encoding="utf8", newline="\n") as dest:
        json.dump(value, dest, indent=2, ensure_ascii=False, allow_nan=False)
        dest.write("\n")


def check_views(expected, facts, points, specs):
    """Use the actual names, owners, ordered members, references and coordinates."""
    result = {}
    require(set(specs) == {PIPE_ID, BRANCH_ID}, "missing or unexpected specification")
    for ref in expected:
        row = facts[str(reference_dbno(ref))]["after"][ref]
        record = row["record"]
        require(record is not None, f"missing record {ref}")
        if "NAME" in expected[ref]:
            require(row["lookup"] == ref, f"wrong name index for {ref}")
        got = dict(
            TYPE=record["type"],
            OWNER=record["owner"],
            NAME=record["name"],
            MEMBERS=record["members"],
            **record["attrs"],
        )
        for name in ("HCON", "TCON"):
            if name in got:
                got[name] = got[name]["text"]
        if ref in specs:
            got["PSPE"] = specs[ref]
        result[ref] = got
    expected_ports = {(r, i) for r, fields in expected.items() for i in (1, 2) if f"P{i}_POS" in fields}
    for point in points:
        ref, n = point["refno"], point["number"]
        require(type(n) is int and (ref, n) in expected_ports, "duplicate or unplanned P point")
        expected_ports.remove((ref, n))
        require(
            point["session"] == facts[str(reference_dbno(ref))]["session"]
            and point["noun"] == result[ref]["TYPE"],
            "port from a different session or object",
        )
        for k, attr in (
            ("POS", "position_mm"),
            ("DIR", "direction"),
            ("BORE", "bore_mm"),
            ("CON", "connection"),
        ):
            result[ref][f"P{n}_{k}"] = point[attr]
    require(not expected_ports, "incomplete port readback")
    return result


SOURCES = (
    "recovery.json",
    "operation.json",
    "ports.json",
    "specs.json",
    "db-7997.json",
    "db-8000.json",
    "readback.mac.in",
)
HERE = Path(__file__).resolve().parent
FIXTURE = HERE / "pipe_equipment.json"


def expectations(case, ops):
    spec = load(regular(FIXTURE))
    _, _, _, change = scenario(case)
    requested = change or spec
    require(
        json.dumps(ops, sort_keys=True, allow_nan=False)
        == json.dumps(requested, sort_keys=True, allow_nan=False),
        "operation does not match requested scenario",
    )
    return route(case, spec)


def legacy_proof(proof, case):
    require(
        proof["status"] == "verified"
        and proof["replay_allowed"] is False
        and proof["journal_format"] == "project/3"
        and proof["one_way"] == []
        and [d["dbno"] for d in proof["databases"]] == [8000, 7997],
        "wrong recovery proof",
    )
    _, targets, _, edit = scenario(case)
    linked = {(BRANCH_ID, "HREF"): targets[0], (BRANCH_ID, "TREF"): targets[1]}
    if edit:
        linked.update({(edit["new"], "CREF"): BRANCH_ID, (edit["expected_old"], "CREF"): None})
    else:
        linked.update({(ref, "CREF"): BRANCH_ID for ref in targets})
    require(
        len(proof["connections"]) == len(linked)
        and {
            (c["refno"], c["attribute"]): c["actual"]
            for c in proof["connections"]
            if c["actual"] == c["expected"]
        }
        == linked,
        "wrong recovery connections",
    )
    if case == "create":
        require(proof["hierarchy"]["status"] == "matched", "unverified hierarchy")
    else:
        checked = proof["reconnect_checks"]
        require(
            checked["issues"] == []
            and all(
                checked[k] == "matched"
                for k in (
                    "catalogue",
                    "geometry",
                    "history",
                    "port_geometry",
                    "publication",
                    "references",
                    "spatial",
                )
            ),
            "unverified reconnect",
        )
    return proof["databases"]


def verify_facts(expected, case, facts, participants, hashes):
    for item in participants:
        n = item["dbno"]
        key = str(n)
        ids = {r for r in expected if reference_dbno(r) == n}
        if n == 8000:
            ids.add(ZONE)
        f = facts[key]
        require(
            item["state"] == "published"
            and item["publication_confirmed"] is True
            and item["actual_sha256"] == hashes[key] == f["sha256"]
            and f["session"] == item["actual"] == item["previous"] + 1
            and f["base_session"] == item["previous"]
            and f["format"] == "change-facts/1"
            and f["dbno"] == n
            and set(f["after"]) == set(f["before"]) == ids,
            f"wrong database or session for {key}",
        )
    design = facts["8000"]
    zone = design["after"][ZONE]["record"]
    old = design["before"][ZONE]["record"]
    require(zone["name"] == "/1RX03-MSUP" and zone["members"].count(PIPE_ID) == 1, "wrong parent zone")
    peer = facts["7997"]
    for ref, before in peer["before"].items():
        after = peer["after"][ref]
        require(
            before["entries"] == after["entries"]
            and all(before["record"]["attrs"][k] == after["record"]["attrs"][k] for k in ("POS", "ORI")),
            f"nozzle geometry changed: {ref}",
        )
    if case == "create":
        require(
            all(design["before"][ref]["record"] is None for ref in (PIPE_ID, BRANCH_ID, *BENDS))
            and PIPE_ID not in old["members"]
            and [x for x in zone["members"] if x != PIPE_ID] == old["members"]
            and all(v["record"]["attrs"]["CREF"] is None for v in peer["before"].values()),
            "not a fresh pipe creation",
        )
    else:
        edit = scenario(case)[3]
        attr = "HREF" if edit["end"] == "head" else "TREF"
        original = design["before"][BRANCH_ID]["record"]["attrs"]
        fixed = "TREF" if attr == "HREF" else "HREF"
        require(
            old == zone
            and original[attr] == edit["expected_old"]
            and original[fixed] == expected[BRANCH_ID][fixed]
            and all(
                v["record"]["attrs"]["CREF"] == (None if ref == edit["new"] else BRANCH_ID)
                for ref, v in peer["before"].items()
            ),
            "wrong prior nozzle or branch connection",
        )
    for ref in (BRANCH_ID, *BENDS):
        entries = design["after"][ref]["entries"]
        require(all(len(v) == 11 and f"{v[1]}/{v[2]}" == ref for v in entries), "bad spatial entry")
        require(
            sorted(v[3] for v in entries) == ([1] if ref == BRANCH_ID else [0, 1]),
            f"wrong SPAMAP keys on {ref}",
        )


def read_specs(reader, db, schema, session):
    specs = {}
    for ref in (PIPE_ID, BRANCH_ID):
        element = query(
            reader, "extract", "--refno", ref, "--db", db, "--schema", schema, "--session", session
        )
        require(
            element["selected_session_number"] == session and element["refno"]["display"] == ref,
            "wrong extracted object",
        )
        (spec,) = [v["value"]["display"] for v in element["attributes"] if v["name"] == "PSPE"]
        specs[ref] = spec
    return specs


def evidence_rows(out, proof, case, operation):
    if proof["journal_format"] == managed.PROTOCOL:
        entries, extra = managed.normalize(out, proof, case, operation)
        return [
            {
                **v,
                "state": row["state"],
                "publication_confirmed": row["publication_confirmed"],
                "actual_sha256": row["sha256"],
                "actual": row["session"],
            }
            for v, row in zip(entries, proof["databases"], strict=True)
        ], extra
    return legacy_proof(proof, case), {}


def inspect_disk(project, binary, schema, journal, case, out, ops):
    check_project(project)
    reader = regular(binary / "e3d-descriptor.exe")
    ports = regular(binary / "pml_points.exe")
    pins = {p: digest(p) for p in (reader, ports, journal, FIXTURE, ops)}
    operation = load(regular(ops))
    expected = expectations(case, operation)
    proof = query(
        reader, "verify-recovery", "--root", project.parent, "--schema", schema, "--journal", journal
    )
    require(
        proof["status"] == "verified"
        and proof["replay_allowed"] is False
        and [d["dbno"] for d in proof["databases"]] == [8000, 7997],
        "unverified or unexpected write set",
    )
    save(out / "recovery.json", proof)
    save(out / "operation.json", operation)
    with (out / "journal.jsonl").open("xb") as f:
        f.write(regular(journal).read_bytes())
    participants, _ = evidence_rows(out, proof, case, operation)
    dbs, facts, hashes = {}, {}, {}
    for item in participants:
        n = item["dbno"]
        key = str(n)
        db = regular(project / "ams000" / f"ams{n}_0001")
        dbs[key] = db
        hashes[key] = digest(db)
        require(
            item["state"] == "published"
            and item["publication_confirmed"] is True
            and item["actual_sha256"] == hashes[key],
            "journal does not match the selected file",
        )
        ids = [r for r in expected if reference_dbno(r) == n]
        if n == 8000:
            ids.append(ZONE)
        fact = query(
            reader,
            "change-facts",
            "--db",
            db,
            "--schema",
            schema,
            "--base-session",
            item["previous"],
            "--refnos",
            ",".join(ids),
        )
        require(Path(fact["db"]) == db, "read a different physical database")
        facts[key] = fact
        save(out / f"db-{n}.json", fact)
    design = facts["8000"]
    verify_facts(expected, case, facts, participants, hashes)
    specs = read_specs(reader, dbs["8000"], schema, design["session"])
    selected = [ref for ref, row in expected.items() if "P1_POS" in row]
    points = query(ports, project.parent, schema, *selected)
    save(out / "ports.json", points)
    save(out / "specs.json", specs)
    check_project(project)
    state = {k: identity(v) for k, v in dbs.items()}
    require(
        all(digest(p) == hashes[k] for k, p in dbs.items())
        and all(digest(p) == h for p, h in pins.items()),
        "inputs changed during readback",
    )

    for key, name in DESIGN.items():
        head = database(project / name, int(key))
        require(
            head["session"] == facts[key]["session"] and head["sha256"] == hashes[key], "stale database"
        )
    return seal(out, case, project, pins[reader], pins[ports], pins[FIXTURE], pins[journal], state)


def validate_journal(out, proof, case, facts):
    rows = [
        json.loads(line, object_pairs_hook=obj)
        for line in regular(out / "journal.jsonl").read_bytes().splitlines()
    ]
    phases = ["project_prepared", "project_staged", "publishing", "published", "publishing", "published"]
    previous = ""
    for n, (row, phase) in enumerate(zip(rows, phases, strict=True)):
        item = row["item"]
        encoded = json.dumps(
            item, ensure_ascii=False, separators=(",", ":"), sort_keys=True, allow_nan=False
        ).encode()
        require(
            type(item["sequence"]) is int
            and item["sequence"] == n
            and item["phase"] == phase
            and item["previous"] == previous
            and hashlib.sha256(encoded).hexdigest() == row["digest"],
            "broken project journal chain",
        )
        if n >= 2:
            require(item["data"]["dbno"] == (8000 if n < 4 else 7997), "wrong publication order")
        previous = row["digest"]
    prepared, staged = [r["item"] for r in rows[:2]]
    for base, end, result in zip(
        prepared["data"]["databases"], staged["data"]["databases"], proof["databases"], strict=True
    ):
        key = str(base["dbno"])
        require(
            base["path"] == end["path"] == facts[key]["db"]
            and base["dbno"] == end["dbno"] == result["dbno"]
            and base["before_sha256"] == result["before_sha256"]
            and base["previous"] == end["previous"] == result["previous"]
            and end["expected"]["session"] == result["actual"],
            "unrelated database in journal",
        )
    if case != "create":
        change = staged["data"]["reconnect"]["change"]
        edit = scenario(case)[3]
        require(
            (change["end"], change["old_nozzle"], change["new_nozzle"])
            == (edit["end"], edit["expected_old"], edit["new"]),
            "wrong journal operation",
        )
    return prepared, staged


def read_views(out, case, project=None):
    operation = load(regular(out / "operation.json"))
    expected = expectations(case, operation)
    facts = {k: load(regular(out / f"db-{k}.json")) for k in DBS}
    proof = load(regular(out / "recovery.json"))
    hashes = {k: f["sha256"] for k, f in facts.items()}
    participants, provenance = evidence_rows(out, proof, case, operation)
    if provenance:
        managed.check_links(expected, facts)
        for item in participants:
            require(
                managed.plain_path(facts[str(item["dbno"])]["db"]) == managed.plain_path(item["path"]),
                "different physical database in managed facts",
            )
        entries = participants
    else:
        prepared, staged = validate_journal(out, proof, case, facts)
        require(
            prepared["data"]["format"] == "project/3"
            and prepared["data"]["operation_id"] == proof["operation_id"]
            and staged["data"]["branch"] == BRANCH_ID
            and staged["data"]["parent_pipe"] == PIPE_ID
            and staged["data"]["kind"]
            == prepared["data"]["kind"]
            == ("create_pipe" if case == "create" else "reconnect_nozzle")
            and {str(v["dbno"]): v["expected"]["sha256"] for v in staged["data"]["databases"]} == hashes,
            "journal does not describe the measured write",
        )
        entries = staged["data"]["databases"]
    verify_facts(expected, case, facts, participants, hashes)
    records = check_views(
        expected, facts, load(regular(out / "ports.json")), load(regular(out / "specs.json"))
    )
    rows = compare(expected, records)
    details = dict(provenance)
    if project is not None or os.path.lexists(out / "post-write.zip"):
        details["session_details"] = committed_sessions(
            out, entries, proof["operation_id"], hashes, project
        )
    if provenance:
        for meta in details["session_details"].values():
            require(
                {k: meta[k] for k in ("user", "comment")} == provenance["requested_session"],
                "managed session does not match plan",
            )
    return dict(
        **details,
        operation_id=proof["operation_id"],
        databases=hashes,
        sessions={k: d["session"] for k, d in facts.items()},
        expected=expected,
        records=records,
        comparisons=rows,
        disk="PASS" if all(r["matched"] for r in rows) else "FAIL",
    )


def seal(out, case, project, reader, ports, fixture, journal, state):
    require(digest(out / "journal.jsonl") == journal, "journal changed during recording")
    token = secrets.token_hex(16)
    with (out / "readback.mac.in").open("xb") as f:
        f.write(macro(case, token).encode("ascii"))
    measured = read_views(out, case, project)
    version = 2 if measured.get("protocol") == managed.PROTOCOL else 1
    names = SOURCES + (managed.SOURCES if version == 2 else ())
    payload = dict(
        format=f"equipment-readback/{version}",
        scope="LOCAL_ONLY",
        case=case,
        token=token,
        journal_sha256=journal,
        reader_sha256=reader,
        points_sha256=ports,
        fixture_sha256=fixture,
        project=str(project),
        state=state,
        sources={name: digest(out / name) for name in names},
        pml="NOT_RUN",
        production_accepted=False,
        replay_allowed=False,
        **measured,
    )
    save(out / "readback.json", payload)
    return payload


def confirmed(out):
    evidence = load(regular(out / "readback.json"))
    case, token = evidence["case"], evidence["token"]
    is_managed = evidence.get("protocol") == managed.PROTOCOL
    names = SOURCES + (managed.SOURCES if is_managed else ())
    require(
        evidence["format"] == ("equipment-readback/2" if is_managed else "equipment-readback/1")
        and set(evidence["sources"]) == set(names)
        and (is_managed or "protocol" not in evidence)
        and evidence["disk"] == "PASS"
        and evidence["scope"] == "LOCAL_ONLY"
        and evidence["pml"] == "NOT_RUN"
        and evidence["production_accepted"] is False
        and evidence["replay_allowed"] is False
        and evidence["fixture_sha256"] == digest(FIXTURE)
        and digest(out / "journal.jsonl") == evidence["journal_sha256"]
        and regular(out / "readback.mac.in").read_bytes() == macro(case, token).encode("ascii"),
        "wrong disk evidence",
    )
    for name in names:
        require(digest(out / name) == evidence["sources"][name], f"changed {name}")
    measured = read_views(out, case)
    require(measured.get("protocol") == evidence.get("protocol"), "inconsistent evidence protocol")
    for name, value in measured.items():
        # A legacy readback/1 may lack these fields. Only derive them from the verified append.
        if not is_managed and name == "session_details" and name not in evidence:
            evidence[name] = value
        require(
            json.dumps(evidence[name], sort_keys=True, allow_nan=False)
            == json.dumps(value, sort_keys=True, allow_nan=False),
            f"inconsistent disk field: {name}",
        )
    return evidence


def safe_environment():
    if os.name != "nt":
        return
    tmp = local(Path(os.environ["TEMP"]))
    require(
        tmp.is_dir()
        and all(local(Path(os.environ[k])) == tmp for k in ("TMP", "TMPDIR"))
        and Path(tempfile.gettempdir()) == tmp,
        "use one isolated temporary folder",
    )
    for name in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"):
        require(local(Path(os.environ[name])).is_dir(), f"missing isolated {name}")


def fresh(path, *protected):
    local(path.parent)
    require(
        path.is_absolute()
        and path.name not in ("", ".", "..")
        and not any(c in path.name for c in ":*?")
        and path.name.rstrip(". ") == path.name
        and all(not path.is_relative_to(p) for p in protected),
        "choose an independent new output directory",
    )
    path.mkdir()
    return local(path)


def render(case, token, folder):
    require(
        re.fullmatch(r"(?:[D-Z]:)?/[A-Za-z0-9 _./-]+", folder.as_posix(), re.I | re.ASCII)
        and ".." not in folder.parts,
        "unsafe PML output path",
    )
    return macro(case, token).replace("@DIR@", folder.as_posix())


def describe(data):
    failed = [item for item in data["comparisons"] if not item["matched"]]
    print(
        json.dumps(
            dict(
                case=data["case"],
                sessions=data["sessions"],
                fields=len(data["comparisons"]),
                disk=data.get("disk"),
                pml=data["pml"],
                comparison=data.get("comparison"),
                mismatches=failed,
            ),
            ensure_ascii=False,
            allow_nan=False,
        )
    )
    return 1 if failed else 0


def disk(args):
    project = local(args.project)
    local(args.schema)
    out = fresh(args.out, project, args.source or project, args.bin, args.schema)
    data = inspect_disk(project, args.bin, args.schema, args.journal, args.case, out, args.ops)
    if data["disk"] == "PASS":
        with (out / "readback.mac").open("xb") as macro_file:
            macro_file.write(render(args.case, data["token"], out).encode("ascii"))
        if args.source:
            baseline = inventory(args.source)
            require(
                all(
                    digest(project / name) == value
                    for name, value in baseline.items()
                    if name not in DESIGN.values()
                ),
                "changed dependencies in the working copy",
            )
            manifest = out.parent / "source.json"
            if os.path.lexists(manifest):
                require(load(regular(manifest)) == baseline, "changed baseline in existing bundle")
            else:
                save(manifest, baseline)
            pack(args.source, project, data, out / "post-write.zip")
            require(inventory(args.source) == baseline, "baseline changed while packaging")
    return describe(data)


def manual(args):
    data = confirmed(local(args.evidence))
    raw = regular(args.log).read_bytes()
    response = verify_log(data, raw, data["token"])
    local(args.report.parent)
    require(":" not in args.report.name and args.report.name.endswith(".json"), "use a new JSON report")
    save(args.report, response)
    describe(response)
    # A supplied log is diagnostic, even if all expected fields are present.
    return 1 if response["comparison"] == "DIFFERENT" else 2


def verify_disk_again(project, binary, schema, evidence, folder):
    reader = regular(binary / "e3d-descriptor.exe")
    ports = regular(binary / "pml_points.exe")
    require(
        digest(reader) == evidence["reader_sha256"] and digest(ports) == evidence["points_sha256"],
        "use the readers recorded in this bundle",
    )
    facts = {}
    for key, name in DESIGN.items():
        ref = load(regular(folder / f"db-{key}.json"))
        f = query(
            reader,
            "change-facts",
            "--db",
            project / name,
            "--schema",
            schema,
            "--base-session",
            ref["base_session"],
            "--refnos",
            ",".join(ref["after"]),
        )
        require(
            Path(f["db"]) == project / name and f == {**ref, "db": f["db"]},
            f"changed disk records on {key}",
        )
        history = query(reader, "sessions", "--db", project / name)
        head = history["sessions"][0]
        require(
            Path(history["db"]) == project / name
            and history["db_num"] == int(key)
            and history["newest"] == head["sesno"] == evidence["sessions"][key]
            and {k: head[k] for k in ("date", "user", "comment")} == evidence["session_details"][key],
            f"{key}: reopened session differs from the committed page",
        )
        facts[key] = f
    specs = read_specs(reader, project / DESIGN["8000"], schema, evidence["sessions"]["8000"])
    selected = [ref for ref, row in evidence["expected"].items() if "P1_POS" in row]
    got = check_views(evidence["expected"], facts, query(ports, project.parent, schema, *selected), specs)
    require(got == evidence["records"], "changed P points or catalogue")
    check_project(project)
    for key, name in DESIGN.items():
        require(
            digest(project / name) == evidence["databases"][key]
            and identity(project / name) == evidence["state"][key],
            "changed disk before PML",
        )


def capture(args, project, evidence, out, runtime, runner_pin, preflight, token):
    require(
        os.environ["E3DIO_G1_RUNNER_SHA256"].lower() == runner_pin, "launcher review changed during capture"
    )
    host = launch_check(args.install, args.runner, runner_pin, project)
    require(
        host["runner_sha256"]
        not in {evidence["reader_sha256"], evidence["points_sha256"], digest(args.bin / "e3d-write.exe")},
        "CLI cannot be the guarded launcher",
    )
    require(host["runtime_files"] == runtime, "runtime changed between preflight and launch")
    require(file_map(args.preflight, PREFLIGHT) == preflight, "preflight changed before TTY")
    save(out / "launch.json", host)
    native = project.parent / ("read-" + token)
    expected = render(evidence["case"], token, native)
    require(not os.path.lexists(native), "reused TTY output")
    shell = shutil.which("pwsh.exe")
    require(shell and Path(shell).is_absolute(), "PowerShell 7 required")
    command = [
        shell,
        "-NoProfile",
        "-NonInteractive",
        "-File",
        str(HERE / "invoke_pml_readback.ps1"),
        "-Sandbox",
        str(project.parent),
        "-Bin",
        str(args.bin),
        "-Runner",
        str(args.runner),
        "-InstallDir",
        str(args.install),
        "-Preflight",
        str(args.preflight),
        "-PreflightProject",
        str(args.preflight_project),
        "-Case",
        evidence["case"],
        "-Token",
        token,
    ]
    with (out / "capture.log").open("xb") as log:
        proc = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, cwd=project.parent)
    for name in ("attributes.log", "tty.pid", "runtime.jsonl", "run.mac", "preflight-sha256.json"):
        if (native / name).exists():
            with (out / name).open("xb") as f:
                f.write(regular(native / name).read_bytes())
    require(proc.returncode == 0, f"TTY failed; inspect {out}")
    require(launch_check(args.install, args.runner, runner_pin, project) == host, "host changed during TTY")
    require(regular(out / "run.mac").read_text(encoding="ascii") == expected, "wrong PML program")
    require(file_map(args.preflight, PREFLIGHT) == preflight, "preflight changed during TTY")
    after = {k: identity(project / v) for k, v in DESIGN.items()}
    save(out / "states.json", dict(before=evidence["state"], after=after))
    return checked_capture(out, evidence, token, runtime, runner_pin, preflight)


def record_batch(out, results):
    save(out / "summary.json", summarize(results))


def disk_inputs(bundle, selection):
    cases = [selection] if selection else ORDER
    receipts = {case: confirmed(bundle / case) for case in cases}
    for case, ev in receipts.items():
        require(ev["case"] == case, "swapped cases")
        regular(bundle / case / "post-write.zip")
    pins = load(regular(bundle / "source.json"))
    require(pins.get("ams000/amssys") == AMS_SYS, "unverified AMS SYS; supply trusted fixture identity")
    if not selection:
        require(
            len({e["token"] for e in receipts.values()}) == len(cases)
            and len({e["operation_id"] for e in receipts.values()}) == len(cases),
            "reused invocation",
        )
        require(
            len({e["format"] for e in receipts.values()}) == 1
            and all(e.get("publication", "in-place") == "in-place" for e in receipts.values()),
            "mixed batch or copy in main sequence",
        )
        previous = {key: pins[name] for key, name in DESIGN.items()}
        for case, ev in receipts.items():
            proof = load(regular(bundle / case / "recovery.json"))
            require(
                (
                    ev["previous_hashes"]
                    if ev.get("protocol") == managed.PROTOCOL
                    else {str(row["dbno"]): row["before_sha256"] for row in proof["databases"]}
                )
                == previous,
                f"non-contiguous write at {case}",
            )
            previous = ev["databases"]
    return receipts, pins


def archived_sessions(bundle, selection):
    """Read the session stamps from a trusted bundle, never from the writer's report."""
    cases, _ = disk_inputs(local(bundle), selection)
    rows = [
        dict(
            case=case,
            operation_id=ev["operation_id"],
            dbno=int(key),
            session=ev["sessions"][key],
            **ev["session_details"][key],
        )
        for case, ev in cases.items()
        for key in DBS
    ]
    return dict(
        format="ams-archived-sessions/1",
        scope="ARCHIVED_APPEND_ONLY",
        native_started=False,
        pml="NOT_RUN",
        production_accepted=False,
        replay_allowed=False,
        complete_sequence=tuple(cases) == ORDER,
        sessions=rows,
    )


def audit(args):
    bundle = local(args.bundle)
    folder = local(args.capture)
    require(
        not bundle.is_relative_to(folder) and not folder.is_relative_to(bundle),
        "use a separate trusted evidence bundle",
    )
    cases, source = disk_inputs(bundle, args.case)
    with returned_files(folder, cases, args.receipt_sha256) as files:
        results = audit_return(
            files,
            cases,
            source,
            args.environment,
            args.runner_sha256,
            args.receipt_sha256,
            digest(bundle / "bin/e3d-write.exe"),
        )
    report = summarize(results)
    report.update(
        format="ams-pml-offline-audit/1",
        environment=args.environment,
        observed_pml=report["pml"],
        requested=list(cases),
        not_run=list(cases)[len(results) :],
        pml="NOT_RUN",
        native_started=False,
        receipt_sha256=args.receipt_sha256.lower(),
        replay_allowed=False,
        comparison="MATCH" if report["pml"] == "PASS" else "DIFFERENT",
    )
    for row in report["cases"]:
        row["observed_pml"] = row["pml"]
        row["pml"] = "NOT_RUN"
    out = fresh(args.out, folder, bundle)
    for r in results:
        save(
            out / (r["case"] + ".json"),
            dict(
                case=r["case"],
                sessions=r["sessions"],
                operation_id=r["operation_id"],
                session_details=r["session_details"],
                comparisons=r["comparisons"],
                comparison=r["comparison"],
                pml="NOT_RUN",
                production_accepted=False,
                scope="OFFLINE_AUDIT",
            ),
        )
    with (out / "index.html").open("x", encoding="utf8", newline="\n") as page:
        page.write(audit_html(report, results))
    save(out / "audit.json", report)
    print(json.dumps(report, ensure_ascii=False, allow_nan=False))
    return int(report["comparison"] != "MATCH")


def probe(args):
    source = local(args.source)
    bundle = local(args.bundle)
    local(args.bin)
    local(args.schema)
    receipts, pins = disk_inputs(bundle, "create")
    with workspace(source, pins, probe_only=True) as project:
        info = inspect_probe(project, args.bin, args.schema, receipts["create"]["reader_sha256"], pins)
    out = fresh(args.out, source, bundle, args.bin, args.schema)
    save(out / "probe.json", info)
    print(json.dumps(info, ensure_ascii=False))
    return 0


def batch(args):
    with ExitStack() as stack:
        return run_batch(args, stack)


def run_batch(args, stack):
    live = args.command == "capture"
    if live:
        choice = preflight_choice(
            args.auto_preflight, args.preflight, args.preflight_project, args.isolated_crash_reporting
        )
        args = argparse.Namespace(**vars(args))
    local(args.bin)
    local(args.schema)
    source = local(args.source)
    bundle = local(args.bundle)
    receipts, pins = disk_inputs(bundle, args.case)
    out = fresh(args.out, source, bundle, args.bin, args.schema)
    if live:
        require(os.name == "nt", "Windows Design TTY required")
        active, reports, dumps = windows_state()
        errors = check_windows(active, reports, dumps)
        runtime = {name: digest(args.install / name) for name in ("des.exe", "core.dll", "Core3D.dll")}
        if runtime not in RUNTIMES.values():
            errors["runtime"] = "unknown E3D 3.1 installation"
        if not os.getenv("E3DIO_G1_RUNNER_SHA256") or args.runner is None:
            errors["runner"] = "missing independently reviewed launcher or SHA-256"
        if choice == "missing":
            errors["preflight"] = "supply a reviewed preflight or select --auto-preflight"
        if errors:
            save(
                out / "blocked.json",
                dict(
                    status="BLOCKED",
                    pml="NOT_RUN",
                    native_started=False,
                    production_accepted=False,
                    runtime_files=runtime,
                    active_design_processes=active,
                    report_archive=str(reports) if reports else None,
                    des_dump_folder=str(dumps) if dumps else None,
                    preflight_mode=choice,
                    blockers=errors,
                ),
            )
            raise ValueError(str(errors))
        regular(args.runner)
        local(args.install)
        role = next(name for name, files in RUNTIMES.items() if files == runtime)
        runner_pin = os.environ["E3DIO_G1_RUNNER_SHA256"].lower()
        writer = digest(args.bin / "e3d-write.exe")
        reader = digest(args.bin / "e3d-descriptor.exe")
        require(
            digest(args.runner) == runner_pin
            and runner_pin not in {reader, writer, digest(args.bin / "pml_points.exe"), *runtime.values()},
            "invalid reviewed launcher",
        )
        require(all(r["reader_sha256"] == reader for r in receipts.values()), "unexpected descriptor")
        if choice == "auto":
            require(
                all(r["points_sha256"] == digest(args.bin / "pml_points.exe") for r in receipts.values()),
                "unexpected P point reader",
            )
            require(inventory(source) == pins, "changed business baseline before native preflight")
            args.preflight, args.preflight_project = guarded_probe(
                stack, args, pins, reader, runtime, runner_pin, out
            )
        local(args.preflight)
        local(args.preflight_project)
        pretoken, preflight = keep_preflight(
            args.preflight, out / "preflight", runtime, runner_pin, reader, writer, pins
        )
        tokens = {v["token"] for v in receipts.values()}
        require(pretoken not in tokens, "reused preflight token")
        tokens.add(pretoken)
    results = []
    with workspace(source, pins, native=live) as project:
        for case, ev in receipts.items():
            folder = bundle / case
            stage = fresh(out / case)
            rebuild(source, folder, ev, project, pins)
            verify_disk_again(project, args.bin, args.schema, ev, folder)
            # Recompute from a trusted template; never trust archived macro text as commands.
            if not live:
                with (stage / "readback.mac").open("xb") as f:
                    f.write(render(case, ev["token"], stage).encode("ascii"))
                response = ev
            else:
                token = secrets.token_hex(16)
                require(
                    token not in tokens and digest(args.bin / "e3d-write.exe") == writer,
                    "reused token or changed writer",
                )
                tokens.add(token)
                response = capture(args, project, ev, stage, runtime, runner_pin, preflight, token)
            check_project(project)
            for name in FILES:
                if name not in DESIGN.values():
                    require(digest(project / name) == pins[name], f"changed dependency {name}")
            require(confirmed(folder) == ev, "readback evidence changed")
            save(stage / "result.json", response)
            results.append(response)
            if describe(response):
                break
            require(not live or design_idle(), "cannot confirm Design is idle after capture")
            for name in DESIGN.values():
                regular(project / name).unlink()
    record_batch(out, results)
    if live:
        require(file_map(out / "preflight", PREFLIGHT) == preflight, "saved preflight changed")
        processed = [r["case"] for r in results]
        manifest = receipt(out, processed, role, runner_pin, writer, receipts)
        save(out / "return.json", manifest)
        pin = pack_return(out, manifest)
        print("return.zip:", out / "return.zip")
        print("return.json SHA256:", pin)
    return int(any(r.get("comparison") == "DIFFERENT" for r in results))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    template = commands.add_parser(
        "template", help="print a read-only PML template for the guarded launcher"
    )
    template.add_argument("--case", required=True, choices=CASES)
    template.add_argument("--token", required=True)
    inspect = commands.add_parser(
        "disk", help="reopen the just-written AMS databases and archive their measured fields"
    )
    inspect.add_argument("--case", required=True, choices=CASES)
    for name in ("ops", "journal", "project"):
        inspect.add_argument("--" + name, required=True, type=Path)
    inspect.add_argument(
        "--source", type=Path, help="also keep the two files' changed pages relative to this original"
    )
    log = commands.add_parser(
        "compare", help="compare supplied TTY output; a match is unverified and returns 2"
    )
    for name in ("evidence", "log", "report"):
        log.add_argument("--" + name, required=True, type=Path)
    again = commands.add_parser(
        "recheck", help="rebuild and independently reopen the archived states without E3D"
    )
    native = commands.add_parser(
        "capture", help="recheck and run the guarded PML TTY against each private state"
    )
    minimal = commands.add_parser(
        "probe", help="check the four read.mac inputs and actual PIPE locally, without launching E3D"
    )
    for cmd in (again, native):
        cmd.add_argument("--case", choices=CASES, help="one stage only (default: all nine in order)")
    for cmd in (again, native, minimal):
        for name in ("bundle", "source"):
            cmd.add_argument("--" + name, required=True, type=Path)
    for cmd in (inspect, again, native, minimal):
        for name in ("out", "bin", "schema"):
            cmd.add_argument("--" + name, required=True, type=Path)
    native.add_argument("--install", required=True, type=Path)
    native.add_argument(
        "--isolated-crash-reporting",
        action="store_true",
        help="confirm independently reviewed crash isolation for automatic preflight; actual WER and dump paths are still checked",
    )
    native.add_argument(
        "--auto-preflight",
        action="store_true",
        help="run the guarded read.mac once on a separate private four-file project",
    )
    for name in ("runner", "preflight", "preflight-project"):
        native.add_argument("--" + name, type=Path)
    sessions = commands.add_parser(
        "sessions", help="list the two committed session stamps per stage without starting E3D or a reader"
    )
    sessions.add_argument("--bundle", type=Path, required=True)
    sessions.add_argument("--case", choices=CASES)
    review = commands.add_parser(
        "audit", help="recompute returned TTY evidence without launching E3D or reading a project"
    )
    review.add_argument(
        "--case", choices=CASES, help="required for a one-stage capture; otherwise require all nine"
    )
    for name in ("bundle", "capture", "out"):
        review.add_argument("--" + name, type=Path, required=True)
    review.add_argument("--environment", choices=tuple(RUNTIMES), required=True)
    review.add_argument("--runner-sha256", required=True, help="independent launcher review")
    review.add_argument(
        "--receipt-sha256", required=True, help="return.json digest supplied separately by the operator"
    )
    args = parser.parse_args()
    try:
        safe_environment()
        if args.command == "template":
            print(macro(args.case, args.token), end="")
            return 0
        if args.command == "probe":
            return probe(args)
        if args.command == "sessions":
            print(json.dumps(archived_sessions(args.bundle, args.case), ensure_ascii=False, indent=2))
            return 0
        if args.command == "audit":
            return audit(args)
        if args.command == "compare":
            return manual(args)
        if args.command == "disk":
            return disk(args)
        return batch(args)
    except (
        OSError,
        RuntimeError,
        ValueError,
        KeyError,
        IndexError,
        TypeError,
        AttributeError,
        OverflowError,
        StopIteration,
        subprocess.SubprocessError,
        zipfile.BadZipFile,
        zlib.error,
        EOFError,
    ) as exc:
        parser.exit(2, f"BLOCKED: {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
