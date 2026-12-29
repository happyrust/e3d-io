"""Observe real CLAIM, SAVEWORK and UNCLAIM on one disposable managed AMS state."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import secrets
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
from check_managed_drift import move_commands, private
from check_write_readiness import digest, local, regular
from managed_layout import sha, write_delta, restore_delta
from pml_fixture import manifest, snapshot_pins
from pml_route import AMS_ROUTE, BRANCH, BRANCH_ID
from pml_snapshot import DESIGN, identity
from write_evidence import load, require
from write_history_pages import claim_path
from write_session_pages import PAGE, descriptor, session
from pml_session import session_page, verify_stamp

STEPS = ("baseline", "claimed", "saved", "released")
EQUIPMENT = "24381/57737"


def program(stage, token, reopen=False):
    """Only fixed commands on the isolated copy. The writer never connects to a live database."""
    lines = ["PREC 6 DP"]
    for name in ("reopened",) if reopen else STEPS:
        lines.extend(
            [
                f'ALPHA LOG "{stage.as_posix()}/{name}.log" OVER',
                f"$P CLAIM-BEGIN {name} {token}",
                "Q PROJ",
                "Q MDB",
            ]
        )
        if name == "claimed":
            lines.extend(["=" + EQUIPMENT, "CLAIM CE"])
        elif name == "saved":
            lines.extend(move_commands(0))
        elif name == "released":
            lines.append("UNCLAIM ALL")
        lines.extend(
            ["=" + EQUIPMENT, "Q REFNO", "Q POS", "Q SESSION", BRANCH, "Q REFNO", "Q TPOS", "Q SESSION"]
        )
        if reopen:
            lines.append("CHECK CE")
        lines.extend([f"$P CLAIM-END {name} {token}", "ALPHA LOG END"])
        if not reopen:
            # A bounded wait lets the observer read both actual session pages between operations.
            lines.extend(
                [
                    f"!signal = object FILE('{stage.as_posix()}/{name}.ok')",
                    "do !i from 1 to 500000",
                    "if (!signal.exists()) then",
                    "break",
                    "endif",
                    "enddo",
                ]
            )
    return ("\n".join([*lines, "FINISH", ""])).encode("ascii")


def snapshot(data, key, n):
    number = int(key)
    head = session(data, descriptor(data, number), n)
    page = head["page"]
    detail = session_page(
        data[page * PAGE : (page + 1) * PAGE], n, page, head["previous_page"], head["end_page"]
    )
    return dict(**head, stamp=detail, claim=claim_path(data, head, number), sha256=sha(data), size=len(data))


def validate(rows):
    require(tuple(rows) == (*STEPS, "reopened"), "incomplete native lifecycle")
    for key in DESIGN:
        start, locked, saved, released, reopened = (rows[name][key] for name in rows)
        require(
            start["claim"]["owner"] == 0
            and saved["claim"]["owner"] > 0
            and released["claim"]["owner"] == reopened["claim"]["owner"] == 0,
            "missing ownership transition",
        )
        if key == "7997":
            require(
                locked["claim"]["owner"] == saved["claim"]["owner"]
                and locked["end_page"] > start["end_page"],
                "equipment was not claimed",
            )
        else:
            require(locked["claim"]["owner"] == 0, "branch already claimed before first edit")
        require(
            start["sesno"] == locked["sesno"]
            and start["page"] == locked["page"]
            and start["claim"]["session"] == locked["claim"]["session"]
            and saved["sesno"] == start["sesno"] + 1 == released["sesno"] == reopened["sesno"]
            and saved["claim"]["session"] == saved["sesno"] == released["claim"]["session"]
            and saved["previous_page"]
            == released["previous_page"]
            == reopened["previous_page"]
            == start["page"]
            and saved["page"] == released["page"] == reopened["page"]
            and released["end_page"] > saved["end_page"]
            and released["end_page"] == reopened["end_page"]
            and released["claim"] == reopened["claim"],
            "wrong CLAIM history or predecessor",
        )


def checked_log(raw, name, token, rows):
    data = raw.decode("utf-8-sig").splitlines()
    require(
        data[0] == f"CLAIM-BEGIN {name} {token}"
        and data[-1] == f"CLAIM-END {name} {token}"
        and data[1] == "Number ProjAMS"
        and data[5:7] == ["ID ProjAMS", "MDB: /ALL"]
        and not any(re.match(r"\s*\(\d+,\d+\)|PML-ERR", line, re.I) for line in data),
        "wrong or failed native lifecycle query",
    )
    pos = 5111 if name in ("baseline", "claimed") else 5061
    tip = "3966.8" if name in ("baseline", "claimed") else "3916.8"
    for key, ref, point in (
        ("7997", EQUIPMENT, f"Position E 596.16mm S 9475.14mm D {pos}mm"),
        ("8000", BRANCH_ID, f"Tposition E 3114.392535mm S 13150.270902mm D {tip}mm"),
    ):
        marker = "Ref =" + ref
        require(data.count(marker) == 1, "missing or repeated lifecycle reference")
        i = data.index(marker)
        n = rows[key]["sesno"]
        verify_stamp(data[i + 6], rows[key]["stamp"], int(key))
        require(
            data[i + 1 : i + 6]
            == [
                point,
                f"Db {AMS_ROUTE[key]}, number {key}",
                "",
                f"Last saved session number {n}",
                f"Session {n}:",
            ],
            f"wrong {name} position or session on {key}",
        )
    if name == "reopened":
        require(data.count("*--* NO DATA INCONSISTENCIES *--*") == 1, "reopened branch inconsistent")


def observe(args, project, ev, host, out, rows, initial, *, reopen=False):
    token = secrets.token_hex(16)
    stage = cli.fresh(project.parent / ("read-" + token))
    body = program(stage, token, reopen)
    mac = stage / "run.mac"
    with mac.open("xb") as stream:
        stream.write(body)
    phases = ("reopened",) if reopen else STEPS
    before = {k: identity(project / n) for k, n in DESIGN.items()} if reopen else {}
    with tty.query_inputs(args.source, project, _diagnostic_db="move"), ThreadPoolExecutor(1) as pool:
        task = pool.submit(tty.launch, args.install, args.entry, project, mac, body, host)
        for name in phases:
            log = stage / (name + ".log")
            until = time.monotonic() + 230
            if not reopen:
                while not task.done():
                    require(time.monotonic() < until, "timed out waiting for CLAIM transition")
                    if log.is_file() and f"CLAIM-END {name} {token}".encode() in regular(log).read_bytes():
                        break
                    time.sleep(0.02)
                require(not task.done(), f"Design exited before {name} was observed")
            else:
                task.result()
            if not reopen:
                active = tty.design_processes()
                require(type(active) is int and active == 1, "expected one native Design session")
            facts = {}
            for key, path in DESIGN.items():
                data = regular(project / path).read_bytes()
                n = ev["sessions"][key] + int(name not in ("baseline", "claimed"))
                facts[key] = snapshot(data, key, n)
                if data != initial[key]:
                    where = cli.fresh(out / f"{name}-{key}")
                    archive = f"pages-{key}-a.zip"
                    facts[key].update(
                        before=dict(sha256=ev["databases"][key]),
                        **write_delta(where, archive, initial[key], data),
                    )
                    require(
                        restore_delta(where, archive, initial[key], facts[key]) == data,
                        "bad CLAIM snapshot delta",
                    )
                if reopen:
                    require(
                        identity(project / path)["sha256_except_expng"] == before[key]["sha256_except_expng"],
                        "reopen changed database",
                    )
            rows[name] = facts
            if not reopen:
                require(
                    not task.done()
                    and not any((stage / (x + ".log")).exists() for x in phases[phases.index(name) + 1 :]),
                    "native phase advanced during capture",
                )
                with (stage / (name + ".ok")).open("xb") as signal:
                    signal.write(b"OK")
        pid = task.result()
    override = regular(project.parent / "custom_evars.bat")
    require(tty.design_idle() and override.read_bytes() == tty.CUSTOM_EVARS, "unsafe cleanup")
    override.unlink()
    files = {}
    for f in ("run.mac", "driver.json", *(s + ".log" for s in phases)):
        content = regular(stage / f).read_bytes()
        with (out / f).open("xb") as dest:
            dest.write(content)
        files[f] = sha(content)
    for name in phases:
        checked_log(regular(out / (name + ".log")).read_bytes(), name, token, rows[name])
    return dict(pid=pid, token=token, files=files)


def run(args):
    cli.safe_environment()
    require(os.name == "nt", "Design TTY requires Windows")
    host = tty.inspect_host(local(args.install), regular(args.entry), allow_system_wer=args.allow_system_wer)
    require(not host["blockers"] and tty.design_idle(), "Design unavailable")
    cases, pins = cli.disk_inputs(local(args.bundle), "create")
    ev = cases["create"]
    programs = load(regular(args.bundle.parent / "programs.json"))
    require(
        set(programs) == {"e3d-write.exe", "e3d-descriptor.exe", "pml_points.exe"}
        and all(digest(args.bin / name) == pin for name, pin in programs.items()),
        "unexpected managed programs",
    )
    originals = manifest(args.source.parent)
    require(
        originals == load(regular(args.bundle.parent / "baseline.json"))
        and snapshot_pins(originals) == pins
        and ev.get("protocol") == "project/5"
        and ev["publication"] == "in-place"
        and ev["sessions"] == {"8000": 1215, "7997": 532},
        "wrong managed input",
    )
    out = cli.fresh(
        args.out, args.source.parent, args.bundle, args.bin, args.schema, args.install, args.entry.parent
    )
    rows = {}
    with private(args, pins, ev) as project:
        cli.verify_disk_again(project, args.bin, args.schema, ev, args.bundle / "create")
        initial = {k: regular(project / p).read_bytes() for k, p in DESIGN.items()}
        saved = observe(args, project, ev, host, cli.fresh(out / "capture"), rows, initial)
        reopened = observe(args, project, ev, host, cli.fresh(out / "reopen"), rows, initial, reopen=True)
        require(saved["token"] != reopened["token"], "reused native query")
        validate(rows)
    require(tty.design_idle() and manifest(args.source.parent) == originals, "source drift or active Design")
    cli.save(
        out / "summary.json",
        dict(
            format="ams-claim-lifecycle/1",
            scope="ENTRY_TTY_ONLY",
            g1_accepted=False,
            production_accepted=False,
            replay_allowed=False,
            host=host,
            initial=ev["databases"],
            programs=programs,
            capture=saved,
            reopen=reopened,
            phases=rows,
        ),
    )
    for step, pair in rows.items():
        print(step, [(n, r["sesno"], r["page"], r["end_page"], r["claim"]["owner"]) for n, r in pair.items()])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for k in ("source", "bin", "schema", "entry", "install", "bundle", "out"):
        parser.add_argument("--" + k, required=True, type=Path)
    parser.add_argument("--allow-system-wer", action="store_true")
    try:
        run(parser.parse_args())
    except tty.ERRORS as exc:
        parser.exit(2, f"BLOCKED: {exc}\n")
