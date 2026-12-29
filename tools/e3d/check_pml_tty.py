"""Compare the AMS write using an existing Design TTY or the gen-model BAT entry."""

import argparse
import hashlib
import json
import os
import re
import secrets
import shutil
import stat
from contextlib import contextmanager, nullcontext
import subprocess
import sys
import zipfile
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
from check_write_readiness import (
    RUNTIMES,
    check_project,
    check_project_tree,
    check_windows,
    design_processes as windows_design_processes,
    idle_count,
    digest,
    local,
    regular,
    windows_state,
)
from pml_snapshot import DESIGN, EVAR, EVARS, FILES, identity, rebuild, workspace
from write_evidence import require

# Reviewed gen-model entry pair (23ce67f198b5). No arbitrary commands or user-supplied macro.
ENTRY_FILES = {
    "run_ams_c_entrymacro.bat": "87a5f61e77f203f0a49285bad3a8753ea95a3521edb9001316d06f1ecf67a45c",
    "launch_detached.ps1": "48469231ca63956f1ca1a0e63dddcd5903eff35554fc2f6304e16b87ec86a87a",
}


SETUP_FILES = {
    "evars.bat": "bf21b613edff742cfce42035c41cc6541279783785b6239c57b1baf9bc3567e8",
    "set_aveva_design.bat": "de94660682b9b7803da03c748d69ab465a736ddea7022658e3f19d1581d9a086",
    "SDNF_env.bat": "d533c4401f4764460d57437ddbc066a3940ac856b12e2329c080395152f6e91c",
}
ERRORS = (
    OSError,
    RuntimeError,
    ValueError,
    KeyError,
    TypeError,
    AttributeError,
    IndexError,
    OverflowError,
    StopIteration,
    EOFError,
    subprocess.SubprocessError,
    zipfile.BadZipFile,
    zlib.error,
)


def batch_path(path):
    text = str(path)
    require(
        re.fullmatch(r"[D-Z]:\\[A-Za-z0-9_.\\-]+", text)
        and all(
            part
            and not part.endswith(".")
            and not re.match(r"(?i)^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)", part)
            for part in text[3:].split("\\")
        ),
        "use a non-system batch path with no devices, metacharacters or spaces",
    )
    return text


def check_entry(install, entry):
    require(entry.name == "run_ams_c_entrymacro.bat", "expected gen-model entry macro driver")
    batch_path(entry)
    batch_path(install)
    for name, expected in ENTRY_FILES.items():
        require(digest(entry.parent / name) == expected, f"unexpected gen-model driver: {name}")
    runtime = {name: digest(install / name) for name in ("des.exe", "core.dll", "Core3D.dll")}
    require(runtime in RUNTIMES.values(), "unrecognized Design runtime")
    for name, expected in SETUP_FILES.items():
        require(digest(install / name) == expected, f"unexpected Design setup: {name}")
    for name in ("PMLLIB", "PMLUI"):
        require(local(install / name).is_dir(), f"missing Design {name}")
    return runtime


APS_EVARS = "27eb1aee66c01c6497851e6e80334ebe5b734367bb8d556534ec40f292edb1cb"


def driver_receipt(output, code, project, program, *, mdb="/ALL", project_code="AMS"):
    """The detached helper removes its PID file after a normal wait. Check stdout instead."""
    require(
        (project_code, mdb) in (("AMS", "/ALL"), ("AMS", "/E3DIO"), ("APS", "/E3DIO")),
        "unknown project or MDB for receipt",
    )
    evar = EVAR if project_code == "AMS" else "evarsAvevaPlantSample.bat"
    require(type(code) is int, "invalid entry macro driver status")
    require(code == 0, f"entry macro driver failed: 0x{code & 0xFFFFFFFF:08X}")
    receipt = re.compile(r"^\s*(?:e3d\s+project\s+(?:root|evars)\b|===\s*e3d\s+tty\b|detached\s+pid\b)", re.I)
    lines = [s for s in output.decode("ascii", "replace").splitlines() if receipt.match(s)]
    require(len(lines) == 6, "missing or repeated TTY receipt")
    match = re.fullmatch(r"detached pid=([1-9][0-9]*)", lines[3])
    require(
        match
        and lines
        == [
            f"E3D project root: {project}",
            f"E3D project evars: {project / evar}",
            f"=== E3D TTY project={project_code} mdb={mdb} macro={program.as_posix()} ===",
            lines[3],
            lines[3] + " exit=0",
            "=== E3D TTY EXIT CODE: 0 ===",
        ],
        "wrong project, MDB, macro, PID or Design exit sequence",
    )
    return {"exit_code": code, "lines": lines}


def checked_driver(output, code, project, program, folder, *, mdb="/ALL", project_code="AMS"):
    receipt = driver_receipt(output, code, project, program, mdb=mdb, project_code=project_code)
    cli.save(folder / "driver.json", receipt)
    return int(receipt["lines"][3].split("=")[1])


def check_exit(output, code, project, program, *, mdb="/ALL"):
    receipt = driver_receipt(output, code, project, program, mdb=mdb)
    return int(receipt["lines"][3].split("=")[1])


CUSTOM_EVARS = (
    b'@set "BOCDATA=%AVEVA_APPLICATION_DATA%"\r\n'
    b'@set "AVEVA_DESIGN_LOG=%AVEVA_DESIGN_USER%AvevaAbaLog.txt"\r\n'
)


def environment(project, install, program, *, project_code="AMS"):
    """Only per-process overrides. Keep the existing entry's normal sign-in unchanged."""
    if project_code == "APS":
        evar = "evarsAvevaPlantSample.bat"
        require(
            project.name == "AvevaPlantSample" and digest(project / evar) == APS_EVARS,
            "wrong APS project settings",
        )
        check_project_tree(project)
    else:
        evar = EVAR
        require(
            project_code == "AMS" and project.name == "AvevaMarineSample" and digest(project / evar) == EVARS,
            "wrong AMS project settings",
        )
        check_project(project)
    parent = local(project.parent)
    require(
        parent.name.startswith("e3dio-pml-") and parent.parent == Path(os.environ["TEMP"]),
        "refusing a non-private project",
    )
    require(not os.path.lexists(parent / "custom_evars.bat"), "unexpected project override")
    work = local(program.parent)
    require(
        work.parent == parent and work.name.startswith("read-") and regular(program).name == "run.mac",
        "expected a new run.mac next to the private project",
    )
    for p in (project, install, program):
        batch_path(p)
    # Keep the existing sign-in but never print it or pass shell syntax through the BAT.
    require(not re.search(r'["&|<>()^%!\r\n]', os.environ.get("L3_E3D_LOGIN", "")), "unsafe BAT input")
    drop = (
        "AVEVA_DESIGN_",
        "PDMS",
        "AMS",
        "APS",
        "ACP",
        "SCB",
        "ZDJ",
        "L3_E3D_",
        "MDS_SUPPORT_",
        "PSMODULEANALYSISCACHEPATH",
    )
    env = {
        k: v for k, v in os.environ.items() if k.upper() == "L3_E3D_LOGIN" or not k.upper().startswith(drop)
    }
    dirs = {}
    for name in (
        "user",
        "work",
        "application",
        "defaults",
        "log",
        "tmp",
        "home",
        "appdata",
        "localappdata",
        "plots",
        "reports",
    ):
        path = work / name
        path.mkdir()
        dirs[name] = str(local(path))
    # The stock evars unconditionally assigns BOC data to Public Documents.
    # Its documented project override runs last, only under this fresh sandbox.
    with (parent / "custom_evars.bat").open("xb") as f:
        f.write(CUSTOM_EVARS)
    windows = Path(os.environ["SystemRoot"]) if os.name == "nt" else Path("/windows")
    system = windows / "System32"
    env.update(
        PATH=os.pathsep.join(map(str, (system, windows, system / "Wbem", system / "WindowsPowerShell/v1.0"))),
        AVEVA_DESIGN_INSTALLED_DIR=str(install) + "\\",
        AVEVA_DESIGN_PLOTS=dirs["plots"] + "\\",
        AVEVA_DESIGN_REP_DIR=dirs["reports"] + "\\",
        HOMEDRIVE=work.drive,
        HOMEPATH=dirs["home"][len(work.drive) :],
        DOTNET_CLI_HOME=dirs["home"],
        XDG_CACHE_HOME=dirs["localappdata"],
        XDG_CONFIG_HOME=dirs["appdata"],
        L3_E3D_INSTALL_DIR=str(install),
        L3_E3D_PROJECTS_DIR=str(parent),
        L3_E3D_PROJECT=project_code,
        L3_E3D_PROJECT_NAME=project.name,
        L3_E3D_MDB="/ALL",
        L3_E3D_PROJECT_EVAR=str(project / evar),
        L3_E3D_PID_FILE=str(work / "tty.pid"),
        L3_E3D_TIMEOUT_SECONDS="180",
        **{project_code + "000": str(project / (project_code.lower() + "000"))},
        TEMP=dirs["tmp"],
        TMP=dirs["tmp"],
        TMPDIR=dirs["tmp"],
        HOME=dirs["home"],
        USERPROFILE=dirs["home"],
        APPDATA=dirs["appdata"],
        LOCALAPPDATA=dirs["localappdata"],
        AVEVA_DESIGN_USER=dirs["user"] + "\\",
        AVEVA_DESIGN_WORK=dirs["work"] + "\\",
        AVEVA_DESIGN_DFLTS=dirs["defaults"] + "\\",
        AVEVA_APPLICATION_DATA=dirs["application"] + "\\",
        AVEVA_DESIGN_LOG=str(work / "log/design.log"),
        AVEVA_DESIGN_ABA_LOG=dirs["log"] + "\\",
        PDMSUSER=dirs["user"],
        PDMSWK=dirs["work"],
        PDMSLOG=dirs["log"],
        PSModuleAnalysisCachePath=str(work / "module-cache"),
    )
    return env


def inspect_host(install, entry, *, allow_system_wer=False):
    runtime = check_entry(install, entry)
    active, reports, dumps = windows_state()
    blockers = check_windows(active, reports, dumps)
    # WER is OS-managed, independent of the project's data and of des.exe LocalDumps.
    system_wer = Path(
        os.environ.get("SystemDrive", "C:") + "/ProgramData/Microsoft/Windows/WER/ReportArchive"
    )
    if allow_system_wer and reports == system_wer and reports.is_dir():
        blockers.pop("wer_archive", None)
    return dict(
        runtime_files=runtime,
        entry_files=ENTRY_FILES,
        setup_files=SETUP_FILES,
        active_design_processes=active,
        report_archive=str(reports) if reports else None,
        des_dump_folder=str(dumps) if dumps else None,
        allow_system_wer=allow_system_wer,
        blockers=blockers,
    )


def launch(install, entry, project, program, expected, host):
    require(not host["blockers"], "unsafe host or busy Design")

    def unchanged():
        return inspect_host(install, entry, allow_system_wer=host.get("allow_system_wer", False)) == host

    require(
        regular(program).read_bytes() == expected and not os.path.lexists(program.parent / "attributes.log"),
        "changed macro or reused log",
    )
    require(unchanged(), "unsafe host, busy Design or changed runtime")
    env = environment(project, install, program)
    cmd = Path(os.environ["SystemRoot"]) / "System32/cmd.exe"
    require(cmd.is_absolute() and cmd.is_file(), "Windows command processor unavailable")
    require(
        unchanged()
        and not os.path.lexists(program.parent / "attributes.log")
        and regular(program).read_bytes() == expected,
        "host or macro changed before launch",
    )
    proc = subprocess.run(
        [str(cmd), "/d", "/v:off", "/c", batch_path(entry), program.as_posix()],
        cwd=program.parent,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=260,
    )
    # Validate the entire transcript first. Only the six approved lines may leave this process.
    pid = checked_driver(proc.stdout, proc.returncode, project, program, program.parent)
    require(
        unchanged() and regular(program).read_bytes() == expected,
        "host or macro changed during readback",
    )
    return pid


def handoff(ev, folder, token):
    """Bind a fresh, non-terminating query to the selected commit, not just a pipe name."""
    case = ev["case"]
    require(token != ev["token"], "reused archive token")
    text = cli.render(case, token, folder)
    first, *queries, end = text.splitlines()
    require(
        first == f'ALPHA LOG "{folder.as_posix()}/attributes.log" OVER'
        and end == "FINISH"
        and queries[-1] == "ALPHA LOG END",
        "unexpected macro framing",
    )
    program = ("\n".join([first.removesuffix(" OVER"), *queries]) + "\n").encode("ascii")
    request = dict(
        format="ams-existing-tty/1",
        case=case,
        token=token,
        operation_id=ev["operation_id"],
        databases=ev["databases"],
        sessions=ev["sessions"],
        session_details=ev["session_details"],
        macro_sha256=hashlib.sha256(program).hexdigest(),
        pml="NOT_RUN",
        native_started=False,
        production_accepted=False,
        g1_accepted=False,
        replay_allowed=False,
    )
    return program, request


def prepare(ev, out):
    program, request = handoff(ev, out, secrets.token_hex(16))
    require(not os.path.lexists(out / "attributes.log"), "reused log")
    with (out / "readback.mac").open("xb") as f:
        f.write(program)
    cli.save(out / "request.json", request)
    print(
        json.dumps(
            dict(
                case=ev["case"],
                sessions=ev["sessions"],
                pml="NOT_RUN",
                macro=(out / "readback.mac").as_posix(),
                request_sha256=digest(out / "request.json"),
            )
        )
    )
    return 0


def checked_request(args, ev):
    folder = local(args.prepared)
    receipt = regular(folder / "request.json")
    pin = digest(receipt)
    given = cli.load(receipt)
    token = given["token"]
    program, request = handoff(ev, folder, token)
    require(
        json.dumps(given, sort_keys=True, allow_nan=False) == json.dumps(request, sort_keys=True)
        and regular(folder / "readback.mac").read_bytes() == program
        and digest(receipt) == pin,
        "wrong request or changed macro",
    )
    return token, pin


def compare_supplied(args, ev, states=None, ticket=None):
    token, pin = checked_request(args, ev)
    require(ticket is None or ticket == (token, pin), "query changed during readback")
    folder = args.prepared
    log = regular(args.log or folder / "attributes.log")
    require(log.stat().st_size <= 1024 * 1024, "oversized TTY log")
    result = cli.verify_log(ev, log.read_bytes(), token)
    require(
        digest(log) == result["log_sha256"] and checked_request(args, ev) == (token, pin),
        "log or request changed during comparison",
    )
    result.update(g1_accepted=False, native_started=False, request_sha256=pin, databases=ev["databases"])
    protected = (args.source, args.bin, args.schema) if states else ()
    out = cli.fresh(args.out, args.bundle, folder, *protected)
    if states:
        cli.save(out / "states.json", states)
    cli.save(out / "result.json", result)
    rows = result["comparisons"]
    report = dict(
        environment="已有 TTY 日志，来源未独立验证",
        complete_sequence=False,
        requested=[ev["case"]],
        fields=len(rows),
        not_run=[],
        receipt_sha256=pin,
        cases=[dict(case=ev["case"], mismatches=[r for r in rows if not r["matched"]])],
    )
    with (out / "index.html").open("x", encoding="utf8", newline="\n") as page:
        page.write(cli.audit_html(report, [result]))
    # Match the existing manual-compare convention: no process receipt, no green native exit.
    return 1 if cli.describe(result) else 2


# This AMS dictionary supplies the missing 20 PIPE, 22 BRAN and 4 ELBO UDAs.
# The original frozen 16-file disk snapshot and the G1 collector remain unchanged.
COMMUNICATION = "ams000/amscom"
DICTIONARY = "ams000/ams5100_0001"
DICTIONARY_PIN = "e333695c557f2da4bd22b2545b38d116c1a5d7f27fc3bbc4edb193f38078c508"


@contextmanager
def query_inputs(source, project, *, _diagnostic_db=None):
    """Add a separate dictionary, protect only private copies and restore bits before cleanup."""
    require(
        local(source) != local(project)
        and project.parent.parent == Path(os.environ["TEMP"])
        and project.parent.name.startswith("e3dio-pml-"),
        "private TTY project required",
    )
    require(_diagnostic_db in (None, "move", "ams000/ams7999_0001"), "unrecognized diagnostic")
    original = local(source / DICTIONARY)
    pending = original.with_name("." + original.name + ".e3dio-pending")
    require(
        not os.path.lexists(pending) and original.stat().st_size == 169984,
        "pending recovery or wrong AMS dictionary size",
    )
    local(project / "ams000")
    copy = project / DICTIONARY
    with original.open("rb") as src, copy.open("xb") as dst:
        shutil.copyfileobj(src, dst)
    require(digest(copy) == DICTIONARY_PIN, "wrong AMS 5100 dictionary")
    protected = {}
    try:
        for name in (*FILES, DICTIONARY):
            # Design needs write access to COM and its two active design files.
            if _diagnostic_db and name in ("ams000/amssys", _diagnostic_db):
                continue
            if name == COMMUNICATION or name in DESIGN.values():
                continue
            f = regular(project / name)
            info = f.stat()
            protected[name] = info
            f.chmod(stat.S_IREAD)
        yield
    finally:
        require(
            os.name != "nt" or design_idle(),
            f"cannot confirm Design is idle; inspect retained workspace {project.parent}",
        )
        for name, info in protected.items():
            f = regular(project / name)
            require(os.path.samestat(info, f.stat()), f"replaced private file {name}")
            f.chmod(info.st_mode)
        with local(original).open("rb") as src:
            require(
                hashlib.file_digest(src, "sha256").hexdigest() == DICTIONARY_PIN
                and not os.path.lexists(pending),
                "AMS dictionary changed during query",
            )
        require(digest(copy) == DICTIONARY_PIN, "TTY changed the copied dictionary")
        copy.unlink()


COM_SLOTS = {"52": (*range(12, 19), 49, 50, 57), "89": (49, 50, 57), "119": (49, 50, 57)}


def check_communication(original, current):
    """AMS /ALL session bookkeeping observed on this fixture, not a design edit."""
    require(len(current) == len(original) >= 120 * 2048, "COM length changed or invalid")
    # 2048-byte pages, zero-based 32-bit words. No free-form changes elsewhere.
    masked = bytearray(current)
    changed = {}
    for page, slots in COM_SLOTS.items():
        changed[str(page)] = []
        for word in slots:
            pos = 2048 * int(page) + 4 * word
            if original[pos : pos + 4] != current[pos : pos + 4]:
                changed[str(page)].append(word)
                masked[pos : pos + 4] = original[pos : pos + 4]
    require(masked == original, "COM changed outside the isolated AMS session slots")
    return {key: words for key, words in changed.items() if words}


def post_read(project, args, ev, pins):
    check_project(project)
    states = {key: identity(project / name) for key, name in DESIGN.items()}
    cli.check_states(ev, states)
    dependencies = {}
    for name in FILES:
        if name in DESIGN.values():
            continue
        path = regular(project / name)
        if name == COMMUNICATION:
            original = local(args.source / name).read_bytes()
            require(hashlib.sha256(original).hexdigest() == pins[name], "wrong COM baseline")
            require(path.stat().st_size == len(original), "COM length changed")
            current = path.read_bytes()
            dependencies[name] = dict(
                before=pins[name],
                after=hashlib.sha256(current).hexdigest(),
                changed_words=check_communication(original, current),
            )
        else:
            require(digest(path) == pins[name], f"changed dependency {name}")
            dependencies[name] = dict(before=pins[name], after=pins[name])
    dictionary = digest(project / DICTIONARY)
    require(dictionary == DICTIONARY_PIN, "TTY changed the copied dictionary")
    dependencies[DICTIONARY] = dict(before=DICTIONARY_PIN, after=dictionary)
    require(cli.confirmed(args.bundle / args.case) == ev, "archived evidence changed during TTY")
    return dict(before=ev["state"], after=states, dependencies=dependencies)


def design_processes():
    require(os.name == "nt", "interactive staging requires Windows Design TTY")
    return windows_design_processes()


def design_idle():
    return idle_count(design_processes())


def session(args, ev, pins):
    """Expose the rebuilt copy for one operator-led query; never start, stop or attach to Design."""
    ticket = checked_request(args, ev)
    require(not os.path.lexists(args.prepared / "attributes.log"), "use a new prepare directory")
    require(
        not os.path.lexists(args.out) and not args.out.is_relative_to(args.prepared),
        "choose a new independent comparison directory",
    )
    local(args.out.parent)
    source, binary, schema = local(args.source), local(args.bin), local(args.schema)
    require(
        not any(
            args.prepared.is_relative_to(d) or args.out.is_relative_to(d)
            for d in (source, binary, schema, args.bundle)
        ),
        "keep logs and reports outside the inputs",
    )
    require(design_idle(), "close Design before staging the private copy")
    with workspace(source, pins, native=True) as project:
        folder = args.bundle / args.case
        rebuild(source, folder, ev, project, pins)
        cli.verify_disk_again(project, binary, schema, ev, folder)
        require(checked_request(args, ev) == ticket, "query changed during preparation")
        require(not os.path.lexists(args.prepared / "attributes.log"), "unexpected log before handoff")
        with query_inputs(source, project):
            input(
                f"Private project: {project}\n"
                f"Projects directory: {project.parent}\n"
                f"Use an isolated non-system-drive TTY only, AMS /ALL, with {project / EVAR}.\n"
                f'Run: $M "{(args.prepared / "readback.mac").as_posix()}"\n'
                "Close that TTY without saving. Press Enter only after it has closed: "
            )
            require(design_idle(), "Design still active; cannot confirm the final state")
            states = post_read(project, args, ev, pins)
    return compare_supplied(args, ev, states, ticket)


def run_entry(args, ev, pins, shared=None):
    """One ordinary BAT invocation, never a G1 or production result."""
    require(os.name == "nt", "Windows Design TTY required")
    source, bundle = local(args.source), local(args.bundle)
    binary, schema = local(args.bin), local(args.schema)
    install, entry = local(args.install), regular(args.entry)
    out = cli.fresh(args.out, source, bundle, binary, schema, install, entry.parent)
    result = dict(
        format="ams-entry-tty/1",
        case=args.case,
        sessions=ev["sessions"],
        session_details=ev["session_details"],
        operation_id=ev["operation_id"],
        scope="ENTRY_TTY_ONLY",
        production_accepted=False,
        g1_accepted=False,
        replay_allowed=False,
        disk="NOT_RUN",
        pml="NOT_RUN",
        native_started=False,
    )
    try:
        host = inspect_host(install, entry, allow_system_wer=args.allow_system_wer)
        cli.save(out / "host.json", host)
        if host["blockers"]:
            # A handoff needs no project copy.
            result.update(status="BLOCKED", blockers=host["blockers"])
            prepare(ev, out)
            return 2
        context = nullcontext(shared) if shared is not None else workspace(source, pins, native=True)
        with context as project:
            rebuild(source, bundle / args.case, ev, project, pins)
            cli.verify_disk_again(project, binary, schema, ev, bundle / args.case)
            result.update(disk="PASS", fields=len(ev["comparisons"]), databases=ev["databases"])
            token = secrets.token_hex(16)
            require(token != ev["token"], "repeated invocation")
            stage = cli.fresh(project.parent / ("read-" + token))
            program = stage / "run.mac"
            expected = cli.render(args.case, token, stage).encode("ascii")
            with program.open("xb") as f:
                f.write(expected)
            with query_inputs(source, project):
                result.update(native_started=None, token=token)
                try:
                    pid = launch(install, entry, project, program, expected, host)
                    result.update(native_started=True, pid=pid)
                finally:
                    for name in ("run.mac", "attributes.log", "driver.json"):
                        path = stage / name
                        if path.exists():
                            require(regular(path).stat().st_size <= 1024 * 1024, "oversized driver evidence")
                            with (out / name).open("xb") as f:
                                f.write(path.read_bytes())
                cli.save(out / "states.json", post_read(project, args, ev, pins))
                response = cli.verify_log(ev, regular(out / "attributes.log").read_bytes(), token)
        result.update(
            status="COMPARED",
            pml="READ",
            provenance="gen-model-entry",
            comparison=response["comparison"],
            comparisons=response["comparisons"],
            log_sha256=response["log_sha256"],
        )
        return cli.describe(result)
    except ERRORS + (KeyboardInterrupt,) as exc:
        result.update(
            status="BLOCKED",
            reason=str(exc),
            pml="NOT_RUN" if result["native_started"] is False else "UNJUDGED",
        )
        raise
    finally:
        cli.save(out / "result.json", result)
        if result.get("status") == "BLOCKED":
            print(json.dumps(result, ensure_ascii=False))


def reset_query_copy(project, source, pins, out):
    require(design_idle(), "Design still active after query")
    # Only this run created these files; all source files are read-only inputs.
    custom = regular(project.parent / "custom_evars.bat")
    require(custom.read_bytes() == CUSTOM_EVARS, "unexpected override after TTY")
    custom.unlink()
    # Use a fresh, independent COM file for each login. Never alter the installed project.
    com = regular(project / COMMUNICATION)
    states = cli.load(regular(out / "states.json"))
    require(digest(com) == states["dependencies"][COMMUNICATION]["after"], "stale COM file")
    com.unlink()
    with local(source / COMMUNICATION).open("rb") as src, com.open("xb") as dst:
        shutil.copyfileobj(src, dst)
    require(digest(com) == pins[COMMUNICATION], "wrong COM copy")
    for key, name in DESIGN.items():
        require(identity(project / name) == states["after"][key], "private design changed after TTY")
        regular(project / name).unlink()


def run_sequence(args, cases, pins):
    """One dependency copy. Close Design before replacing either private design file."""
    source, bundle = local(args.source), local(args.bundle)
    install, entry = local(args.install), regular(args.entry)
    out = cli.fresh(args.out, source, bundle, local(args.bin), local(args.schema), install, entry.parent)
    results = []
    blocked = reason = None
    tokens = {ev["token"] for ev in cases.values()}
    code = 2
    try:
        host = inspect_host(install, entry, allow_system_wer=args.allow_system_wer)
        if host["blockers"]:
            cli.save(out / "blocked.json", host)
            raise ValueError(str(host["blockers"]))
        require(tuple(cases) == cli.ORDER, "incomplete or reordered TTY batch")
        with workspace(source, pins, native=True) as project:
            for case, ev in cases.items():
                blocked = case
                step = argparse.Namespace(**{**vars(args), "case": case, "out": out / case})
                code = run_entry(step, ev, pins, shared=project)
                result = cli.load(regular(step.out / "result.json"))
                if code == 2:
                    raise ValueError(result.get("reason") or str(result.get("blockers", "blocked")))
                require(
                    code in (0, 1)
                    and result.get("status") == "COMPARED"
                    and result.get("case") == case
                    and result.get("native_started") is True
                    and result.get("comparison") == ("DIFFERENT" if code else "MATCH")
                    and result.get("operation_id") == ev["operation_id"],
                    f"{case}: incomplete TTY capture",
                )
                require(cli.load(regular(step.out / "host.json")) == host, "host changed between steps")
                require(result["token"] not in tokens, "repeated TTY token")
                tokens.add(result["token"])
                results.append(result)
                blocked = None
                if code or case == cli.ORDER[-1]:
                    break
                reset_query_copy(project, source, pins, step.out)
    except ERRORS + (KeyboardInterrupt,) as exc:
        code = 2
        reason = str(exc) or type(exc).__name__
        if exc.__context__ is not None:
            reason = f"{exc.__context__}; {reason}"
    summary = dict(
        format="ams-entry-batch/1",
        scope="ENTRY_TTY_ONLY",
        g1_accepted=False,
        production_accepted=False,
        cases=[v["case"] for v in results],
        not_run=list(cases)[len(results) + int(blocked is not None) :],
        fields=sum(len(v["comparisons"]) for v in results),
        differences=sum(not field["matched"] for v in results for field in v["comparisons"]),
        comparison=("MATCH", "DIFFERENT", "BLOCKED")[code],
    )
    if code == 2:
        summary.update(reason=reason, blocked_case=blocked)
    cli.save(out / "summary.json", summary)
    print(json.dumps(summary))
    return code


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "action",
        choices=("run", "prepare", "session", "compare"),
        help="run BAT, prepare query, stage private session or compare a supplied log",
    )
    parser.add_argument("--case", choices=(*cli.ORDER, "all"), default="create")
    parser.add_argument("--bundle", type=Path, required=True, help="trusted disk evidence bundle")
    parser.add_argument("--out", type=Path, required=True, help="new, independent output directory")
    parser.add_argument("--prepared", type=Path, help="local prepare output for compare or session")
    parser.add_argument(
        "--log", type=Path, help="returned attributes.log (defaults to the prepared directory)"
    )
    disk_args = ("source", "bin", "schema")
    for name in disk_args + ("install", "entry"):
        parser.add_argument(
            "--" + name, type=Path, help="run and session" if name in disk_args else "run only"
        )
    parser.add_argument(
        "--allow-system-wer",
        action="store_true",
        help="permit the standard Windows error archive for ordinary TTY runs only",
    )
    args = parser.parse_args(argv)
    if args.case == "all" and args.action != "run":
        parser.error("--case all requires run")
    if args.allow_system_wer and args.action != "run":
        parser.error("--allow-system-wer only applies to run")
    required = {
        "run": (*disk_args, "install", "entry"),
        "prepare": (),
        "session": (*disk_args, "prepared"),
        "compare": ("prepared",),
    }[args.action]
    for key in (*disk_args, "install", "entry", "prepared"):
        if bool(getattr(args, key)) != (key in required):
            parser.error(f"{args.action}: --{key} is " + ("required" if key in required else "not allowed"))
    if args.log and args.action != "compare":
        parser.error("--log is only valid for compare")
    try:
        cli.safe_environment()
        if args.case == "all":
            cases, pins = cli.disk_inputs(local(args.bundle), None)
            return run_sequence(args, cases, pins)
        cases, pins = cli.disk_inputs(local(args.bundle), args.case)
        ev = cases[args.case]
        if args.action == "prepare":
            # Validate before mkdir; a rejected output must leave no partial query directory.
            cli.render(args.case, ev["token"], args.out)
            return prepare(ev, cli.fresh(args.out, args.bundle))
        if args.action == "compare":
            return compare_supplied(args, ev)
        if args.action == "session":
            return session(args, ev, pins)
        return run_entry(args, ev, pins)
    except ERRORS as exc:
        parser.exit(2, f"BLOCKED: {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
