"""Reopen the exact offline X5 files used by the two continuation samples."""
import hashlib
from pathlib import Path, PureWindowsPath
import shutil
import struct
import tempfile

from compare_edits import compare_group
from write_evidence import document_hash, load, require

GROUPS = {"baseline": "first-0", "variant": "first-1"}
STEPS = range(244, 249)
LAUNCHES = (("native", (*STEPS, "export")), ("writer", (248, "export")))


def files(group):
    """Only include comparison inputs, never live databases, launchers or runner output."""
    yield "inputs.json"
    yield "preflight-sha256.json"
    yield f"{group}/source-243.json"
    if group == GROUPS["variant"]:
        yield f"{group}/seed.json"
    for n in STEPS:
        yield f"{group}/diff-{n}.json"
    for side, runs in LAUNCHES:
        yield f"{group}/{side}/243/source-243.json"
        for name in ("elbow-geometry.json", "branch-geometry.json", "elbow-map.json"):
            yield f"{group}/{side}/246/{name}"
        for n in (245, 247, 248):
            yield f"{group}/{side}/{n}/elbow-map.json"
        yield f"{group}/{side}/export/pipe.rvm"
        for step in runs:
            for name in ("attributes.log", "runtime.jsonl", "tty.pid"):
                yield f"{group}/{side}/{step}/{name}"
        for n in range(243, 249):
            for name in ("session", "BRAN", "map", "check", "record"):
                yield f"{group}/{side}/{n}/{name}.json"
            if side == "writer" and 244 <= n < 248:
                for name in ("ops", "preview", "commit"):
                    yield f"{group}/{side}/{n}/{name}.json"


def digest(base, group, *, copy_to=None):
    require(base.resolve(strict=True) == base and base.is_dir(), "invalid X5 evidence directory")
    hashes = {}
    for name in files(group):
        path = base / name
        require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_nlink == 1,
                f"linked or missing X5 file {name}")
        with path.open("rb") as stream:
            hashes[name] = hashlib.file_digest(stream, "sha256").hexdigest()
        if copy_to is not None:
            dest = copy_to / name
            dest.parent.mkdir(exist_ok=True, parents=True)
            with path.open("rb") as src, dest.open("xb") as dst:
                shutil.copyfileobj(src, dst)
    return document_hash(hashes)


def audit(base, start, expected, preflight, check_runtime, pins, originals, *, variant=None, baseline=None):
    group = GROUPS[start]
    require(digest(base, group) == expected, f"wrong X5 capture digest {start}")
    require(load(base / "preflight-sha256.json") == {n: p["sha256"] for n, p in preflight.items()},
            f"foreign X5 preflight {start}")
    inputs = load(base / "inputs.json")
    require(isinstance(inputs, list) and len(inputs) == 7
            and all(PureWindowsPath(item["Path"]) == PureWindowsPath(originals[i]["Path"])
                    and item["Hash"].lower() == originals[i]["Hash"].lower()
                    for item, i in zip(inputs[:6], (0, 1, 2, 3, 5, 4)))
            and PureWindowsPath(inputs[-1]["Path"]).name == "parity_exempt.tsv"
            and inputs[-1]["Hash"].lower() == pins["exemptions"], "wrong X5 inputs")
    capture = base / group
    if start == "variant":
        from write_x5_seed import validate_pin
        validate_pin(variant)
        require(document_hash(load(capture / "seed.json")) == document_hash(variant),
                "wrong frozen X5 variant")
        for side, _ in LAUNCHES:
            row = load(capture / side / "243/record.json")
            require(type(row["cache"]) is int and row["cache"] == variant["cache"],
                    "wrong X5 variant cache")
    from write_x5_seed import check_frozen_start, compare_start
    initial = compare_start(capture, variant if start == "variant" else None)
    if start == "baseline":
        check_frozen_start(initial, baseline)
    for side, runs in LAUNCHES:
        for step in runs:
            folder = capture / side / str(step)
            trace, pid = folder / "runtime.jsonl", folder / "tty.pid"
            _, macro = check_runtime(trace, pid, pins)
            require(macro == "run.mac", "wrong X5 runtime macro")
    try:
        result = compare_group(base, group, pinned=True, require_ports=True, aligned=True)
    except (IndexError, OverflowError, struct.error) as exc:
        raise ValueError(f"invalid X5 report {start}") from exc
    require(digest(base, group) == expected, "X5 capture changed during inspection")
    return result


def check_step(folder, row, samples, preflight, check_runtime, pins, originals, *, variant=None, baseline=None):
    """Tie this row to the same complete capture as the other four comparisons."""
    key, session = row["case"], row["session"]
    start = key.split("/")[3]
    base = folder / "x5" / start
    checksum = row.get("x5_sha256")
    require(isinstance(checksum, str) and len(checksum) == 64, f"missing X5 capture digest {key}")
    if start not in samples:
        result = audit(base, start, checksum, preflight, check_runtime, pins, originals, variant=variant, baseline=baseline)
        for _, other in samples.values():
            for field in ("att_sha256", "normalized_rvm_sha256"):
                require(result[field] == other[field], f"inconsistent X5 exports {field}")
        samples[start] = checksum, result
    frozen, checked = samples[start]
    require(frozen == checksum, f"mixed X5 samples {key}")
    expected = evidence_files(base, start, session)
    for field, meta in expected.items():
        require(row[field]["sha256"].lower() == meta["sha256"],
                f"wrong X5 {'comparison' if field == 'comparison' else 'business runtime'} {key}")
    step = checked["steps"][session - 244]
    require(step["session"] == session, f"wrong X5 step {key}")
    return {} if step["geometry"] else step["diagnostics"]


def evidence_files(base, start, session):
    root = base / GROUPS[start]
    native = root / "native" / str(session)
    records = {"comparison": root / f"diff-{session}.json", "runtime_log": native / "runtime.jsonl",
               "pid_file": native / "tty.pid"}
    return {key: {"file": p.relative_to(base.parents[1]).as_posix(),
                  "sha256": hashlib.sha256(p.read_bytes()).hexdigest()} for key, p in records.items()}


def collect(folder, source, start, preflight, check_runtime, pins, originals, *, variant=None, baseline=None):
    """Copy a single complete sample to a new directory. Do not attest or record on behalf of the operator."""
    group = GROUPS[start]
    parent = folder / "x5"
    require(parent.resolve() == parent, "linked X5 output")
    parent.mkdir(exist_ok=True)
    destination = parent / start
    require(not destination.exists() and not destination.is_symlink(), "X5 sample already present")
    with tempfile.TemporaryDirectory(dir=parent) as tmp:
        base = Path(tmp) / "new"
        expected = digest(source, group, copy_to=base)
        result = audit(base, start, expected, preflight, check_runtime, pins, originals, variant=variant, baseline=baseline)
        require(digest(source, group) == expected, "X5 source changed during collection")
        base.rename(destination)
    links = {str(n): evidence_files(destination, start, n) for n in STEPS}
    return {"sample": group, "x5_sha256": expected, "steps": result["steps"], "files": links}
