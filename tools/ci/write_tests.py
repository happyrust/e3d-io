"""Offline GitHub checks. The native acceptance matrix is a separate run."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]

# Only these cases need an external AMS database or a full engineering project.
EXTERNAL = (
    "write::alloc::tests::overflow_and_signed_limit_never_wrap",
    "write::alloc::tests::pending_rules_choose_only_the_confirmed_sources",
    "write::alloc::tests::unconfirmed_order_keeps_eager_scan_and_matches_lazy_numbers",
    "write::spamap::end_state::tests::pending_and_committed_hunks_share_the_descriptor_decoder",
    "write::working::preview_tests::projection_failure_rolls_back_and_failed_cleanup_blocks_the_next_save",
    "write::project::connection_tests::",
    "write::project::equipment_move::interruption::interrupted_project_publication",
    "write::project::equipment_move::interruption::publication_storage_faults",
    "write::project::equipment_move::interruption::managed::interrupted_managed_connections",
)


def check(label, command, pattern, groups=1):
    print(f"::group::{label}", flush=True)
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            encoding="utf-8", errors="replace")
    print(result.stdout, flush=True)
    print("::endgroup::", flush=True)
    result.check_returncode()
    counts = [int(n) for n in re.findall(pattern, result.stdout, re.MULTILINE)]
    if len(counts) != groups or not all(counts):
        raise SystemExit(f"{label}: missing or empty test suite")
    if re.search(r"(?i)\b(?:skip|skipped):|\bskipped=\d+", result.stdout):
        raise SystemExit(f"{label}: a required test skipped its assertions")
    print(f"{label}: {sum(counts)} passed", flush=True)


def rust():
    # The fixture helpers fail closed even when a new test uses an untracked sample.
    os.environ["E3DIO_REQUIRE_FIXTURES"] = "1"
    cargo = ["cargo", "test", "--locked"]
    serial = ["--nocapture", "--test-threads=1"]
    pattern = r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored;"
    exclude = [arg for name in EXTERNAL for arg in ("--skip", name)]
    check("Writer library", cargo + ["--lib", "--", "write::", *exclude, *serial], pattern)
    check("CLI", cargo + ["--bin", "e3d-write", "--bin", "e3d-descriptor",
          "--bin", "e3d-mdb", "--", *serial], pattern, 3)
    check("Creation and recovery", cargo + [
        "--test", "write_stage12_create", "--test", "write_recovery_json", "--test", "rebuild_snapshot", "--",
        "--skip", "ams0001_is_written_word_for_word_but_for_e3d_ios_own_words", *serial,
    ], pattern, 3)


def prepare_project_tests(suite):
    if os.name != "nt" or not os.environ.get("E3DIO_EQUIPMENT_MOVE_ROOT"):
        raise SystemExit(f"{suite} requires Windows and E3DIO_EQUIPMENT_MOVE_ROOT")
    target = os.environ.get("CARGO_TARGET_DIR")
    if not target or Path(target).resolve().drive.upper() == "C:":
        raise SystemExit("Set CARGO_TARGET_DIR to a non-system location for the recovery reader")
    os.environ["E3DIO_REQUIRE_FIXTURES"] = "1"
    subprocess.run(["cargo", "build", "--locked", "--release", "--bins"], cwd=ROOT, check=True)
    os.environ["E3DIO_TEST_RECOVERY_CLI"] = str(Path(target).resolve() / "release/e3d-descriptor.exe")


def connections():
    """Run the external Windows concurrency suite on a prepared disposable AMS source."""
    prepare_project_tests("connections")
    check("Connection races", ["cargo", "test", "--locked", "--release", "--lib",
          "write::project::connection_tests::", "--", "--ignored", "--nocapture", "--test-threads=1"],
          r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored;")


def managed():
    """Exercise the public managed connection commands and subprocess interruptions."""
    prepare_project_tests("managed")
    cargo = ["cargo", "test", "--release", "--locked"]
    serial = ["--nocapture", "--test-threads=1"]
    pattern = r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored;"
    check("Managed commands", cargo + ["--test", "managed_connection", "--", "--include-ignored", *serial], pattern)
    check("Local and remote connections", cargo + ["--test", "reconnect_local", "--", "--include-ignored", *serial], pattern)
    check("Interrupted connections", cargo + ["--lib", "interrupted_managed_connections", "--", "--ignored", *serial], pattern)


def evidence():
    for directory, pattern in (("mission", "test_check_write_*.py"), ("e3d", "test_write_*.py")):
        check(directory, [sys.executable, "-s", "-B", "-m", "unittest", "discover",
                          "-s", f"tools/{directory}", "-p", pattern, "-v"], r"^Ran (\d+) tests? in ")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=("rust", "evidence", "connections", "managed"))
    suite = parser.parse_args().suite
    if os.name == "nt":
        tmp = Path(tempfile.gettempdir())
        if tmp.drive.upper() == "C:" or any(Path(os.environ[k]).resolve() != tmp for k in ("TMP", "TEMP", "TMPDIR")):
            raise SystemExit("Set TEMP, TMP and TMPDIR to the same non-system directory")
    {"rust": rust, "evidence": evidence, "connections": connections, "managed": managed}[suite]()
