"""Check Windows G1 inputs and launch prerequisites without running a supplied program."""
import argparse
import ctypes
import hashlib
import json
import mmap
import os
from pathlib import Path
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "e3d"))
from write_evidence import load, require
from write_session_pages import PAGE, descriptor, session
from write_x5_seed import check_frozen_start, snapshot, validate_inputs, verify_source

PROGRAMS = ("des.exe", "core.dll", "Core3D.dll")
BINARIES = ("e3d-write.exe", "e3d-descriptor.exe")
EVARS = "6c72d8eef6a03515b295eb3ae99eeb01030c6ac37b87526f4c7035f0d96b69e3"
EXPECTED = {7999: 242, 7997: 523, 8000: 1214}


# Independent release observations, not a digest computed from the requested runner.
RUNTIMES = {
    role: {"des.exe": "0b94792b6958e6557bc51ba066c31180ae874c42fb218fdb804a5c09cb109ad0",
           "Core3D.dll": "e43ec507026b6bbd60a3944c8b1a200e4ed16310deed9ef85d2517f64e7ad790",
           "core.dll": core}
    for role, core in (
        ("primary", "a6cf7129eace0d277ed877804109cd60322bdd7d0c62bb39ec94a05e97953c4f"),
        ("secondary", "55a6d2e5733c2b325b5effb3a1bba72a40010f13f41add4013a15d00d83e10ee"),
    )
}


def local(path):
    path = Path(path)
    require(path.is_absolute() and ".." not in path.parts, "absolute path without traversal required")
    if os.name == "nt":
        require(re.fullmatch("[D-Z]:", path.drive.upper()) and
                path.drive.upper() != os.environ.get("SystemDrive", "C:").upper(),
                "non-system drive required")
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        buf = ctypes.create_unicode_buffer(32768)
        require(kernel.GetDriveTypeW(path.anchor) == 3 and kernel.QueryDosDeviceW(path.drive, buf, len(buf))
                and buf.value.lower().startswith("\\device\\harddiskvolume"), "mapped or non-local drive")
    for part in reversed((path, *path.parents)):
        stat = part.lstat()
        require(not part.is_symlink() and not getattr(stat, "st_file_attributes", 0) & 0x400,
                "linked or reparse path")
    require(path.resolve(strict=True) == path, "redirected input")
    return path


def regular(path):
    path = local(path)
    require(path.is_file() and path.stat().st_nlink == 1, "missing or hard-linked file")
    return path


def digest(path):
    with regular(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_project(project):
    """The TTY copies the whole project, not just the three scored database files."""
    require(local(project).name == "AvevaMarineSample", "expected AvevaMarineSample")
    check_project_tree(project)


def check_project_tree(project):
    stack = [local(project)]
    while stack:
        directory = stack.pop()
        with os.scandir(directory) as entries:
            for entry in entries:
                require(not entry.name.lower().endswith(".e3dio-pending"), "project has a pending recovery")
                stat = entry.stat(follow_symlinks=False)
                require(not entry.is_symlink() and not getattr(stat, "st_file_attributes", 0) & 0x400,
                        "linked project entry")
                if entry.is_dir(follow_symlinks=False):
                    stack.append(entry.path)
                else:
                    # Windows DirEntry.stat() omits link counts. Query the file itself.
                    require(entry.is_file(follow_symlinks=False)
                            and Path(entry.path).stat(follow_symlinks=False).st_nlink == 1,
                            "hard-linked or non-regular project entry")


def database(path, number):
    path = regular(path)
    pending = path.with_name("." + path.name + ".e3dio-pending")
    require(not os.path.lexists(pending), "pending recovery")
    with path.open("rb") as stream:
        before = os.fstat(stream.fileno())
        require(before.st_size >= 2 * PAGE, "database too short")
        with mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
            page = descriptor(data, number)
            start = page * PAGE + 12
            number_on_disk = int.from_bytes(data[start:start+4], "big")
            head = session(data, page, number_on_disk)
            identity = hashlib.sha256(data).hexdigest()
    after = regular(path).stat()
    require(os.path.samestat(before, after) and
            (before.st_size, before.st_mtime_ns) == (after.st_size, after.st_mtime_ns)
            and not os.path.lexists(pending), "database changed during inspection")
    return dict(session=head["sesno"], page=head["page"], sha256=identity,
                expected=EXPECTED[number], matches=head["sesno"] == EXPECTED[number])


def seed(kind, project, pin_file):
    require(project is not None and pin_file is not None, f"missing independent {kind} project or pin")
    project = local(project)
    check_project(project)
    require(digest(project / "evarsAvevaMarineSample.bat") == EVARS, "unverified seed evars")
    for name in ("ams7999_0001", "amssys", "amscom"):
        regular(project / "ams000" / name)
    pin = load(regular(pin_file))
    validate_inputs({"x5_" + kind: pin})
    if kind == "variant":
        require("preparation_tokens" in pin, "missing independent X5 preparation tokens")
        verify_source(project, pin)
    else:
        check_frozen_start(snapshot(project), pin)
    return pin["database"]


def validate_programs(programs, errors):
    for role in programs.values():
        present = [value for value in role.values() if value]
        if len(set(present)) != len(present):
            errors["environments"] = "same file assigned to different native roles"
    for name in PROGRAMS:
        primary, secondary = (programs[role][name] for role in ("primary", "secondary"))
        if not primary or not secondary:
            continue
        if name == "core.dll" and primary == secondary:
            errors["environments"] = "two distinct core.dll files required"
        if name == "des.exe" and primary != secondary:
            errors[name] = "inconsistent shared runtime file"


def check_runner(observed, expected, reserved):
    require(observed not in reserved, "runtime or CLI cannot serve as an independent guarded launcher")
    require(isinstance(expected, str) and re.fullmatch("[0-9a-fA-F]{64}", expected)
            and observed == expected.lower(), "independent guarded launcher digest missing or different")


def check_windows(active, reports, dumps):
    errors = {}
    if type(active) is not int or active < 0:
        errors["processes"] = "cannot confirm whether design sessions are idle"
    elif active:
        errors["processes"] = f"{active} design process(es) running"
    for field, path in (("wer_archive", reports), ("des_dumps", dumps)):
        try:
            require(path is not None, "no confirmed non-system output directory")
            require(local(path).is_dir(), "output is not a directory")
        except (ValueError, OSError, RuntimeError) as error:
            errors[field] = str(error)
    return errors


def launch_check(install, runner, runner_sha256, project):
    """One fresh observation for the PowerShell entry points. No caller-supplied WER override."""
    binaries = {name: digest(install / name) for name in PROGRAMS}
    require(binaries in RUNTIMES.values(), "unknown E3D 3.1 runtime combination")
    observed = digest(runner)
    check_runner(observed, runner_sha256, binaries.values())
    check_project(project)
    require(digest(project / "evarsAvevaMarineSample.bat") == EVARS, "unverified AMS project settings")
    for name in ("amssys", "amscom"):
        regular(project / "ams000" / name)
    active, reports, dumps = windows_state()
    errors = check_windows(active, reports, dumps)
    require(not errors, "; ".join(f"{key}: {why}" for key, why in errors.items()))
    return dict(format="e3d-g1-launch-check/1", status="INSPECTED", native_started=False,
                native_preflight="NOT_RUN", licence_checked=False, production_accepted=False,
                isolation_verified=False, runner_sha256=observed, runtime_files=binaries,
                report_archive=str(reports), des_dump_folder=str(dumps), active_design_processes=active)


def inspect_pair(primary, secondary, project, binary, *, runner=None, runner_sha256=None,
                 baseline=(None, None), variant=(None, None), active=None, reports=None, dumps=None,
                 expected_programs=None):
    """File checks only. Passing the inventory never certifies runtime isolation or a licence."""
    errors = {}

    def observe(key, function, *args):
        try:
            return function(*args)
        except (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError, OverflowError, RuntimeError) as error:
            errors[key] = str(error)
            return None

    programs = {}
    for role, directory in (("primary", primary), ("secondary", secondary)):
        programs[role] = {name: observe(role + "/" + name, digest, directory / name) for name in PROGRAMS}
    validate_programs(programs, errors)
    if expected_programs is not None:
        for role, files in programs.items():
            if files != expected_programs.get(role):
                errors[role + "/version"] = "unqualified E3D 3.1 file set for this role"
    tools = {name: observe(name, digest, binary / name) for name in BINARIES}
    runtime_hashes = {v for role in programs.values() for v in role.values() if v}
    supplied = [h for h in tools.values() if h]
    if len(set(supplied)) != len(supplied) or runtime_hashes.intersection(supplied):
        errors["binaries"] = "writer and reader must be independent of one another and the runtime"
    observe("project", check_project, project)
    setup = observe("evars", digest, project / "evarsAvevaMarineSample.bat")
    if setup != EVARS:
        errors["evars"] = "missing or unverified AMS project settings"
    system = {name: observe(name, digest, project / "ams000" / name) for name in ("amssys", "amscom")}
    heads = {}
    for n in EXPECTED:
        key = str(n)
        head = observe(key, database, project / "ams000" / f"ams{n}_0001", n)
        heads[key] = head
        if head and not head["matches"]:
            errors[key] = f"expected session {head['expected']}, found {head['session']}"
    runner_hash = observe("runner", digest, runner) if runner else None
    if not runner:
        errors["runner"] = "guarded launcher not supplied"
    elif runner_hash:
        observe("runner", check_runner, runner_hash, runner_sha256, runtime_hashes | set(supplied))
    errors.update(check_windows(active, reports, dumps))
    seeds = {kind: observe(kind, seed, kind, *pair)
             for kind, pair in (("baseline", baseline), ("variant", variant))}
    if seeds["baseline"] and seeds["baseline"] == seeds["variant"]:
        errors["variant"] = "same baseline and variant database"
    common = set(errors) - {"7997", "8000", "baseline", "variant"}
    phases = {}
    for name, needed in (("read_preflight", ()), ("x5_prepare", ()), ("x5_baseline", ("baseline",)),
                         ("x5_variant", ("variant",)), ("move_setup", ("7997", "8000"))):
        phases[name] = sorted(common | (set(errors) & set(needed)))
    return dict(format="e3d-g1-readiness/1", status="BLOCKED" if errors else "INSPECTED",
                native_started=False, native_preflight="NOT_RUN", production_accepted=False,
                isolation_verified=False, licence_checked=False,
                runtime_files=programs, binaries=tools, project_files=system, evars=setup,
                heads=heads, active_design_processes=active, runner_sha256=runner_hash, seeds=seeds,
                report_archive=str(reports) if reports else None, des_dump_folder=str(dumps) if dumps else None,
                blockers=errors, phase_blockers=phases)


def design_processes():
    """Count executable names from a single local snapshot, without tasklist's WMI latency."""
    from ctypes import wintypes as w

    class ProcessEntry(ctypes.Structure):
        _fields_ = [
            ("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD),
            ("heap", ctypes.c_size_t), ("module", w.DWORD), ("threads", w.DWORD),
            ("parent", w.DWORD), ("priority", w.LONG), ("flags", w.DWORD), ("exe", w.WCHAR * 260),
        ]

    api = ctypes.WinDLL("kernel32", use_last_error=True)
    api.CreateToolhelp32Snapshot.argtypes = (w.DWORD, w.DWORD)
    api.CreateToolhelp32Snapshot.restype = w.HANDLE
    api.CloseHandle.argtypes = (w.HANDLE,)
    for fn in (api.Process32FirstW, api.Process32NextW):
        fn.argtypes = (w.HANDLE, ctypes.POINTER(ProcessEntry))
        fn.restype = w.BOOL
    handle = api.CreateToolhelp32Snapshot(2, 0)  # TH32CS_SNAPPROCESS
    if handle in (None, w.HANDLE(-1).value):
        return None
    try:
        entry = ProcessEntry()
        entry.size = ctypes.sizeof(entry)
        if not api.Process32FirstW(handle, ctypes.byref(entry)):
            return None
        count = 0
        while True:
            count += entry.exe.lower() == "des.exe"
            if not api.Process32NextW(handle, ctypes.byref(entry)):
                return count if ctypes.get_last_error() == 18 else None  # ERROR_NO_MORE_FILES
    finally:
        api.CloseHandle(handle)


def idle_count(count):
    return type(count) is int and count == 0


def design_idle():
    return idle_count(design_processes())


def windows_state():
    import winreg

    # The WER archive is independent of LocalDumps. Use the system folder,
    # even when a caller has redirected ProgramData in its own environment.
    buffer = ctypes.create_unicode_buffer(32768)
    shell = ctypes.WinDLL("shell32")
    reports = None
    if shell.SHGetFolderPathW(None, 0x23, None, 0, buffer) == 0:
        reports = Path(buffer.value) / "Microsoft/Windows/WER/ReportArchive"
    values = []
    for hive in (winreg.HKEY_LOCAL_MACHINE, winreg.HKEY_CURRENT_USER):
        for suffix in (r"\des.exe", ""):
            try:
                with winreg.OpenKey(hive, r"SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps" + suffix,
                                    0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as key:
                    path, kind = winreg.QueryValueEx(key, "DumpFolder")
                    values.append(Path(path) if kind in (winreg.REG_SZ, winreg.REG_EXPAND_SZ)
                                  and "%" not in path else None)
            except FileNotFoundError:
                continue
    dumps = values[0] if values and all(v == values[0] for v in values) else None
    active = design_processes()
    return active, reports, dumps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-launch", type=Path, metavar="INSTALL",
                        help="check a single installation, runner and system outputs before starting a TTY")
    parser.add_argument("--launch-project", type=Path, help="private AvevaMarineSample copy for this TTY")
    inventory = ("primary", "secondary", "project", "bin")
    for name in inventory:
        parser.add_argument("--" + name, type=Path)
    parser.add_argument("--runner", type=Path)
    parser.add_argument("--runner-sha256")
    for kind in ("baseline", "variant"):
        parser.add_argument("--" + kind + "-project", type=Path)
        parser.add_argument("--" + kind + "-pin", type=Path)
    args = parser.parse_args()
    try:
        require(os.name == "nt", "Windows is required for the setup inspection")
        if args.check_launch:
            require(not any(getattr(args, k) for k in (*inventory, "baseline_project", "baseline_pin",
                                                      "variant_project", "variant_pin")),
                    "single-install check cannot accept inventory options")
            require(args.runner is not None, "guarded launcher not supplied")
            require(args.launch_project is not None, "private project required for launch")
            result = launch_check(args.check_launch, args.runner, args.runner_sha256, args.launch_project)
            print(json.dumps(result, ensure_ascii=False))
            return 0
        require(not args.launch_project and all(getattr(args, name) for name in inventory),
                "supply --primary --secondary --project --bin")
        active, reports, dumps = windows_state()
        result = inspect_pair(args.primary, args.secondary, args.project, args.bin, runner=args.runner,
                              runner_sha256=args.runner_sha256, active=active, reports=reports, dumps=dumps,
                              baseline=(args.baseline_project, args.baseline_pin),
                              variant=(args.variant_project, args.variant_pin), expected_programs=RUNTIMES)
        final, final_reports, final_dumps = windows_state()
        if (final, final_reports, final_dumps) != (active, reports, dumps):
            result["status"] = "BLOCKED"
            result["blockers"]["host"] = "design processes or crash outputs changed during inspection"
            result["active_design_processes"] = final
            for phase, keys in result["phase_blockers"].items():
                result["phase_blockers"][phase] = sorted(set(keys) | {"host"})
    except (OSError, ValueError, TypeError, KeyError, OverflowError, RuntimeError, subprocess.SubprocessError) as exc:
        parser.exit(2, f"BLOCKED {exc}\n")
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 2 if result["blockers"] else 0


if __name__ == "__main__":
    sys.exit(main())
