"""Write a fixed DN65 sequence on private AMS inputs; reopen each state in a separate Design process."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import shutil
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import digest, local, regular
from pml_fixture import AMS, manifest, snapshot_pins, tree_hashes, write_root
from pml_managed import PROTOCOL, check_intent, plain_path
from pml_route import BRANCH, ORDER, scenario
from pml_snapshot import DESIGN, pack
from write_evidence import load, obj, require
from verify_managed_pml import copy_inputs, export


def command(exe, name, args, folder):
    result = subprocess.run([str(exe), name, *map(str, args)], cwd=folder, timeout=600, capture_output=True)
    if result.returncode:
        raise ValueError(
            f"{name} failed ({result.returncode}): "
            + (result.stdout or result.stderr).decode("utf8", "replace")[:700]
        )
    return json.loads(result.stdout, object_pairs_hook=obj)


def publish(args, work, case, out, before, *, copy=False):
    mdb = local(work / "mdb")
    writer = regular(args.bin / "e3d-write.exe")
    require(digest(writer) == args.writer_hash, "writer changed")
    request = scenario(case)[3] or load(regular(cli.FIXTURE))
    op = out / "request.json"
    cli.save(op, request)
    target = "/1RX03-MSUP" if case == "create" else BRANCH
    state = work / "state"
    preview = command(
        writer,
        "project-connection-preview",
        [
            "--root",
            mdb,
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--schema",
            args.schema,
            "--target",
            target,
            "--ops",
            op,
            "--state-dir",
            state,
        ],
        work,
    )
    cli.save(out / "preview.json", preview)
    require(
        preview["status"] == "previewed"
        and preview["replay_allowed"] is False
        and tree_hashes(mdb) == before,
        "preview changed inputs or was not confirmed",
    )
    plan = regular(Path(plain_path(preview["plan"])))
    require(
        plan.parent.parent == state
        and plan.parent.name == preview["operation_id"]
        and plan.name == f"connection-{digest(plan)}.json",
        "invalid plan location",
    )
    frozen = load(plan)
    check_intent(frozen, case, request)
    require(
        preview["operation_id"] == frozen["operation_id"]
        and all(preview[k] == v for k, v in frozen.items() if k != "dependencies")
        and preview["databases"] == frozen["databases"],
        "preview disagrees with the frozen plan",
    )
    with (out / "connection.json").open("xb") as f:
        f.write(plan.read_bytes())
    published = work / "sample-copy" if copy else mdb
    action = "project-connection-copy" if copy else "project-connection-commit"
    mode = ["--output", published] if copy else ["--in-place"]
    require(
        digest(plan) == digest(out / "connection.json")
        and digest(writer) == args.writer_hash
        and load(regular(op)) == request,
        "inputs changed before publication",
    )
    result = command(writer, action, ["--root", mdb, "--plan", plan, *mode], work)
    cli.save(out / "publication.json", result)
    journal = regular(plan.parent / "journal.jsonl")
    require(
        result["status"] == "verified"
        and result["copy"] is copy
        and result["operation_id"] == preview["operation_id"]
        and plain_path(result["journal"]) == journal
        and result["journal_format"] == PROTOCOL
        and result["replay_allowed"] is False,
        "unverified or unrelated managed publication",
    )
    require(not copy or tree_hashes(mdb) == before, "copy publication changed its input")
    project = local(published / AMS)
    proof = cli.inspect_disk(project, args.bin, args.schema, journal, case, out, op)
    require(proof["disk"] == "PASS" and proof["protocol"] == PROTOCOL, "disk readback failed")
    require(proof["publication"] == ("copy" if copy else "in-place"), "wrong publication mode")
    prior = {k: before[f"{AMS}/{n}"] for k, n in DESIGN.items()}
    require(proof["previous_hashes"] == prior, "wrong preimages")
    after = dict(before)
    for k, n in DESIGN.items():
        require(digest(plan.parent / f"backup-{k}.db") == prior[k], f"wrong backup: {k}")
        after[f"{AMS}/{n}"] = proof["databases"][k]
    require(
        tree_hashes(published) == after and digest(writer) == args.writer_hash,
        "unexpected publication or writer drift",
    )
    pack(args.source, project, proof, out / "post-write.zip")
    require(cli.confirmed(out) == proof, "receipt changed during packing")
    return proof, after


def write_cases(args, out, cases):
    originals = manifest(args.source.parent)
    pins = snapshot_pins(originals)
    require(originals[f"{AMS}/{tty.DICTIONARY}"] == tty.DICTIONARY_PIN, "unexpected 5100 dictionary")
    bundle = cli.fresh(out / "input")
    cli.save(bundle / "source.json", pins)
    cli.save(out / "baseline.json", originals)
    before = originals
    samples = None
    if len(cases) > 1:
        samples = cli.fresh(out / "copy-input")
        cli.save(samples / "source.json", pins)
    with write_root(args.source, originals) as work:
        for case in cases:
            args.active_case = case
            if samples:
                args.active_mode = "copy"
                sample, snapshot = publish(args, work, case, cli.fresh(samples / case), before, copy=True)
                copy = local(work / "sample-copy")
                require(tty.design_idle() and tree_hashes(copy) == snapshot, "unsafe copy reset")
                shutil.rmtree(copy)
            args.active_mode = "in-place"
            ev, before = publish(args, work, case, cli.fresh(bundle / case), before)
            if case == "create":
                initial = ev["records"]
            if case.endswith("-return"):
                require(
                    all(ev["records"][k] == v for k, v in initial.items()),
                    "did not return to initial route",
                )
            if samples:
                require(
                    ev["operation_id"] != sample["operation_id"]
                    and ev["previous_hashes"] == sample["previous_hashes"]
                    and ev["records"] == sample["records"]
                    and ev["sessions"] == sample["sessions"],
                    "copy differs from in-place",
                )
            print(case, ev["sessions"], ev["disk"], len(ev["comparisons"]), flush=True)
            args.active_case = None
    return bundle


def blocked_summary(args, out, cases, reason):
    """A completed disk write is not a successful native query. Never retry here."""
    batches = {}
    for mode, name in (("in-place", "tty"), ("copy", "copy-tty")):
        if mode == "copy" and len(cases) == 1:
            continue
        path = out / name / "summary.json"
        if path.is_file():
            batches[mode] = load(regular(path))
        else:
            batches[mode] = dict(cases=[], not_run=list(cases), comparison="NOT_RUN")
    cli.save(
        out / "summary.json",
        dict(
            format="ams-managed-tty/2",
            protocol=PROTOCOL,
            overall="BLOCKED",
            blocked_mode=args.active_mode,
            blocked_case=args.active_case or batches[args.active_mode].get("blocked_case"),
            stage=args.stage,
            reason=reason,
            batches=batches,
            replay_allowed=False,
            scope="ENTRY_TTY_ONLY",
            g1_accepted=False,
            production_accepted=False,
        ),
    )


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--case", choices=("all", "create"), default="create")
    for k in ("source", "schema", "bin", "entry", "install", "out"):
        parser.add_argument("--" + k, type=Path, required=True)
    parser.add_argument("--allow-system-wer", action="store_true")
    args = parser.parse_args(argv)
    out = None
    cases = ORDER if args.case == "all" else ("create",)
    args.active_case, args.active_mode, args.stage = None, "in-place", "write"
    try:
        cli.safe_environment()
        require(os.name == "nt", "managed connections require Windows")
        source, schema, binary = local(args.source), local(args.schema), local(args.bin)
        host = tty.inspect_host(
            local(args.install), regular(args.entry), allow_system_wer=args.allow_system_wer
        )
        require(not host["blockers"], f"TTY not ready: {host['blockers']}")
        programs = {n: digest(binary / n) for n in ("e3d-write.exe", "e3d-descriptor.exe", "pml_points.exe")}
        args.writer_hash = programs["e3d-write.exe"]
        out = cli.fresh(args.out, source.parent, schema, binary, args.install, args.entry.parent)
        cli.save(out / "programs.json", programs)
        bundle = write_cases(args, out, cases)
        require(
            all(digest(binary / name) == h for name, h in programs.items()), "programs changed during write"
        )
        common = [
            "run",
            "--bin",
            binary,
            "--source",
            source,
            "--schema",
            schema,
            "--install",
            args.install,
            "--entry",
            args.entry,
        ]
        if args.allow_system_wer:
            common.append("--allow-system-wer")
        args.stage = "readback"
        try:
            code = tty.main(
                [str(v) for v in [*common, "--case", args.case, "--bundle", bundle, "--out", out / "tty"]]
            )
        except SystemExit as exc:
            raise ValueError(f"entry readback failed ({exc.code})") from exc
        if not code and args.case == "all":
            args.active_mode = "copy"
            copied, pins = copy_inputs(out / "copy-input", cli.disk_inputs(bundle, None)[0])
            run = argparse.Namespace(**{**vars(args), "bundle": out / "copy-input", "out": out / "copy-tty"})
            code = tty.run_sequence(run, copied, pins)
        if code == 2:
            blocked_summary(args, out, cases, "native readback blocked")
            return code
        args.stage = "verify"
        require(
            all(digest(binary / name) == h for name, h in programs.items()),
            "programs changed during readback",
        )
        return export(out, out, args.case == "create")
    except tty.ERRORS + (KeyboardInterrupt,) as exc:
        if out is not None and not os.path.lexists(out / "summary.json"):
            blocked_summary(args, out, cases, str(exc) or type(exc).__name__)
        parser.exit(2, f"BLOCKED: {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
