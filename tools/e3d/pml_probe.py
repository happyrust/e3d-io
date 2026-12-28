"""Prepare the existing guarded read.mac preflight with just its pinned AMS inputs."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from check_write_readiness import check_project, database, digest, launch_check, local, regular
from pml_snapshot import PROBE_FILES, identity, workspace
from write_evidence import obj, require

HERE = Path(__file__).resolve().parent
REF = "24383/66458"
NAME = "/1WCC1135"


def query(exe, *args):
    result = subprocess.run([str(exe), *map(str, args)], capture_output=True, timeout=180)
    require(
        result.returncode == 0,
        result.stderr.decode("utf8", "replace")[:500]
        or result.stdout.decode("utf8", "replace")[:500]
        or "failed reader",
    )
    return json.loads(result.stdout, object_pairs_hook=obj)


def check_element(element):
    require(
        element["selected_session_number"] == 242
        and element["refno"]["display"] == REF
        and element["noun_name"] == "PIPE",
        "wrong 7999 session or preflight object",
    )
    names = [v["value"] for v in element["attributes"] if v["name"] == "NAME"]
    require(names == [NAME], "missing, duplicate or wrong preflight PIPE name")


def probe_files(project, pins):
    check_project(project)
    actual = {p.relative_to(project).as_posix() for p in project.rglob("*") if p.is_file()}
    require(actual == set(PROBE_FILES), "unexpected or missing file in the preflight project")
    for name in PROBE_FILES:
        require(digest(project / name) == pins[name], f"changed preflight input {name}")


def inspect_probe(project, binary, schema, reader_sha256, pins):
    probe_files(project, pins)
    reader = regular(binary / "e3d-descriptor.exe")
    require(digest(reader) == reader_sha256, "use the recorded descriptor for the preflight")
    db = project / "ams000/ams7999_0001"
    head = database(db, 7999)
    require(
        head["session"] == 242 and head["sha256"] == pins["ams000/ams7999_0001"], "expected 7999 session 242"
    )
    element = query(reader, "extract", "--db", db, "--schema", local(schema), "--refno", REF, "--session", 242)
    check_element(element)
    probe_files(project, pins)
    require(
        digest(reader) == reader_sha256 and database(db, 7999) == head,
        "reader or database changed during the probe",
    )
    return dict(
        format="ams-pml-probe/1",
        scope="LOCAL_ONLY",
        disk="PASS",
        native_started=False,
        pml="NOT_RUN",
        production_accepted=False,
        replay_allowed=False,
        dbno=7999,
        session=head["session"],
        page=head["page"],
        refno=element["refno"]["display"],
        noun=element["noun_name"],
        name=NAME,
        reader_sha256=reader_sha256,
        files={n: pins[n] for n in PROBE_FILES},
        bytes=sum((project / n).stat().st_size for n in PROBE_FILES),
    )


def preflight_choice(auto, folder, project, isolated=False):
    supplied = (folder is not None, project is not None)
    if auto:
        require(not any(supplied), "--auto-preflight conflicts with supplied preflight paths")
        require(isolated, "confirm the reviewed crash isolation with --isolated-crash-reporting")
        return "auto"
    require(not isolated, "--isolated-crash-reporting requires --auto-preflight")
    require(supplied[0] == supplied[1], "both --preflight and --preflight-project are required")
    return "supplied" if all(supplied) else "missing"


def check_copy(project, scratch, pins):
    """The probe may advance only the access counter of the private DESI copy."""
    check_project(scratch)
    name = "ams000/ams7999_0001"
    for relative in PROBE_FILES:
        if relative != name:
            require(digest(scratch / relative) == pins[relative], f"changed TTY input {relative}")
    before = identity(project / name)
    after = identity(scratch / name)
    require(
        before["sha256_except_expng"] == after["sha256_except_expng"] and before["expng"] <= after["expng"],
        "preflight changed the 7999 database",
    )
    return dict(before=before, after=after)


def guarded_probe(stack, args, pins, reader, runtime, runner_pin, out):
    """Leave the independent four-file source alive while the business TTY verifies it."""
    temp = local(Path(tempfile.gettempdir()))
    require(re.fullmatch(r"[D-Z]:\\[A-Za-z0-9_.\\-]+", str(temp)), "use a simple non-system TEMP path")
    shell = shutil.which("pwsh.exe")
    require(shell and Path(shell).is_absolute(), "PowerShell 7 required")
    project = stack.enter_context(workspace(args.source, pins, native=True, probe_only=True))
    info = inspect_probe(project, args.bin, args.schema, reader, pins)
    with (out / "probe.json").open("x", encoding="utf8") as f:
        json.dump(info, f, indent=2)
    host = launch_check(args.install, args.runner, runner_pin, project)
    require(host["runtime_files"] == runtime, "installation changed before preflight")
    folder = project.parent / "tty"
    require(not os.path.lexists(folder), "preflight output already exists")
    command = [
        shell,
        "-NoProfile",
        "-NonInteractive",
        "-File",
        str(regular(HERE / "test_x5_runtime.ps1")),
        "-Project",
        str(project),
        "-Scratch",
        str(folder),
        "-InstallDir",
        str(args.install),
        "-Runner",
        str(args.runner),
        "-Bin",
        str(args.bin),
        "-IsolatedCrashReporting",
    ]
    with (out / "preflight-console.log").open("xb") as stream:
        result = subprocess.run(command, cwd=project.parent, stdout=stream, stderr=subprocess.STDOUT)
    if result.returncode:
        # Diagnostic only. Do not publish an incomplete proof or pack the project copy.
        for name in ("read.log", "runtime.jsonl", "runner.pid", "preflight.json"):
            if (folder / name).exists():
                with (out / ("failed-" + name)).open("xb") as f:
                    f.write(regular(folder / name).read_bytes())
        raise ValueError(f"read-only preflight failed, no business capture: {out}")
    require(
        launch_check(args.install, args.runner, runner_pin, project) == host, "host changed during preflight"
    )
    probe_files(project, pins)
    changes = check_copy(project, folder / "AvevaMarineSample", pins)
    with (out / "probe-states.json").open("x", encoding="utf8") as f:
        json.dump(changes, f, indent=2)
    return folder, project
