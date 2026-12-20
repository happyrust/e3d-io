"""Reproduce mixed, mutation and guarded equipment comparisons on disposable copies.

Run the same probes built against both checkouts. Both equipment binaries need
E3DIO_WRITE_METRICS support. No timing values are added to plans or journals.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def summary(values):
    return {
        "runs": len(values),
        "median_ms": round(statistics.median(values), 3),
        "p95_ms": round(sorted(values)[math.ceil(.95 * len(values)) - 1], 3),
    }


def local(path):
    path = path.absolute()
    if os.name == "nt":
        if not path.drive or path.drive.upper() == "C:" or not path.drive[0].isalpha():
            raise ValueError(f"Provide a non-system local path for {path}")
        for part in (path, *path.parents):
            if part.exists() and part.stat(follow_symlinks=False).st_file_attributes & 0x400:
                raise ValueError(f"Reparse point in {path}")
    return path.resolve()


def invoke(binary, args, work):
    env = dict(os.environ, TEMP=str(work), TMP=str(work), TMPDIR=str(work),
               PYTHONDONTWRITEBYTECODE="1", E3DIO_WRITE_METRICS="1")
    start = time.perf_counter()
    result = subprocess.run([binary, *args], cwd=work, env=env, capture_output=True,
                            timeout=900, check=False)
    elapsed = round(1000 * (time.perf_counter() - start), 3)
    if result.returncode:
        raise RuntimeError(f"{binary.name} returned {result.returncode}: "
                           f"{result.stderr[-500:]!r} {result.stdout[-400:]!r}")
    return json.loads(result.stdout), elapsed


def equipment(bin_dir, src, owner, schema, sha, work):
    db = work / src.name
    shutil.copyfile(src, db)
    ops = work / "ops.json"
    ops.write_text(json.dumps({"ops": [
        {"op": "insert", "owner": owner, "noun": "EQUI", "name": "/E3DIO-TIMING-EQ",
         "id": "eq", "at": "first"},
        {"op": "insert", "owner": "@eq", "noun": "BOX", "name": "/E3DIO-TIMING-B",
         "attrs": {"XLEN": "300", "YLEN": "400", "ZLEN": "500", "POS": "1000 2000 3000"}}
    ]}), encoding="utf-8")
    writer = binary(bin_dir, "e3d-write")
    preview, pt = invoke(writer, ["equipment-preview", "--db", db, "--schema", schema,
                                  "--state-dir", work / "state", "--ops", ops], work)
    if digest(db) != sha or preview["status"] != "previewed":
        raise ValueError("preview changed source")
    commit, ct = invoke(writer, ["equipment-commit", "--db", db, "--plan", preview["plan"]], work)
    recovery, _ = invoke(binary(bin_dir, "e3d-descriptor"),
                         ["verify-recovery", "--db", db, "--journal", commit["journal"]], work)
    if (commit["status"] != "verified" or recovery["status"] != "verified"
            or not recovery["backup_valid"] or digest(Path(commit["backup"])) != sha
            or digest(db) != commit["sha256"] or preview["changes"] != commit["changes"]):
        raise ValueError("inconsistent commit, backup or recovery evidence")
    return {
        "preview_ms": pt, "commit_ms": ct, "source_bytes": src.stat().st_size,
        "final_bytes": db.stat().st_size, "preview": preview["metrics"],
        "commit": commit["metrics"], "locked_ms": commit["metrics"]["phase_ms"]["locked"],
        "logical_bytes": sum(x["metrics"]["full_scan_bytes"] for x in [commit, preview]),
        "changes": commit["changes"],
    }


def binary(folder, name):
    exe = name + (".exe" if os.name == "nt" else "")
    direct = folder / exe
    path = direct if direct.is_file() else folder / "examples" / exe
    path = local(path)
    if not path.is_file():
        raise FileNotFoundError(path)
    return path


def measure(options):
    folder = local(options.output)
    source = local(options.source)
    schema = local(options.schema)
    bins = {"before": local(options.before), "after": local(options.after)}
    if options.rounds < 1 or not source.is_file() or bins["before"] == bins["after"]:
        raise ValueError("Provide two builds, a source file, and a positive number of rounds")
    if options.mode == "equipment" and not options.owner:
        raise ValueError("equipment requires a ZONE RefNo in --owner")
    sha = digest(source)
    names = {"equipment": ["e3d-write", "e3d-descriptor"],
             "mixed": ["write_scale_probe"], "mutation": ["write_mutation_probe"]}[options.mode]
    pins = {str(binary(p, name)): digest(binary(p, name)) for p in bins.values() for name in names}
    folder.mkdir(parents=True, exist_ok=False)
    rows = {}
    identities = {}
    for index in range(options.rounds):
        for tag in list(bins)[::(-1 if index % 2 else 1)]:
            release = bins[tag]
            if shutil.disk_usage(folder).free < 4 * source.stat().st_size + 256 * 1024**2:
                raise OSError("insufficient space for disposable trial")
            with tempfile.TemporaryDirectory(dir=folder) as directory:
                work = Path(directory)
                if options.mode == "equipment":
                    raw = equipment(release, source, options.owner, schema, sha, work)
                    groups = [("equipment", [raw])]
                elif options.mode == "mutation":
                    raw, _ = invoke(binary(release, names[0]), [source, str(options.count), "3"], work)
                    groups = [(mode, [x for x in raw if x["mode"] == mode])
                              for mode in ("leaves", "subtree", "cancel", "groups", "move")]
                else:
                    raw, _ = invoke(binary(release, names[0]),
                                    ["--mode", "mixed", "--source", source, "--n", "1000,10000,100000",
                                     "--runs", "3", "--spatial", "require"], work)
                    if (raw["profile"] != "release" or raw["policy"] != "Require"
                            or raw["source_sha256"].lower() != sha or False in raw["gates"].values()):
                        raise ValueError("unexpected profile, spatial policy, input or failed gate")
                    groups = [(str(x["n"]), x["runs"]) for x in raw["sizes"]]
                    if [k for k, _ in groups] != ["1000", "10000", "100000"]:
                        raise ValueError("missing mixed sizes")
                (folder / f"{tag}-{index}.json").write_text(
                    json.dumps(raw, indent=2, ensure_ascii=False), encoding="utf-8")
                for key, series in groups:
                    if len(series) != (1 if options.mode == "equipment" else 3):
                        raise ValueError(f"incomplete sample group {key}")
                    for row in series:
                        if options.mode == "mixed":
                            row["total_ms"] = sum(row[k + "_ms"] for k in ("open", "build", "stage", "commit"))
                            identity = [row["sha256"], row["len"], row["members_verified"]]
                        elif options.mode == "mutation":
                            identity = row["sha256"]
                        else:
                            identity = row["changes"]
                        if identity != identities.setdefault(key, identity):
                            raise ValueError(f"write outputs differ in {key}")
                    rows.setdefault(key, {}).setdefault(tag, []).extend(series)
            if digest(source) != sha:
                raise ValueError("source changed")
    if not all(digest(Path(p)) == h for p, h in pins.items()):
        raise ValueError("a binary changed during the run")
    results = {}
    for key, pair in rows.items():
        results[key] = {"output": identities[key]}
        for tag, series in pair.items():
            stats = {k: summary([r[k] for r in series]) for k in series[0] if k.endswith("_ms")}
            if options.mode == "equipment":
                stats["logical_bytes"] = statistics.median(r["logical_bytes"] for r in series)
            if options.mode == "mixed":
                stats["process_peak_bytes"] = max(r["peak_rss_bytes"] for r in series)
            results[key][tag] = stats
        field = "locked_ms" if options.mode == "equipment" else "total_ms"
        old = results[key]["before"][field]["median_ms"]
        new = results[key]["after"][field]["median_ms"]
        results[key]["reduction_pct"] = round(100 * (1 - new / old), 2) if old else None
    report = dict(mode=options.mode, source_sha256=sha, binaries=pins, results=results)
    (folder / "summary.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("before", "after", "source", "output"):
        parser.add_argument("--" + field, type=Path, required=True)
    parser.add_argument("--schema", type=Path, default=Path(__file__).resolve().parents[2] / "schema/e3d31")
    parser.add_argument("--owner")
    parser.add_argument("--mode", choices=["mixed", "mutation", "equipment"], required=True)
    parser.add_argument("--rounds", type=int, help="alternating A/B pairs (default 4, or 12 for equipment)")
    parser.add_argument("--count", type=int, default=500, help="objects per mutation scenario")
    args = parser.parse_args()
    if args.rounds is None:
        args.rounds = 12 if args.mode == "equipment" else 4
    print(json.dumps(measure(args), indent=2))
