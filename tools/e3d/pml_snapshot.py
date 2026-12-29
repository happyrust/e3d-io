"""Keep only changed pages for the two AMS design files. Never write back to the source."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import zipfile
from contextlib import contextmanager

from check_write_readiness import EVARS, database, digest, local, regular, design_processes, idle_count
from write_evidence import obj, require
from write_session_pages import PAGE

DBS = ("8000", "7997")
DESIGN = {key: "ams000/ams" + key + "_0001" for key in DBS}
EVAR = "evarsAvevaMarineSample.bat"
PROBE_FILES = (EVAR, "ams000/ams7999_0001", "ams000/amssys", "ams000/amscom")
FILES = (
    EVAR,
    "ams000/amssys",
    "ams000/amscom",
    *(
        f"ams000/ams{n}_0001"
        for n in (1112, 5052, 5053, 5054, 6890, 7000, 7326, 7327, 7742, 7997, 7998, 7999, 8000)
    ),
)
MAX_EXTRA = 2 * 1024 * 1024
MAX_DELTA = 2 * MAX_EXTRA


def identity(path):
    """Only EXPNG, page zero word 95, may advance when a TTY opens a DESI."""
    with regular(path).open("rb") as f:
        header = bytearray(f.read(2048))
        require(len(header) == 2048, "short database header")
        counter = int.from_bytes(header[380:384], "big")
        header[380:384] = bytes(4)
        h = hashlib.sha256(header)
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return dict(expng=counter, sha256_except_expng=h.hexdigest())


def source_file(project, name):
    # Installed, read-only dependencies may have hard links. Never link them into the copy.
    path = local(project / name)
    require(path.is_file() and name in FILES, "missing fixture input")
    return path


def inventory(project, *, probe_only=False):
    require(local(project).name == "AvevaMarineSample", "expected AMS source")
    pins = {}
    for name in PROBE_FILES if probe_only else FILES:
        path = source_file(project, name)
        require(
            not os.path.lexists(path.with_name("." + path.name + ".e3dio-pending")),
            f"pending recovery on {name}",
        )
        with path.open("rb") as f:
            pins[name] = hashlib.file_digest(f, "sha256").hexdigest()
    require(pins[EVAR] == EVARS, "unexpected project setup")
    return pins


def pack(source, project, evidence, path):
    require(local(source) != local(project), "source is not a baseline")
    result = {}
    pages = {}
    for key, name in DESIGN.items():
        with source_file(source, name).open("rb") as old, regular(project / name).open("rb") as new:
            total = os.fstat(new.fileno()).st_size
            require(
                total % PAGE == 0 and 0 <= total - os.fstat(old.fileno()).st_size <= MAX_EXTRA,
                "unexpected snapshot size",
            )
            before, after = hashlib.sha256(), hashlib.sha256()
            changed = []
            data = bytearray()
            for i in range(total // PAGE):
                a, b = old.read(PAGE), new.read(PAGE)
                before.update(a)
                after.update(b)
                if a != b:
                    changed.append(i)
                    data.extend(b)
                    require(len(data) <= MAX_DELTA, "too many changed pages")
            require(after.hexdigest() == evidence["databases"][key], "database changed while packaging")
            result[key] = dict(before=before.hexdigest(), after=after.hexdigest(), length=total, pages=changed)
            pages[key] = data
    meta = dict(format="ams-readback-pages/1", operation_id=evidence["operation_id"], databases=result)
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("snapshot.json", json.dumps(meta))
        for key in DBS:
            archive.writestr(key + ".pages", pages[key])


def snapshot_pages(folder, databases, operation_id):
    """Validate the two bounded chunks before reading a stored session or rebuilding a database."""
    pairs = {}
    with zipfile.ZipFile(regular(folder / "post-write.zip")) as archive:
        require(
            sorted(archive.namelist()) == ["7997.pages", "8000.pages", "snapshot.json"]
            and all(v.file_size <= MAX_DELTA for v in archive.infolist()),
            "invalid page archive",
        )
        meta = json.loads(archive.read("snapshot.json"), object_pairs_hook=obj)
        require(
            meta["format"] == "ams-readback-pages/1"
            and meta["operation_id"] == operation_id
            and set(meta["databases"]) == set(DBS),
            "wrong snapshot",
        )
        for key in DBS:
            data = meta["databases"][key]
            indexes = data["pages"]
            raw = archive.read(key + ".pages")
            require(
                data["after"] == databases[key]
                and type(data["length"]) is int
                and data["length"] > 0 and data["length"] % PAGE == 0
                and type(indexes) is list
                and len(raw) == len(indexes) * PAGE
                and indexes == sorted(set(indexes))
                and all(type(i) is int and 0 <= i < data["length"] // PAGE for i in indexes),
                "unsafe or missing pages",
            )
            pairs[key] = (data, raw)
    return pairs


def rebuild(source, folder, evidence, dest, pins):
    """Rebuild into a private, empty pair. Reject stale inputs and partial restorations."""
    require("databases" in evidence and "operation_id" in evidence, "missing snapshot identity")
    pairs = snapshot_pages(folder, evidence["databases"], evidence["operation_id"])
    for key, name in DESIGN.items():
        data, raw = pairs[key]
        indexes = data["pages"]
        target = dest / name
        original = source_file(source, name)
        size = original.stat().st_size
        require(
            data["before"] == pins[name]
            and size % PAGE == 0
            and 0 <= data["length"] - size <= MAX_EXTRA
            and set(range(size // PAGE, data["length"] // PAGE)) <= set(indexes),
            "unexpected baseline or missing append",
        )
        local(target.parent)
        with original.open("rb") as src, target.open("xb") as f:
            shutil.copyfileobj(src, f)
        require(digest(target) == pins[name], "wrong baseline database")
        with regular(target).open("r+b") as f:
            for i, page in enumerate(indexes):
                f.seek(page * PAGE)
                f.write(raw[i * PAGE : (i + 1) * PAGE])
        head = database(target, int(key))
        require(
            head["sha256"] == data["after"] and head["session"] == evidence["sessions"][key],
            f"restored {key} does not match the captured write",
        )


@contextmanager
def workspace(source, pins, *, native=False, probe_only=False):
    selected = PROBE_FILES if probe_only else FILES
    expected = {n: pins[n] for n in PROBE_FILES} if probe_only else pins
    require(inventory(source, probe_only=probe_only) == expected, "changed source or wrong baseline")
    temp = local(Path(tempfile.gettempdir()))
    require(not temp.is_relative_to(source), "temporary folder inside source")
    require(
        shutil.disk_usage(temp).free
        > sum((source / n).stat().st_size for n in selected) * (2 if probe_only and native else 1)
        + 512 * 1024**2,
        "insufficient space on temporary drive",
    )
    work = Path(tempfile.mkdtemp(prefix="e3dio-pml-", dir=temp))
    project = work / "AvevaMarineSample"
    try:
        (local(work) / "AvevaMarineSample").mkdir()
        (local(project) / "ams000").mkdir()
        for name in selected:
            if name in DESIGN.values():
                continue
            with source_file(source, name).open("rb") as src, (project / name).open("xb") as dest:
                shutil.copyfileobj(src, dest)
            require(digest(project / name) == pins[name], f"bad independent copy of {name}")
        try:
            yield project
        finally:
            require(inventory(source, probe_only=probe_only) == expected, "source changed during verification")
    finally:
        require(local(work).parent == temp and work.name.startswith("e3dio-pml-"), "lost temporary root")
        active = design_processes() if native and os.name == "nt" else 0
        if not idle_count(active):
            raise RuntimeError(f"cannot confirm Design is idle; inspect retained workspace {work}")
        # Do not follow reparse points or remove an unrelated hard link.
        for p, dirs, files in os.walk(work, topdown=True, followlinks=False, onerror=stop_cleanup):
            for d in dirs:
                local(Path(p) / d)
            for f in files:
                regular(Path(p) / f)
        shutil.rmtree(work)


def stop_cleanup(error):
    raise error
