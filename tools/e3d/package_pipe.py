"""Build and independently reopen local E3D writer and offline comparison archives."""

import argparse
import hashlib
import json
import re
import subprocess
import sys
import zipfile
from pathlib import Path

from compare_combined import files as combined_files
from compare_demo_pipe import PIPES, comparison_files, require
from compare_equipment import files as equipment_files
from compare_extended import PIPES as EXT
from compare_pipe_delete import files as deletion_files
from compare_reconnect import files as reconnect_files
from compare_rotate import files as rotate_files, verify_rotation
from compare_turn import files as turn_files
from verify_pipe_evidence import value, verify

TOOLS = Path(__file__).resolve().parent
REPO = TOOLS.parent.parent
BASE = [
    "project_parity_fixture.ps1",
    "project_runtime.ps1",
    "project_write_checks.ps1",
    "demo_runtime.ps1",
    "demo_elements.ps1",
    "write_demo_pipe.ps1",
    "verify_demo_pipe.ps1",
    "verify_extended.ps1",
    "verify_equipment.ps1",
    "equipment_create.mac",
    "equipment_reconnect.mac",
    "equipment_reconnect_head.mac",
    "equipment_reconnect_head_offset.mac",
    "equipment_reconnect_offset.mac",
    "reconnect_head_offset.json",
    "reconnect_equipment_offset.json",
    "reconnect_head.json",
    "reconnect_equipment.json",
    "verify_reconnect.ps1",
    "reconnect_rotate.json",
    "rotate_create.mac",
    "rotate_export.mac",
    "verify_rotate.ps1",
    "verify_turn.ps1",
    "verify_pipe_delete.ps1",
    "equipment_export.mac",
    "pipe_equipment.json",
    "verify_cache_edits.ps1",
    "x5_runtime.ps1",
    "copy_project_compressed.py",
    "verify_pipe_edits.ps1",
    "verify_valve_edit.ps1",
    "v2_evidence.ps1",
    "demo_pipe.md",
]
CHECKS = [
    "parity_exempt.tsv",
    "compare_demo_pipe.py",
    "compare_extended.py",
    "compare_combined.py",
    "test_combined.py",
    "compare_equipment.py",
    "test_equipment.py",
    "compare_reconnect.py",
    "test_reconnect.py",
    "compare_rotate.py",
    "compare_turn.py",
    "test_turn.py",
    "test_rotate.py",
    "compare_pipe_delete.py",
    "test_pipe_delete.py",
    "test_demo_pipe.py",
    "test_extended.py",
    "verify_pipe_evidence.py",
    "compare_edits.py",
    "verify_cache_steps.py",
    "write_evidence.py",
    "compare_pipe_edits.py",
    "compare_valve_edit.py",
    "test_pipe_evidence.py",
]
SECRET = re.compile(rb"(?i)L3_E3D_LOGIN|SYSTEM/XXXXXX|gh[pousr]_[a-zA-Z0-9]{30}|Bearer [0-9A-Za-z_=-]{25}")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def create(dest, entries, revision, history=None):
    files = {}
    with zipfile.ZipFile(dest, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as out:
        for name, source in entries:
            require(name not in files and not source.is_symlink() and source.is_file(), f"bad input {name}")
            require(
                not (
                    source.suffix.lower() in (".dll", ".bat", ".cmd")
                    or source.name == "runner.txt"
                    or re.search(r"_000[1-9]$", name)
                ),
                f"prohibited source {name}",
            )
            data = source.read_bytes()
            require(not SECRET.search(data), f"credential-like data in {source}")
            files[name] = sha(data)
            out.writestr(name, data)
        manifest = dict(revision=revision, files=files)
        if history:
            manifest["historical_evidence"] = history
        out.writestr("manifest.json", json.dumps(manifest, indent=2))
    unpack = dest.parent / "unpacked" / dest.stem
    unpack.mkdir(parents=True)
    with zipfile.ZipFile(dest) as archive:
        require(archive.testzip() is None and len(archive.namelist()) == len(files) + 1, "bad zip")
        for name in archive.namelist():
            path = (unpack / name).resolve()
            require(path.is_relative_to(unpack.resolve()) and not path.exists(), "invalid member")
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as f:
                f.write(archive.read(name))
    require(
        all(sha((unpack / n).read_bytes()) == v for n, v in value(unpack / "manifest.json")["files"].items()),
        "hash mismatch",
    )
    print(dest, len(files) + 1, sha(dest.read_bytes()), flush=True)
    return unpack


def program(bin_dir, demos):
    for shape in PIPES:
        yield f"examples/{shape.lower()}.json", demos / shape / "writer/pipe.ops.json"
    for name in ("e3d-descriptor.exe", "e3d-write.exe"):
        yield "bin/" + name, bin_dir / name
    for name in BASE + CHECKS + ["extended_export.mac", "extended_create.mac"]:
        yield "tools/e3d/" + name, TOOLS / name
    for shape in PIPES:
        name = shape.lower()
        yield f"tools/e3d/demo_{name}.json", TOOLS / f"demo_{name}.json"
        stem = "pipe" if name == "straight" else name
        for op in ("create", "export"):
            mac = f"demo_{stem}_{op}.mac"
            yield "tools/e3d/" + mac, TOOLS / mac
    for case in EXT:
        name = f"pipe_{case}.json"
        yield "tools/e3d/" + name, TOOLS / name
    for path in (REPO / "schema/e3d31").rglob("*"):
        if path.is_file():
            yield path.relative_to(REPO).as_posix(), path


def cases(
    demos,
    ext,
    edits,
    lifecycle,
    valve,
    combined,
    equipment,
    reconnect,
    deletion,
    head,
    offset_head,
    offset_tail,
    rotate=None,
    turn_head=None,
    turn_tail=None,
):
    for direction, case in (("head",turn_head), ("tail",turn_tail)):
        if case:
            for relative in turn_files():
                yield f"turn-{direction}/"+relative, case/relative
    if rotate:
        for relative in rotate_files():
            yield "rotate/" + relative, rotate / relative
    for key, folder in [("head-offset", offset_head), ("tail-offset", offset_tail)]:
        if folder:
            for relative in reconnect_files(key):
                yield f"reconnect-{key}/" + relative, folder / relative
    if head:
        for relative in reconnect_files("head"):
            yield "reconnect-head/" + relative, head / relative
    if deletion:
        for relative in deletion_files():
            yield "deletion/" + relative, deletion / relative
    if reconnect:
        for relative in reconnect_files():
            yield "reconnect/" + relative, reconnect / relative
    if equipment:
        for relative in equipment_files():
            yield "equipment/" + relative, equipment / relative
    if combined:
        for relative in combined_files(combined):
            yield "combined/" + relative, combined / relative
    for name in CHECKS:
        yield "tools/e3d/" + name, TOOLS / name
    for shape in PIPES:
        root = demos / shape
        for name in [
            "database-check.json",
            "comparison.json",
            "tty-comparison.json",
            "pipe-session-diff.json",
        ]:
            yield f"{shape}/{name}", root / name
        for side in ("native", "writer"):
            names = comparison_files(shape) + ["spamap-check.json"]
            if side == "writer":
                names += ["preview.json", "commit.json", "recovery.json", "pipe.ops.json"]
            for name in names:
                yield f"{shape}/{side}/{name}", root / side / name
    for name in ("database-check.json", "comparison.json"):
        yield f"extended/{name}", ext / name
    for side in ("native", "writer"):
        for file in ("attributes.log", "check.log", *(f"{case}.rvm" for case in EXT)):
            yield f"extended/{side}/export/{file}", ext / side / "export" / file
    for session, case in enumerate(EXT, 1215):
        yield f"extended/session-{session}.json", ext / f"session-{session}.json"
        for phase in ("preview", "commit", "recovery"):
            name = f"{case}-{phase}.json"
            yield f"extended/writer/{name}", ext / "writer" / name
        for branch in value(ext / "writer" / f"{case}-commit.json")["branches"]:
            require(re.fullmatch(r"24384/[0-9]+", branch["branch"]), "bad branch identity")
            name = case + "-" + branch["branch"].replace("/", "-") + ".json"
            for side in ("writer", "native"):
                yield f"extended/{side}/{name}", ext / side / name
    if valve:
        for name in ("writer/preview.json", "writer/commit.json", "writer/ops.json", "session-1216.json"):
            yield "valve-edit/" + name, valve / name
        for side in ("native", "writer"):
            for name in (
                "export/attributes.log",
                "export/check.log",
                "export/pipe.rvm",
                "map-26736.json",
                "map-26740.json",
                "spatial.json",
            ):
                yield f"valve-edit/{side}/{name}", valve / side / name
    if lifecycle:
        for session, step in enumerate(("rename", "extend", "shorten", "turn", "remove"), 1216):
            diff = f"session-{session}.json"
            yield "lifecycle/" + diff, lifecycle / diff
            for side in ("native", "writer"):
                for name in ("attributes.log", "check.log", "pipe.rvm"):
                    file = f"{side}/export-{step}/{name}"
                    yield "lifecycle/" + file, lifecycle / file
                names = ["spatial.json", "26731.json", "26732.json"]
                if step == "turn":
                    names.append("26733.json")
                if side == "writer":
                    names += ["commit.json", "preview.json", "ops.json"]
                for name in names:
                    file = f"{side}/{step}/{name}"
                    yield "lifecycle/" + file, lifecycle / file
    if edits:
        pinned = any(edits.glob("first-*/*/*/session.json"))
        for group in ("first-0", "first-1"):
            for j in range(244, 249):
                yield f"edits/{group}/diff-{j}.json", edits / group / f"diff-{j}.json"
            for side in ("writer", "native"):
                src = edits / group / side
                for f in ("pipe.rvm", "attributes.log"):
                    yield f"edits/{group}/{side}/export/{f}", src / "export" / f
                for j in range(243, 249):
                    names = ["record.json", "map.json", "check.json", "BRAN.json"]
                    if pinned:
                        names.append("session.json")
                        if j >= 244 and (side == "native" or j == 248):
                            names.append("attributes.log")
                    if side == "writer" and 244 <= j <= 247:
                        names += ["commit.json", "preview.json", "ops.json"]
                    for f in names:
                        yield f"edits/{group}/{side}/{j}/{f}", src / str(j) / f


# Groups in the previous delivery. Reuse only data from the archive. All
# comparison scripts are taken from this checkout and run after extraction.
GROUPS = {
    "demos": "",
    "extended": "extended",
    "edits": "edits",
    "lifecycle": "lifecycle",
    "valve": "valve-edit",
    "combined": "combined",
    "equipment": "equipment",
    "reconnect": "reconnect",
    "deletion": "deletion",
    "head": "reconnect-head",
    "offset_head": "reconnect-head-offset",
    "offset_tail": "reconnect-tail-offset",
}


def reuse_evidence(args):
    source = args.prior_evidence.resolve(strict=True)
    path = source / "manifest.json"
    require(path.is_file() and not path.is_symlink(), "expected an unpacked evidence archive")
    manifest = value(path)
    require(re.fullmatch("[0-9a-f]{40}", manifest["revision"]), "bad evidence revision")
    actual = {}
    for item in source.rglob("*"):
        require(not item.is_symlink() and item.resolve().is_relative_to(source), "linked evidence")
        if item.is_file() and item != path:
            actual[item.relative_to(source).as_posix()] = sha(item.read_bytes())
    require(actual == manifest["files"], "incomplete or modified evidence archive")
    reused = []
    for name, group in GROUPS.items():
        if getattr(args, name) is None:
            setattr(args, name, source / group)
            reused.extend([group] if group else PIPES)
    require(reused, "no historical cases selected")
    history = dict(
        revision=manifest["revision"],
        manifest_sha256=sha(path.read_bytes()),
        offline_only=sorted(reused),
    )
    if "historical_evidence" in manifest:
        history["previous"] = manifest["historical_evidence"]
    return history, actual


def verify_reconnect_program(exe, root, folder, evidence, case):
    live = folder.resolve() / "writer"
    dbs = [live / "AvevaMarineSample/ams000" / f"ams{n}_0001" for n in (8000, 7997)]
    before = [sha(p.read_bytes()) for p in dbs]
    try:
        actual = subprocess.check_output(
            [
                exe / "bin/e3d-descriptor.exe",
                "verify-recovery",
                "--root",
                live,
                "--schema",
                exe / "schema/e3d31",
                "--report",
                evidence / "commit.json",
            ],
            cwd=exe,
        )
        verified = json.loads(actual)
        require(
            verified["status"] == "verified" and verified["operation"] == "reconnect_nozzle",
            f"{case} readback failed",
        )
        if case == "rotate":
            verify_rotation(verified["primary"]["rotation"])
        if case in ("reconnect", "rotate"):
            ops = "reconnect_rotate.json" if case == "rotate" else "reconnect_equipment.json"
            refusal = "extracted-rotate-stale.json" if case == "rotate" else "extracted-stale.json"
            rejected = subprocess.run(
                [
                    exe / "bin/e3d-write.exe",
                    "project-apply",
                    "--root",
                    live,
                    "--project",
                    "AMS",
                    "--mdb",
                    "/ALL",
                    "--target",
                    "/IO-EQUIP-065/B1",
                    "--schema",
                    exe / "schema/e3d31",
                    "--ops",
                    exe / "tools/e3d" / ops,
                    "--dry-run",
                    "--report",
                    root / refusal,
                ],
                cwd=exe,
                capture_output=True,
            )
            require(
                rejected.returncode == 1 and b"stale, unchanged or shared endpoint" in rejected.stderr,
                "extracted writer accepted a stale nozzle request",
            )
    finally:
        require(before == [sha(p.read_bytes()) for p in dbs], f"{case} readback or refusal changed a DB")


def verify_demo_program(exe, root, demos, docs):
    for shape in PIPES:
        sandbox = demos / shape / "writer"
        report = docs / shape / "writer/commit.json"
        out = subprocess.check_output(
            [
                exe / "bin/e3d-descriptor.exe",
                "verify-recovery",
                "--root",
                sandbox.resolve(),
                "--report",
                report,
                "--schema",
                exe / "schema/e3d31",
            ],
            cwd=exe,
        )
        require(json.loads(out)["status"] == "verified", "invalid extracted verifier")
    sample = demos / "Straight" / "writer"
    live = sample / "AvevaMarineSample/ams000/ams8000_0001"
    before = sha(live.read_bytes())
    try:
        subprocess.run(
            [
                exe / "bin/e3d-write.exe",
                "project-apply",
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--root",
                sample.resolve(),
                "--target",
                "/1RX03-MSUP",
                "--ops",
                exe / "tools/e3d/pipe_tee.json",
                "--dry-run",
                "--report",
                root / "extracted-preview.json",
                "--schema",
                exe / "schema/e3d31",
            ],
            check=True,
            cwd=exe,
        )
        preview = value(root / "extracted-preview.json")
        require(
            preview["dry_run"] and len(preview["branches"]) == 2 and preview["commit"] is None,
            "bad extracted writer",
        )
    finally:
        require(before == sha(live.read_bytes()), "preview changed database")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--prior-evidence",
        type=Path,
        help="Unpacked full evidence archive with manifest.json. Missing legacy groups replay offline only.",
    )
    for name in ("bin", "output", *GROUPS, "rotate"):
        parser.add_argument("--" + name.replace("_", "-"), required=name in ("bin", "output"), type=Path)
    parser.add_argument("--turn-head", type=Path)
    parser.add_argument("--turn-tail", type=Path)
    args = parser.parse_args()
    history = None
    historical = set()
    if args.prior_evidence:
        history, previous = reuse_evidence(args)
        historical = set(history["offline_only"])
    elif not args.demos or not args.extended:
        parser.error("--demos and --extended are required without --prior-evidence")
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
    root = args.output.resolve()
    root.mkdir(parents=True)
    result = verify(args.demos, args.extended)
    exe = create(root / f"e3d-write-win64-{revision[:8]}.zip", program(args.bin, args.demos), revision)
    docs = create(
        root / f"pipe-evidence-{revision[:8]}.zip",
        cases(
            args.demos,
            args.extended,
            args.edits,
            args.lifecycle,
            args.valve,
            args.combined,
            args.equipment,
            args.reconnect,
            args.deletion,
            args.head,
            args.offset_head,
            args.offset_tail,
            args.rotate,
            args.turn_head,
            args.turn_tail,
        ),
        revision,
        history,
    )
    if history:
        def reused(files):
            return {k: v for k, v in files.items() if k.partition("/")[0] in historical}

        require(reused(value(docs / "manifest.json")["files"]) == reused(previous), "historical data changed")

    def run(name, *args):
        return subprocess.check_output([sys.executable, "-B", docs / "tools/e3d" / name, *args], cwd=docs)

    require(json.loads(run("verify_pipe_evidence.py", docs, docs / "extended")) == result, "replay differs")
    for shape in PIPES:
        print(run("test_demo_pipe.py", docs / shape, "--shape", shape).decode().splitlines()[-1])
    print(run("test_extended.py", docs / "extended").decode().strip())
    print(run("test_pipe_evidence.py", docs, docs / "extended").decode().strip())
    if args.equipment:
        print(run("test_equipment.py", docs / "equipment").decode().strip())
        result["equipment"] = json.loads(run("compare_equipment.py", docs / "equipment"))
        result["total_creation_rows"] = result["q_att_rows"] + result["equipment"]["q_att_rows"]
        result["total_creation_models"] = result["rvm_files"] + 1
    for case, folder, end in [
        ("reconnect", args.reconnect, "tail"),
        ("reconnect-head", args.head, "head"),
        ("reconnect-head-offset", args.offset_head, "head-offset"),
        ("reconnect-tail-offset", args.offset_tail, "tail-offset"),
        ("rotate", args.rotate, None),
    ]:
        if not folder:
            continue
        evidence = docs / case
        script = "rotate" if case == "rotate" else "reconnect"
        options = ["--end", end] if end else []
        result[case.replace("-", "_")] = json.loads(run(f"compare_{script}.py", evidence, *options))
        print(run(f"test_{script}.py", evidence, *options).decode().strip())
        if case not in historical:
            verify_reconnect_program(exe, root, folder, evidence, case)
    for direction, case in (("head", args.turn_head), ("tail", args.turn_tail)):
        if case:
            evidence = docs / ("turn-"+direction)
            result["turn_"+direction] = json.loads(run("compare_turn.py", evidence, "--end", direction))
            print(run("test_turn.py", evidence, "--end", direction).decode().strip())
            verify_reconnect_program(exe, root, case, evidence / "return", "turn-"+direction)
    if args.combined:
        print(run("test_combined.py", docs / "combined", docs, docs / "extended").decode().strip())
        result["combined"] = json.loads(
            run("compare_combined.py", docs / "combined", docs, docs / "extended")
        )
    if args.deletion:
        print(run("test_pipe_delete.py", docs / "deletion").decode().strip())
        result["deletion"] = json.loads(run("compare_pipe_delete.py", docs / "deletion"))
        require(
            result["deletion"]["normalized_rvm_sha256"]
            == value(docs / "Elbow/comparison.json")["normalized_rvm_sha256"],
            "recreated elbow differs",
        )
    if args.valve:
        result["valve_edit"] = json.loads(run("compare_valve_edit.py", docs / "valve-edit", docs / "Valve"))
    if args.lifecycle:
        result["pipe_edits"] = json.loads(run("compare_pipe_edits.py", docs / "lifecycle"))
    if args.edits:
        edits = docs / "edits"
        flags = [] if "edits" in historical and not any(edits.glob("first-*/*/*/session.json")) else ["--pinned"]
        result["cache_edits"] = json.loads(run("compare_edits.py", edits, *flags))
    if "Straight" not in historical:
        verify_demo_program(exe, root, args.demos, docs)
    if history:
        result["historical_evidence"] = history
    (root / "verified.json").write_text(json.dumps(result, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
