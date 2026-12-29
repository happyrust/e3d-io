"""One independent AMS /ALL write root. Only the two published files enter the TTY snapshots."""

from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import shutil
import tempfile

from check_write_readiness import local, regular, digest, design_idle
from pml_snapshot import FILES, stop_cleanup
from write_evidence import require


AMS = "AvevaMarineSample"
DICT = "ams000/ams5100_0001"
AMS_DESIGN = (7324, 7329, 7330, 7331, 7332, 7333, 7334, 7350, 7352, 7353, 7354, 7356, 7741)
ACP_DESIGN = (250705, 7009, 7011, 7015, 7022, 7048, 7321)
INPUTS = (
    *(f"{AMS}/{n}" for n in (*FILES, DICT)),
    *(f"{AMS}/ams000/ams{n}_0001" for n in AMS_DESIGN),
    *(f"AvevaCatalogue/acp000/acp{n}_0001" for n in ACP_DESIGN),
    "AvevaCatalogue/acp000/acp7027",
    "AvevaCatalogue/acp000/acpsys",
    "AvevaCatalogue/acp000/acpcom",
    "SCB/scb000/scb6003_0001",
    "SCB/scb000/scbsys",
    "SCB/scb000/scbcom",
)


def input_hash(path):
    """Installed files may have hard links; all writable files must be independent copies."""
    path = local(path)
    require(not os.path.lexists(path.with_name("." + path.name + ".e3dio-pending")), "pending source")
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def manifest(parent):
    return {name: input_hash(parent / name) for name in INPUTS}


def tree_files(parent):
    """Reject links, multiple names for a file and unreadable subdirectories before cleanup."""
    local(parent)
    for here, folders, names in os.walk(parent, followlinks=False, onerror=stop_cleanup):
        for directory in folders:
            local(Path(here) / directory)
        for name in names:
            yield regular(Path(here) / name)


def tree_hashes(parent):
    return {path.relative_to(parent).as_posix(): digest(path) for path in tree_files(parent)}


def snapshot_pins(originals):
    return {name: originals[f"{AMS}/{name}"] for name in FILES}


def populate(parent, destination, originals):
    require(not destination.is_relative_to(parent), "write root inside sample tree")
    local(destination.parent)
    destination.mkdir()
    for name in INPUTS:
        path = destination / name
        path.parent.mkdir(parents=True, exist_ok=True)
        local(path.parent)
        with local(parent / name).open("rb") as src, path.open("xb") as dst:
            shutil.copyfileobj(src, dst)
        require(digest(path) == originals[name], f"wrong private input {name}")


@contextmanager
def write_root(source, originals):
    require(local(source).name == AMS, "expected AvevaMarineSample")
    temp = local(Path(tempfile.gettempdir()))
    require(not temp.is_relative_to(source.parent), "temporary folder inside sample tree")
    required = sum((source.parent / name).stat().st_size for name in INPUTS)
    require(
        shutil.disk_usage(temp).free > 3 * required + 2**31, "insufficient space for private MDB and copy"
    )
    work = local(Path(tempfile.mkdtemp(prefix="e3dio-write-", dir=temp)))
    try:
        populate(source.parent, work / "mdb", originals)
        yield work
    finally:
        require(local(work).parent == temp and work.name.startswith("e3dio-write-"), "lost private root")
        require(os.name != "nt" or design_idle(), f"cannot confirm Design is idle; inspect retained workspace {work}")
        for _ in tree_files(work):
            pass
        shutil.rmtree(work)
        require(manifest(source.parent) == originals, "source changed during verification")
