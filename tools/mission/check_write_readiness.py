"""Read-only Windows G1 inventory. Never launch a runner, interpret a macro or open a write session."""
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
    require(project.name == "AvevaMarineSample", "wrong seed project")
    require(digest(project / "evarsAvevaMarineSample.bat") == EVARS, "unverified seed evars")
    for name in ("ams7999_0001", "amssys", "amscom"):
        regular(project / "ams000" / name)
    pin = load(regular(pin_file))
    validate_inputs({"x5_" + kind: pin})
    if kind == "variant":
        verify_source(project, pin)
    else:
        check_frozen_start(snapshot(project), pin)
    return pin["database"]


def validate_programs(programs, errors):
    for name in PROGRAMS:
        primary, secondary = (programs[role][name] for role in ("primary", "secondary"))
        if not primary or not secondary:
            continue
        if name == "core.dll" and primary == secondary:
            errors["environments"] = "two distinct core.dll files required"
        if name == "des.exe" and primary != secondary:
            errors[name] = "inconsistent shared runtime file"


def inspect_pair(primary, secondary, project, binary, *, runner=None, runner_sha256=None,
                 baseline=(None, None), variant=(None, None), active=None, reports=None, dumps=None):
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
    tools = {name: observe(name, digest, binary / name) for name in BINARIES}
    if project.name != "AvevaMarineSample":
        errors["project"] = "expected AvevaMarineSample"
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
    elif runner_hash and runner_hash in {*tools.values(), *(value for row in programs.values() for value in row.values())}:
        errors["runner"] = "runtime or CLI cannot serve as an independent guarded launcher"
    elif runner_hash and (not isinstance(runner_sha256, str) or not re.fullmatch("[0-9a-fA-F]{64}", runner_sha256)
                          or runner_hash != runner_sha256.lower()):
        errors["runner"] = "independent guarded launcher digest missing or different"
    if type(active) is not int or active < 0:
        errors["processes"] = "cannot confirm whether design sessions are idle"
    elif active:
        errors["processes"] = f"{active} design process(es) running"
    for field, path in (("wer_archive", reports), ("des_dumps", dumps)):
        if path is None:
            errors[field] = "no confirmed non-system output directory"
        else:
            location = observe(field, local, path)
            if location and not location.is_dir():
                errors[field] = "output is not a directory"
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
    # Only inspect process names. Never attach to a session or run a supplied executable.
    path = ctypes.create_unicode_buffer(32768)
    count = ctypes.WinDLL("kernel32").GetSystemDirectoryW(path, len(path))
    if not 0 < count < len(path):
        return None
    proc = subprocess.run([str(Path(path.value) / "tasklist.exe"), "/FO", "CSV", "/NH"],
                          capture_output=True, timeout=20)
    names = re.findall(rb'^"([^"]+)","[0-9]+",', proc.stdout, re.M)
    return sum(name.lower() == b"des.exe" for name in names) if proc.returncode == 0 and names else None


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
    for name in ("primary", "secondary", "project", "bin"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--runner", type=Path)
    parser.add_argument("--runner-sha256")
    for kind in ("baseline", "variant"):
        parser.add_argument("--" + kind + "-project", type=Path)
        parser.add_argument("--" + kind + "-pin", type=Path)
    args = parser.parse_args()
    try:
        require(os.name == "nt", "Windows is required for the setup inspection")
        active, reports, dumps = windows_state()
        result = inspect_pair(args.primary, args.secondary, args.project, args.bin, runner=args.runner,
                              runner_sha256=args.runner_sha256, active=active, reports=reports, dumps=dumps,
                              baseline=(args.baseline_project, args.baseline_pin),
                              variant=(args.variant_project, args.variant_pin))
        final = design_processes()
        if final != active:
            result["status"] = "BLOCKED"
            result["blockers"]["processes"] = "process count changed during inspection"
            result["active_design_processes"] = final
            for phase, keys in result["phase_blockers"].items():
                result["phase_blockers"][phase] = sorted(set(keys) | {"processes"})
    except (OSError, ValueError, TypeError, KeyError, OverflowError, RuntimeError, subprocess.SubprocessError) as exc:
        parser.exit(2, f"BLOCKED {exc}\n")
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 2 if result["blockers"] else 0


if __name__ == "__main__":
    sys.exit(main())
