"""Check real managed interruptions and reopen only independently restored files.

The test-only Rust harness runs the cuts. No production executable injects faults.
"""

import argparse
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import digest, local, regular
from pml_fixture import AMS, manifest, snapshot_pins, tree_hashes, write_root
from pml_managed import PROTOCOL, plain_path
from pml_route import BRANCH_ID, ZONE
from pml_snapshot import DESIGN, rebuild, workspace
from write_evidence import load, obj, require

TEST = "write::project::equipment_move::interruption::managed::interrupted_managed_connections"
CHILD = "E3DIO_TEST_PUBLICATION_STOP"
RESTORE = ("pipe/published-primary", "reconnect/publishing-peer")


def parse_cuts(output, origins):
    from check_write_recovery import verify_managed

    return verify_managed(output, origins, set())["cases"]


def restored_program(token, stage):
    text = cli.render("create", token, stage)
    extra = "\n".join(
        [
            "$P RESTORED-ZONE",
            "/1RX03-MSUP",
            "Q REFNO",
            "Q MEM",
            "$P END-MEMBERS",
            "=24381/57802",
            "Q REFNO",
            "Q CREF",
            "=24381/57803",
            "Q REFNO",
            "Q CREF",
            "$P RESTORED-END",
        ]
    )
    return text.replace("$P CHECK-BEGIN", extra + "\n$P CHECK-BEGIN").encode("ascii")


def check_restored_log(raw, token, ev, members):
    """Keep CHECK CE and all the original branch checks; also test the interrupted edit is absent."""
    lines = raw.decode("utf-8-sig").splitlines()
    require(
        lines.count("RESTORED-ZONE") == lines.count("END-MEMBERS") == lines.count("RESTORED-END") == 1,
        "missing or repeated restored zone",
    )
    start, stop, end = map(lines.index, ("RESTORED-ZONE", "END-MEMBERS", "RESTORED-END"))
    require(
        lines[start + 1 : start + 4] == ["ZONE /1RX03-MSUP", "Ref =" + ZONE, "Members"]
        and lines[end + 1] == "CHECK-BEGIN"
        and start < stop < end
        and lines[stop - 1] == ""
        and "/INTERRUPTED-TEST" not in "\n".join(lines),
        "unexpected restored contents",
    )
    zone = lines[start + 4 : stop - 1]
    require(
        len(zone) == members == 125 and zone[0].split() == ["1", "PIPE", "1", "/IO-EQUIP-065"],
        "restored PIPE membership changed",
    )
    for index, line in enumerate(zone[1:], 2):
        require(re.fullmatch(rf" *{index} +STRU +{index - 1} */[^ \r\n]+", line), "wrong restored member")
    require(
        lines[stop + 1 : end]
        == [
            "NOZZLE 2 of SUBEQUIPMENT /-RX-CCV-002RF",
            "Ref =24381/57802",
            "Cref Nulref",
            "NOZZLE 3 of SUBEQUIPMENT /-RX-CCV-002RF",
            "Ref =24381/57803",
            "Cref Nulref",
        ],
        "restored nozzle is still connected",
    )
    body = ("\n".join(lines[:start] + lines[end + 1 :]) + "\n").encode()
    checked = cli.verify_log(ev, body, token)
    require(
        checked["comparison"] == "MATCH" and len(checked["comparisons"]) == 107,
        "restored route differs from its original",
    )
    return checked["comparisons"]


def query_restored(args, out, before, ev, pins, host):
    with workspace(args.source, pins, native=True) as project:
        for db, name in DESIGN.items():
            original = regular(before / f"db-{db}.db")
            require(digest(original) == ev["databases"][db], "restore differs from frozen preimage")
            with original.open("rb") as src, (project / name).open("xb") as dst:
                shutil.copyfileobj(src, dst)
        cli.verify_disk_again(project, args.bin, args.schema, ev, args.bundle / "create")
        token = secrets.token_hex(16)
        stage = cli.fresh(project.parent / ("read-" + token))
        program = stage / "run.mac"
        expected = restored_program(token, stage)
        with program.open("xb") as f:
            f.write(expected)
        with tty.query_inputs(args.source, project):
            try:
                pid = tty.launch(args.install, args.entry, project, program, expected, host)
            finally:
                for name in ("run.mac", "attributes.log", "driver.json"):
                    if (stage / name).exists():
                        with (out / name).open("xb") as f:
                            f.write(regular(stage / name).read_bytes())
            cli.save(out / "states.json", tty.post_read(project, args, ev, pins))
        zone = load(regular(args.bundle / "create" / "db-8000.json"))["after"][ZONE]["record"]
        raw = regular(out / "attributes.log")
        checks = check_restored_log(raw.read_bytes(), token, ev, len(zone["members"]))
        return dict(
            pid=pid,
            token=token,
            fields=len(checks),
            comparison="MATCH",
            comparisons=checks,
            log_sha256=digest(raw),
            old_route=ev["operation_id"],
            zone_members=len(zone["members"]),
            free_nozzles=["24381/57802", "24381/57803"],
        )


def incident(args, work, selection, env, ev, pins, host):
    kind, cut = selection.split("/")
    home = cli.fresh(work / kind)
    out = cli.fresh(args.out / kind)
    with (home / "selected").open("x", encoding="ascii") as f:
        f.write(selection)
    proc = subprocess.run(
        [args.test, "--ignored", "--exact", TEST, "--nocapture"],
        cwd=home,
        env={**env, CHILD: selection},
        capture_output=True,
        timeout=600,
    )
    require(proc.returncode == 86, f"did not stop after {selection}: exit {proc.returncode}")
    receipt = regular(Path(plain_path(regular(home / "receipt").read_text("utf8"))))
    require(receipt.parent.parent == home / "receipts", "unrelated child receipt")
    plan = load(receipt)
    op = plan["operation_id"]
    journal = regular(receipt.with_name("journal.jsonl"))
    ledger = digest(journal)
    require(
        plan["format"] == PROTOCOL
        and plan["impact"]["kind"] == ("create_pipe" if kind == "pipe" else "reconnect_nozzle"),
        "unexpected cut operation",
    )
    location = local(home / "copy")
    incident_files = tree_hashes(location)
    common = ["--root", location, "--schema", args.schema, "--journal", journal]
    probe = subprocess.run(
        [args.bin / "e3d-descriptor.exe", "verify-recovery", *common],
        cwd=home,
        capture_output=True,
        timeout=300,
    )
    proof = json.loads(probe.stdout, object_pairs_hook=obj)
    cli.save(out / "recovery.json", proof)
    require(
        probe.returncode == 2
        and proof["status"] == "partial"
        and not proof["finalised"]
        and proof["operation_id"] == op
        and proof["journal_format"] == PROTOCOL
        and proof["replay_allowed"] is False,
        "not an actual partial publication",
    )
    primary, peer = proof["databases"]
    require(
        primary["dbno"] == 8000
        and peer["dbno"] == 7997
        and primary["state"] == "published"
        and primary["publication_confirmed"] is True
        and peer["publication_confirmed"] is False
        and peer["publication_attempted"] is (cut == "publishing-peer")
        and primary["pending_marker"] is True
        and peer["pending_marker"] is True,
        "partial publication roles differ",
    )
    before = home / "restored"
    restore = cli.query(args.bin / "e3d-write.exe", "project-restore-copy", *common, "--output", before)
    require(
        restore == load(regular(before / "restore.json"))
        and restore["source_status"] == "partial"
        and restore["status"] == "restored_copy"
        and restore["replay_allowed"] is False
        and restore["journal_sha256"] == ledger
        and restore["operation_id"] == op,
        "wrong restore receipt",
    )
    cli.save(out / "restore.json", restore)
    require(
        all(digest(before / f"db-{k}.db") == h for k, h in ev["databases"].items()),
        "recovered bytes are not the original",
    )
    if kind == "pipe":
        ids = [plan["impact"]["parent_pipe"], plan["impact"]["branches"][0]["branch"]]
        require(ids == ["24384/26737", "24384/26738"], "unexpected interrupted PIPE")
        for label, db in (
            ("partial", location / AMS / DESIGN["8000"]),
            ("restored", before / "db-8000.db"),
        ):
            facts = cli.query(
                args.bin / "e3d-descriptor.exe",
                "change-facts",
                "--db",
                db,
                "--schema",
                args.schema,
                "--base-session",
                ev["sessions"]["8000"] - int(label == "restored"),
                "--refnos",
                ",".join(ids),
            )
            require(set(facts["after"]) == set(ids), "wrong objects queried")
            if label == "partial":
                require(
                    [facts["after"][ref]["record"]["type"] for ref in ids] == ["PIPE", "BRAN"],
                    "interrupted PIPE was not published",
                )
            else:
                require(
                    all(
                        not v["entries"] and v["record"] is None and v["lookup"] is None
                        for v in facts["after"].values()
                    ),
                    "interrupted PIPE remains after restore",
                )
            cli.save(out / (label + ".json"), facts)
    else:
        require(
            plan["impact"]["old_nozzle"] == "24381/57801" and plan["impact"]["new_nozzle"] == "24381/57803",
            "unexpected reconnect operation",
        )
        facts = cli.query(
            args.bin / "e3d-descriptor.exe",
            "change-facts",
            "--db",
            location / AMS / DESIGN["8000"],
            "--schema",
            args.schema,
            "--base-session",
            ev["sessions"]["8000"],
            "--refnos",
            BRANCH_ID,
        )
        require(
            facts["before"][BRANCH_ID]["record"]["attrs"]["TREF"] == "24381/57801"
            and facts["after"][BRANCH_ID]["record"]["attrs"]["TREF"] == "24381/57803",
            "interrupted reconnect was not published",
        )
        cli.save(out / "partial.json", facts)
    observed = query_restored(args, out, before, ev, pins, host)
    require(
        tree_hashes(location) == incident_files and digest(journal) == ledger,
        "inspection touched an incident",
    )
    result = dict(
        operation_id=op,
        cut=selection,
        status="partial",
        restore_verified=True,
        pml="READ",
        journal_sha256=ledger,
        replay_allowed=False,
        g1_accepted=False,
        production_accepted=False,
        **observed,
    )
    cli.save(out / "result.json", result)
    return {k: v for k, v in result.items() if k != "comparisons"}


def run(args):
    cli.safe_environment()
    require(os.name == "nt" and CHILD not in os.environ, "fresh Windows process required")
    args.case = "create"
    originals = manifest(args.source.parent)
    cases, pins = cli.disk_inputs(local(args.bundle), "create")
    ev = cases["create"]
    require(
        digest(args.bin / "e3d-descriptor.exe") == ev["reader_sha256"]
        and digest(args.bin / "pml_points.exe") == ev["points_sha256"],
        "wrong recovery readers",
    )
    require(
        snapshot_pins(originals) == pins
        and ev.get("protocol") == PROTOCOL
        and ev["publication"] == "in-place",
        "expected a fresh managed create snapshot",
    )
    for path in (args.source, args.bin, args.schema, args.install):
        local(path)
    require(digest(args.test) == args.test_sha256, "wrong Rust test harness")
    programs = load(regular(args.bundle.parent / "programs.json"))
    for name in ("e3d-write.exe", "e3d-descriptor.exe", "pml_points.exe"):
        require(digest(args.bin / name) == programs[name], f"different recovery binary {name}")
    host = tty.inspect_host(args.install, regular(args.entry), allow_system_wer=args.allow_system_wer)
    require(not host["blockers"], f"TTY not ready: {host['blockers']}")
    cli.fresh(
        args.out,
        args.source.parent,
        args.bin,
        args.schema,
        args.install,
        args.entry.parent,
        args.test.parent,
        args.bundle,
    )
    cli.save(args.out / "host.json", host)
    with write_root(args.source, originals) as work:
        mdb = work / "mdb"
        project = mdb / AMS
        require(tty.design_idle(), "cannot confirm Design is idle before restoring participants")
        for n in DESIGN.values():
            require(digest(project / n) == pins[n], "wrong temporary seed")
            regular(project / n).unlink()
        rebuild(args.source, args.bundle / "create", ev, project, pins)
        cli.verify_disk_again(project, args.bin, args.schema, ev, args.bundle / "create")
        frozen = tree_hashes(mdb)
        env = {
            **os.environ,
            "E3DIO_EQUIPMENT_MOVE_ROOT": str(mdb),
            "E3DIO_TEST_RECOVERY_CLI": str(args.bin / "e3d-descriptor.exe"),
        }
        if not args.restore_only:
            proc = subprocess.run(
                [args.test, "--ignored", "--exact", TEST, "--nocapture", "--test-threads=1"],
                env=env,
                cwd=work,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=7200,
            )
            with (args.out / "cuts.log").open("xb") as log:
                log.write(proc.stdout)
            require(proc.returncode == 0, "Rust fault matrix failed; inspect cuts.log")
            origins = {
                int(k): (ev["sessions"][k], (project / n).stat().st_size, ev["databases"][k])
                for k, n in DESIGN.items()
            }
            require(tree_hashes(mdb) == frozen, "fault harness changed the original files")
            rows = parse_cuts(proc.stdout.decode("utf8"), origins)
            cli.save(args.out / "cuts.json", rows)
        results = []
        for name in RESTORE:
            require(
                digest(args.test) == args.test_sha256 and tree_hashes(mdb) == frozen, "test or seed changed"
            )
            results.append(incident(args, work, name, env, ev, pins, host))
        require(tree_hashes(mdb) == frozen, "seed mutated")
    summary = dict(
        protocol=PROTOCOL,
        cuts=0 if args.restore_only else len(rows),
        restores=results,
        test_sha256=args.test_sha256,
        g1_accepted=False,
        production_accepted=False,
        replay_allowed=False,
    )
    summary["programs"] = programs
    if not args.restore_only:
        summary["outcomes"] = {
            s: sum(r["status"] == s for r in rows.values())
            for s in ("verified", "partial", "indeterminate", "not_committed")
        }
        summary["restored_pairs"] = sum(r["restored"] for r in rows.values())
    cli.save(args.out / "summary.json", summary)
    print(json.dumps(summary))
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for key in ("source", "bin", "schema", "test", "entry", "install", "out", "bundle"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--test-sha256", required=True)
    parser.add_argument("--allow-system-wer", action="store_true")
    parser.add_argument(
        "--restore-only", action="store_true", help="two extra interruption probes, not the 20-cut matrix"
    )
    try:
        return run(parser.parse_args())
    except tty.ERRORS as exc:
        parser.exit(2, f"BLOCKED: {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
