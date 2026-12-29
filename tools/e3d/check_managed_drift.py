"""Local X5 / move diagnostics only. Not the two-environment G1 gate.

These macros SAVEWORK in disposable process-private copies only. The production
readback and the managed connection runner never execute a write macro.
"""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import digest, local, regular
from pml_fixture import AMS, manifest, snapshot_pins, write_root
from pml_managed import plain_path
from pml_route import BRANCH, xyz
import managed_layout as layout
from pml_snapshot import DESIGN, rebuild, workspace
from run_managed_pml import command
from verify_cache_steps import writer_ops
from write_evidence import RULES, RULES_SHA256, load, obj, require, strict_result
from write_session_pages import check_row, descriptor, session

X5 = "ams000/ams7999_0001"
X5_NAME = "/E3DIO-X5-V2-BRAN"
X5_REF = "24383/101743"
FIXTURE = Path(__file__).resolve().parent / "parity_cases/project/x5-v2/project.json"
NEW = [
    "=24383/66458",
    "NEW BRAN " + X5_NAME,
    "HPOS E 10000 N 9341.29 D 4004.8",
    "HDIR E",
    "HBOR 65",
    "HCON FBD",
    "HSTU =13245/838807",
    "TPOS E 12000 N 9341.29 D 4004.8",
    "TDIR W",
    "TBOR 65",
    "TCON FBD",
]
EDITS = {
    244: ["DESC 'V2-EQUAL-INPUT'"],
    245: ["TPOS E 13000 N 9341.29 D 4004.8"],
    246: [
        "NEW ELBO /V2-VERIFY-ELBO",
        "SPRE =13245/838941",
        "LSTU =13245/838807",
        "ARRI 1",
        "LEAV 2",
        "POS E 10800 N 9341.29 D 4004.8",
        "ORI Y IS N AND Z IS U",
    ],
    247: ["/V2-VERIFY-ELBO", "DELETE ELBO"],
    248: ["DESC 'V2-REOPENED'"],
}


def x5_commands(n, aligned=False):
    start = NEW if n == 243 else [X5_NAME, *EDITS[n]]
    if aligned and n == 246:
        start[1:1] = ["TPOS E 10800 N 11541.29 D 4004.8", "TDIR S"]
    if aligned and n == 247:
        start.extend([X5_NAME, "TPOS E 13000 N 9341.29 D 4004.8", "TDIR W"])
    return [*start, X5_NAME, "SAVEWORK", "Q REFNO", "Q NAME", "Q TPOS", "Q SESSION"]


def move_commands(index):
    lift = (50, 100, 25, 0)[index]
    z = f"{3966.8 - lift:.1f}"
    note = [f"DESC 'MOVE-CONTINUE-{index}'"] if index else []
    return [
        "=24381/57737",
        f"POS E 596.16 S 9475.14 D {5111 - lift}",
        *note,
        BRANCH,
        f"TPOS E 3114.392535356683 S 13150.270902140908 D {z}",
        *note,
        BRANCH + "/E4",
        f"POS E 7528.578337 S 12872.553871 D {z}",
        "SAVEWORK",
        "=24381/57737",
        "Q POS",
        "Q SESSION",
        BRANCH,
        "Q TPOS",
        "Q SESSION",
    ]


def copy_file(src, dst):
    with local(src).open("rb") as source, dst.open("xb") as target:
        shutil.copyfileobj(source, target)


@contextmanager
def private(args, pins, ev):
    with workspace(args.source, pins, native=True) as project:
        rebuild(args.source, args.bundle / "create", ev, project, pins)
        yield project


def save_program(folder, token, create, move, aligned):
    require((create is None) != (move is None), "pick one diagnostic")
    commands = x5_commands(create, aligned) if move is None else move_commands(move)
    require(commands.count("SAVEWORK") == 1, "one save per session")
    lines = [
        f'ALPHA LOG "{folder.as_posix()}/attributes.log" OVER',
        "PREC 6 DP",
        f"$P DIAG-BEGIN {token}",
        "Q PROJ",
        "Q MDB",
        *commands,
        f"$P DIAG-END {token}",
        "ALPHA LOG END",
        "FINISH",
    ]
    return ("\n".join(lines) + "\n").encode("ascii")


def check_native_log(data, token, create, move, aligned):
    raw = data.decode("utf-8-sig").splitlines()
    require(
        len(raw) >= 8
        and raw[0] == "DIAG-BEGIN " + token
        and raw[-1] == "DIAG-END " + token
        and raw[1] == "Number ProjAMS"
        and raw[5:7] == ["ID ProjAMS", "MDB: /ALL"]
        and not any(re.match(r"^\s*\(\d+,\d+\)|PML-ERR", line) for line in raw),
        "wrong or incomplete native session",
    )
    if move is None:
        (position,) = [xyz(line.split(" ", 1)[1]) for line in raw if line.startswith("Tposition ")]
        expected = [12000 if create <= 244 else 13000, 9341.29, -4004.8]
        if aligned and create == 246:
            expected = [10800, 11541.29, -4004.8]
        require(position == expected, "wrong X5 tail")
        require(
            raw.count("Ref =" + X5_REF) == 1
            and "Name " + X5_NAME in raw
            and f"Last saved session number {create}" in raw,
            "wrong X5 object or session",
        )
    else:
        lift = (50, 100, 25, 0)[move]
        for k, want in [
            ("Position", [596.16, -9475.14, -5111 + lift]),
            ("Tposition", [3114.392535, -13150.270902, -3966.8 + lift]),
        ]:
            (value,) = [xyz(line.split(" ", 1)[1]) for line in raw if line.startswith(k + " ")]
            require(value == want, f"wrong move {k}")
        require(
            [v for v in raw if v.startswith("Last saved session number ")]
            == [f"Last saved session number {n + move}" for n in (533, 1216)],
            "wrong move session",
        )


def native(args, project, out, *, create=None, move=None, aligned=False):
    token = secrets.token_hex(16)
    folder = cli.fresh(project.parent / ("read-" + token))
    program = folder / "run.mac"
    body = save_program(folder, token, create, move, aligned)
    with program.open("xb") as stream:
        stream.write(body)
    try:
        with tty.query_inputs(args.source, project, _diagnostic_db=X5 if move is None else "move"):
            pid = tty.launch(args.install, args.entry, project, program, body, args.host)
    finally:
        for n in ("run.mac", "driver.json", "attributes.log"):
            if (folder / n).is_file():
                with (out / n).open("xb") as dst:
                    dst.write(regular(folder / n).read_bytes())
    check_native_log(regular(out / "attributes.log").read_bytes(), token, create, move, aligned)
    require(tty.design_idle(), "Design did not stop")
    override = regular(project.parent / "custom_evars.bat")
    require(override.read_bytes() == tty.CUSTOM_EVARS, "changed project override")
    override.unlink()
    return dict(pid=pid, token=token, log_sha256=digest(out / "attributes.log"))


def head(reader, path, db, number):
    found = cli.query(reader, "sessions", "--db", path)
    latest, prior = found["sessions"][:2]
    require(
        found["db_num"] == db
        and Path(found["db"]) == path
        and found["newest"] == number
        and latest["sesno"] == number
        and prior["sesno"] == number - 1
        and prior["page"] == latest["previous_page"],
        "wrong database chain",
    )
    data = regular(path).read_bytes()
    check_row(latest, session(data, descriptor(data, db), number))
    return latest


def cache(args, db, n):
    value = cli.query(
        args.reader, "extract", "--db", db, "--schema", args.schema, "--refno", X5_REF, "--session", n
    )
    require(
        value["selected_session_number"] == n
        and value["refno"]["display"] == X5_REF
        and value["noun_name"] == "BRAN",
        "wrong X5 extraction",
    )
    attrs = {v["name"]: v for v in value["attributes"]}
    require(
        attrs["NAME"]["value"] == X5_NAME
        and attrs["CACHID"]["status"]["kind"] == "decoded_explicit"
        and type(attrs["CACHID"]["value"]) is int,
        "missing explicit X5 CACHID",
    )
    return attrs["CACHID"]["value"]


def compare(args, a, b, dbno, number, folder, base):
    require(digest(RULES) == RULES_SHA256 and not a.samefile(b), "changed exemptions or shared files")
    result = subprocess.run(
        [
            args.reader,
            "session-diff",
            "--input-a",
            a,
            "--input-b",
            b,
            "--session-a",
            str(number),
            "--session-b",
            str(number),
            "--page0",
            "--content",
            "--base",
            str(base),
            "--exempt-file",
            RULES,
        ],
        cwd=folder,
        capture_output=True,
        timeout=300,
    )
    require(result.returncode in (0, 1), f"session-diff failed: {result.stderr[:520]!r}")
    diff = json.loads(result.stdout, object_pairs_hook=obj)
    cli.save(folder / f"diff-{dbno}.json", diff)
    require(
        Path(diff["input_a"]) == a
        and Path(diff["input_b"]) == b
        and diff["session_a"] == number
        and diff["session_b"] == number
        and diff["content"]["base_session"] == base
        and diff["summary"]["pass"] is (result.returncode == 0),
        "incorrect comparison scope",
    )
    require(
        strict_result(diff, number, "diagnostic") is (result.returncode == 0), "inconsistent raw comparison"
    )
    require(
        any(scope["unexempted"] for scope in diff["summary"]["scopes"].values()) == bool(result.returncode),
        "inconsistent exemption result",
    )
    pair = [head(args.reader, db, dbno, number) for db in (a, b)]
    row = dict(
        dbno=dbno,
        session=number,
        strict=result.returncode == 0,
        pages=[v["page"] for v in pair],
        previous_pages=[v["previous_page"] for v in pair],
        sha256=[digest(a), digest(b)],
        diff_sha256=digest(folder / f"diff-{dbno}.json"),
    )
    require(
        [diff["session_page_a"], diff["session_page_b"]] == row["pages"], "wrong observed session pages"
    )
    prev = [v for v in diff["session"]["diffs"] if v["word"] == 1]
    left, right = row["previous_pages"]
    require(
        not prev
        if left == right
        else len(prev) == 1
        and 1 in diff["session"]["unexempted"]
        and [prev[0]["a"], prev[0]["b"]] == [left, right],
        "unaccounted PREVSP difference",
    )
    row["base_session"] = base
    row["previous_page_delta"] = left - right
    row["unexempted"] = {
        k: s["unexempted"] for k, s in diff["summary"]["scopes"].items() if s["unexempted"]
    }
    if dbno == 7999:
        row["cache"] = [cache(args, path, number) for path in (a, b)]
        cache_changes = [
            v
            for v in diff["content"]["record"]["diffs"]
            if v["key"] == "explicit:CACHID" and v["refno"] == X5_REF
        ]
        require(
            not cache_changes
            if row["cache"][0] == row["cache"][1]
            else len(cache_changes) == 1
            and cache_changes[0]["exempt"] is False
            and all(cache_changes[0][key] == [3072, value] for key, value in zip("ab", row["cache"])),
            "incorrect cache comparison",
        )
    return row


def record_layout(folder, dbno, before, paths, row):
    reports = []
    for side, original, path, expected in zip("ab", before, paths, row["sha256"], strict=True):
        data = regular(path).read_bytes()
        require(layout.sha(data) == expected, "comparison changed before layout capture")
        report = layout.capture(folder, side, dbno, row["session"], original, data)
        require(report["page"] == row["pages"][len(reports)], "unexpected layout head")
        if dbno == 7999:
            require(report["cache"] == row["cache"][len(reports)], "cache extract differs from raw record")
        reports.append(report)
    trace = dict(a=reports[0], b=reports[1], divergence=layout.divergence(*reports))
    path = folder / f"layout-{dbno}.json"
    cli.save(path, trace)
    row.update(layout_sha256=digest(path), divergence=trace["divergence"])


def x5_step(args, a, b, n, out, aligned=False):
    left, right = a / X5, b / X5
    if args.trace_layout:
        before_pair = [regular(p).read_bytes() for p in (left, right)]
    launch = native(args, a, out, create=n, aligned=aligned)
    reference = head(args.reader, left, 7999, n)
    if n == 248:
        launch["handoff"] = native(args, b, cli.fresh(out / "handoff"), create=n, aligned=aligned)
    else:
        target = X5_REF if n > 243 else "24383/66458"
        payload = load(regular(FIXTURE))["ops"] if n == 243 else {"ops": writer_ops(n, aligned)}
        cli.save(out / "ops.json", payload)
        params = [
            "--root",
            b.parent,
            "--project",
            "AMS",
            "--mdb",
            "/ALL",
            "--schema",
            args.schema,
            "--target",
            target,
            "--ops",
            out / "ops.json",
            "--user",
            reference["user"],
            "--comment",
            reference["comment"],
        ]
        before = digest(right)
        for dry in (True, False):
            path = out / ("preview.json" if dry else "writer.json")
            proc = subprocess.run(
                [args.writer, "project-apply", *params, *(["--dry-run"] if dry else []), "--report", path],
                cwd=out,
                capture_output=True,
                timeout=300,
            )
            require(proc.returncode == 0, f"X5 writer failed: {proc.stderr[:230]!r}")
            receipt = load(regular(path))
            require(
                receipt["dry_run"] is dry and receipt["primary_dbno"] == 7999 and not receipt["error"],
                "wrong X5 writer report",
            )
            if dry:
                require(digest(right) == before, "X5 preview changed database")
    report = compare(args, left, right, 7999, n, out, 242 if n == 243 else 243)
    if args.trace_layout:
        record_layout(out, 7999, before_pair, (left, right), report)
    return {**launch, **report}


def replace_private(src, dst, expected, project):
    """Restore only a known private input, never an installed file."""
    require(
        project.parent.parent == Path(os.environ["TEMP"])
        and project.parent.name.startswith("e3dio-pml-")
        and dst.parent == project / "ams000"
        and dst.name in ("ams7999_0001", "amssys", "amscom")
        and tty.design_idle(),
        "cannot reset private diagnostic",
    )
    regular(dst).unlink()
    copy_file(src, dst)
    require(digest(dst) == expected, "bad diagnostic input")


def x5(args, pins, ev, root):
    trials = []
    repeats = []
    seeds = {}
    with private(args, pins, ev) as a, private(args, pins, ev) as b:
        for i in range(args.trials):
            if i:
                for project in (a, b):
                    for name in (X5, "ams000/amssys", tty.COMMUNICATION):
                        replace_private(args.source / name, project / name, pins[name], project)
            require(digest(a / X5) == digest(b / X5) == pins[X5], "different X5 initial files")
            folder = cli.fresh(root / f"create-{i + 1:02d}")
            result = x5_step(args, a, b, 243, folder)
            cli.save(folder / "observation.json", result)
            trials.append(result)
            # Freeze the first observed case of each kind, never cherry-pick a later result.
            key = "one" if result["cache"][0] == 1 else "other"
            if key not in seeds:
                src = a / X5
                seed = a.parent / ("private-" + key + ".db")
                copy_file(src, seed)
                require(digest(seed) == result["sha256"][0], "X5 initial save changed")
                seeds[key] = seed
            print("X5", i + 1, result["cache"], result["strict"], flush=True)
        if args.cache_trials:
            import managed_cache_trials

            args.pins = pins
            folder = cli.fresh(root / "controls")
            controls = []
            for key, seed in seeds.items():
                controls.extend(managed_cache_trials.run(args, a, seed, key, folder))
        modes = ("original", "aligned") if args.geometry == "both" else (args.geometry,)
        for key, seed in seeds.items():
            for mode in modes:
                for project in (a, b):
                    for name in ("ams000/amssys", tty.COMMUNICATION):
                        replace_private(args.source / name, project / name, pins[name], project)
                    replace_private(seed, project / X5, digest(seed), project)
                for n in EDITS:
                    folder = cli.fresh(root / f"continue-{mode}-{key}-{n}")
                    result = x5_step(args, a, b, n, folder, mode == "aligned")
                    result.update(seed=key, seed_sha256=digest(seed), geometry=mode)
                    cli.save(folder / "observation.json", result)
                    repeats.append(result)
                    print("continue", mode, key, n, result["cache"], result["strict"], flush=True)
    report = dict(
        create=trials, continuation=repeats, missing_seeds=sorted({"one", "other"} - seeds.keys())
    )
    if args.cache_trials:
        report["controls"] = controls
    return report


def moves(args, pins, ev, out):
    results = []
    inputs = manifest(args.source.parent)
    require(snapshot_pins(inputs) == pins, "changed move baseline")
    with (
        write_root(args.source, inputs) as work,
        private(args, pins, ev) as a,
        private(args, pins, ev) as b,
    ):
        mdb = work / "mdb"
        for k, n in DESIGN.items():
            dest = mdb / AMS / n
            require(tty.design_idle() and digest(dest) == pins[n], "unexpected or busy move participant")
            regular(dest).unlink()
            copy_file(b / n, dest)
            require(digest(dest) == ev["databases"][k] == digest(a / n), "different initial states")
        for i, lift in enumerate((50, 100, 25, 0)):
            step = cli.fresh(out / str(i))
            if args.trace_layout:
                before_pair = {
                    k: [regular(p / name).read_bytes() for p in (a, b)] for k, name in DESIGN.items()
                }
            left = native(args, a, cli.fresh(step / "native"), move=i)
            if not i:
                meta = head(args.reader, a / DESIGN["7997"], 7997, 533)
                preview = command(
                    args.writer,
                    "project-move-preview",
                    [
                        "--root",
                        mdb,
                        "--project",
                        "AMS",
                        "--mdb",
                        "/ALL",
                        "--target",
                        "24381/57737",
                        "--delta-mm",
                        "0 0 50",
                        "--schema",
                        args.schema,
                        "--state-dir",
                        work / "state",
                        "--user",
                        meta["user"],
                        "--comment",
                        meta["comment"],
                    ],
                    work,
                )
                plan = regular(Path(plain_path(preview["plan"])))
                require(plan.parent.parent == work / "state", "foreign move plan")
                receipt = command(
                    args.writer, "project-move-commit-multi", ["--root", mdb, "--plan", plan], work
                )
                journal = regular(Path(plain_path(receipt["journal"])))
                require(journal.parent == plan.parent, "wrong move journal")
                proof = cli.query(
                    args.reader,
                    "verify-recovery",
                    "--root",
                    mdb,
                    "--schema",
                    args.schema,
                    "--journal",
                    journal,
                )
                require(proof["status"] == "verified" and not proof["replay_allowed"], "unverified move")
                cli.save(step / "recovery.json", proof)
                for k, n in DESIGN.items():
                    require(tty.design_idle() and digest(b / n) == ev["databases"][k], "changed or busy private move source")
                    regular(b / n).unlink()
                    copy_file(mdb / AMS / n, b / n)
                    require(digest(b / n) == digest(mdb / AMS / n), "move work file mismatch")
                right = {"operation_id": receipt["operation_id"]}
            else:
                right = native(args, b, cli.fresh(step / "handoff"), move=i)
            for key, n in DESIGN.items():
                ses = ev["sessions"][key] + 1 + i
                # Both copies came from this same build. Login may extend the create
                # session's CLAIM tail. Pin the shared pre-create page, not an inferred previous number.
                common = load(regular(args.bundle / "create" / f"db-{key}.json"))["base_session"]
                require(common == {"8000": 1214, "7997": 531}[key], "different pre-create session")
                row = compare(args, a / n, b / n, int(key), ses, step, common)
                row.update(lift_mm=lift, native=left, writer=right)
                if args.trace_layout:
                    record_layout(step, int(key), before_pair[key], (a / n, b / n), row)
                cli.save(step / ("observation-" + key + ".json"), row)
                results.append(row)
                print("move", lift, key, row["previous_pages"], row["strict"], flush=True)
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for key in ("source", "bin", "schema", "entry", "install", "bundle", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--allow-system-wer", action="store_true")
    parser.add_argument("--mode", choices=("x5", "move", "all"), default="all")
    parser.add_argument("--trials", type=int, choices=range(1, 21), default=20)
    parser.add_argument(
        "--trace-layout", action="store_true", help="Archive changed AMS pages after every save"
    )
    parser.add_argument("--geometry", choices=("original", "aligned", "both"), default="original")
    parser.add_argument(
        "--cache-trials",
        action="store_true",
        help="Run six independent native controls in addition to scored rounds",
    )
    args = parser.parse_args()
    if args.cache_trials and (not args.trace_layout or args.mode == "move"):
        parser.error("--cache-trials requires --trace-layout and X5")
    try:
        cli.safe_environment()
        args.reader = regular(args.bin / "e3d-descriptor.exe")
        args.writer = regular(args.bin / "e3d-write.exe")
        local(args.schema)
        args.host = tty.inspect_host(
            local(args.install), regular(args.entry), allow_system_wer=args.allow_system_wer
        )
        require(not args.host["blockers"], "Design unavailable")
        cases, pins = cli.disk_inputs(local(args.bundle), "create")
        baseline = manifest(args.source.parent)
        require(
            baseline == load(regular(args.bundle.parent / "baseline.json"))
            and snapshot_pins(baseline) == pins,
            "wrong original database set",
        )
        ev = cases["create"]
        programs = load(regular(args.bundle.parent / "programs.json"))
        require(
            set(programs) == {"e3d-write.exe", "e3d-descriptor.exe", "pml_points.exe"}
            and all(
                digest(p) == programs[p.name]
                for p in (args.writer, args.reader, args.bin / "pml_points.exe")
            ),
            "diagnostic programs do not match the write batch",
        )
        require(
            ev.get("protocol") == "project/5"
            and ev["reader_sha256"] == digest(args.reader)
            and ev["sessions"] == {"8000": 1215, "7997": 532},
            "wrong local seed",
        )
        out = cli.fresh(
            args.out,
            args.source.parent,
            args.bin,
            args.schema,
            args.entry.parent,
            args.install,
            args.bundle,
        )
        summary = dict(
            format="ams-diagnostic/2",
            trace_layout=args.trace_layout,
            cache_trials=args.cache_trials,
            replay_allowed=False,
            rules_sha256=digest(RULES),
            points_sha256=digest(args.bin / "pml_points.exe"),
            mode=args.mode,
            trials=args.trials,
            geometry=args.geometry,
            scope="LOCAL_ONLY",
            production_accepted=False,
            g1_accepted=False,
            source=pins,
            programs={p.name: digest(p) for p in (args.reader, args.writer)},
            host=args.host,
        )
        if args.mode in ("move", "all"):
            summary["move"] = moves(args, pins, ev, cli.fresh(out / "move"))
        if args.mode in ("x5", "all"):
            summary["x5"] = x5(args, pins, ev, cli.fresh(out / "x5"))
        if args.trace_layout:
            cli.save(out / "saved.json", summary)
            import managed_reopen
            from verify_managed_drift import validate_rows, check_trials

            _, checked, seen = validate_rows(out, summary)
            if args.cache_trials:
                check_trials(out, summary, args, seen)
            summary["readbacks"] = managed_reopen.read_chain(
                out, args, summary, checked, seen, capture=True
            )
        require(
            tty.inspect_host(args.install, args.entry, allow_system_wer=args.allow_system_wer) == args.host
            and all(digest(args.bin / name) == h for name, h in programs.items())
            and manifest(args.source.parent) == baseline,
            "input, host or program drift",
        )
        cli.save(out / "summary.json", summary)
        groups = [
            summary.get("move", []),
            summary.get("x5", {}).get("create", []),
            summary.get("x5", {}).get("continuation", []),
        ]
        print("Local comparisons only", [(sum(r["strict"] for r in rows), len(rows)) for rows in groups])
        if summary.get("x5", {}).get("missing_seeds"):
            return 2
        return int(
            any(not r["strict"] for rows in groups for r in rows)
            or any(not r["engineering"] for r in summary.get("readbacks", []))
        )
    except tty.ERRORS + (struct.error,) as error:
        parser.exit(2, f"BLOCKED: {error}\n")


if __name__ == "__main__":
    sys.exit(main())
