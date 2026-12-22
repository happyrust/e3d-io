"""Freeze and independently verify a local E3D write candidate.

A candidate is private. Pin actual files, never paths embedded in a report.
Native comparisons are collected separately and cannot be inferred from pins.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

from write_evidence import (
    PINS, RULES, RULES_SHA256, audit_manifest, case_policy, check_native, document_hash, identity,
    load, report, require,
)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def source_state(repo):
    """Bind tracked and new build inputs, excluding reports, caches and Git data."""
    def git(*args):
        return subprocess.check_output(["git", "--no-optional-locks", *args], cwd=repo)

    commit = git("rev-parse", "HEAD").decode().strip()
    names = git("ls-files", "-co", "--exclude-standard", "-z", "--",
                "Cargo.toml", "Cargo.lock", "src", "schema", "tools/e3d", "build.rs")
    files = {}
    for name in sorted(set(names.decode().split("\0")) - {""}):
        p = repo / name
        require(p.resolve() == p and p.is_relative_to(repo), f"unexpected source link {name}")
        files[name] = digest(p) if p.is_file() else None
    require("Cargo.toml" in files and "src/lib.rs" in files, "not an e3d-io checkout")
    return commit, document_hash(files)


def local(path):
    path = path.absolute()
    require(path.resolve() == path and not path.is_symlink(), f"unexpected link {path}")
    if os.name == "nt":
        require(len(path.drive) == 2 and path.drive[0].upper() in "DEFGHIJKLMNOPQRSTUVWXYZ",
                "local non-system drive required")
    return path


def write_json(path, data):
    with path.open("x", encoding="utf8") as stream:
        json.dump(data, stream, ensure_ascii=False, indent=2)
        stream.write("\n")


def freeze(output, inputs, expected, commit, source_hash, *, preflight=None):
    import re
    output = local(output)
    require(set(inputs) == set(PINS) and output.parent.is_dir(), "invalid candidate paths")
    require(re.fullmatch("[0-9a-f]{40}", commit) and re.fullmatch("[0-9a-f]{64}", source_hash),
            "invalid source identity")
    policy = {}
    if isinstance(expected, dict):
        require("expected" in expected and set(expected) <= {"expected", "required_tables", "not_applicable", "g1_environment"},
                "unknown case policy")
        policy = {k: v for k, v in expected.items() if k != "expected"}
        expected = expected["expected"]
    require(isinstance(expected, list) and expected
            and all(isinstance(k, str) and k.strip() == k and k for k in expected)
            and len(set(expected)) == len(expected), "invalid or duplicate cases")
    paths = {k: Path(v).absolute() for k, v in inputs.items()}
    require(all(p.is_file() and p.resolve() == p for p in paths.values()), "missing or linked pin")
    require(len({(p.stat().st_dev, p.stat().st_ino) for p in paths.values()}) == len(PINS),
            "candidate file reused")
    pins = {k: {"file": "pins/" + k, "sha256": digest(paths[k])} for k in PINS}
    require(pins["exemptions"]["sha256"] == RULES_SHA256, "unexpected comparison rules")
    doc = {"format": "e3d-write-evidence/1", "commit": commit, "source_sha256": source_hash,
           "pins": pins, "expected": expected, "results": [], **policy}
    case_policy(doc)
    if "g1_environment" in doc:
        from write_g1_policy import PREFLIGHT, check_scope
        check_scope(doc)
        require(preflight is None or set(preflight) == set(PREFLIGHT), "invalid preflight group")
    else:
        require(preflight is None, "preflight requires a G1 candidate")
    doc["candidate"] = identity(doc)
    output.mkdir()
    (output / "pins").mkdir()
    (output / "records").mkdir()
    for name, meta in pins.items():
        dest = output / meta["file"]
        with paths[name].open("rb") as src, dest.open("xb") as target:
            while block := src.read(256 * 1024):
                target.write(block)
        require(digest(dest) == meta["sha256"] == digest(paths[name]), f"pin drift {name}")
    if preflight is not None:
        (output / "preflight").mkdir()
        for name in PREFLIGHT:
            with (output / "preflight" / name).open("xb") as target:
                target.write(local(preflight[name]).read_bytes())
    write_json(output / "manifest.json", doc)
    return inspect(output)


def inspect(folder):
    return inspect_with_policy(folder)[0]


def inspect_with_policy(folder, *, paired=None):
    folder = local(folder)
    manifest = folder / "manifest.json"
    require(manifest.resolve() == manifest, "unexpected manifest path")
    return audit_manifest(manifest, require_candidate=True, paired=paired)


@contextmanager
def update_lock(folder):
    path = folder / ".record.lock"
    handle = path.open("xb")
    try:
        yield
    finally:
        handle.close()
        path.unlink()


def record(folder, result):
    """Append only after the entire prospective result set validates."""
    folder = local(folder)
    manifest = folder / "manifest.json"
    before = digest(manifest)
    current = inspect(folder)
    require(digest(manifest) == before, "concurrent update")
    doc = load(manifest)
    require(isinstance(result, dict) and result.get("case") in current["cases"], "unknown case")
    check_native(result, doc)
    row = dict(result)
    for name, value in (("commit", doc["commit"]), ("candidate", doc["candidate"]),
                        ("pins", {n: p["sha256"] for n, p in doc["pins"].items()})):
        require(row.setdefault(name, value) == value, f"wrong {name}")
    directory = local(folder / "records")
    entry = directory / (document_hash(row["case"]) + ".json")
    require(not entry.exists(), "duplicate case")
    candidate = folder / ".next.json"
    with update_lock(folder):
        require(digest(manifest) == before, "concurrent update")
        require(not candidate.exists(), "unfinished candidate update")
        # Exclusive creation prevents cleanup from deleting a pre-existing file.
        with entry.open("x", encoding="utf8") as stream:
            try:
                json.dump(row, stream, ensure_ascii=False, indent=2)
                stream.write("\n")
            except Exception:
                stream.close()
                entry.unlink()
                raise
        try:
            doc["results"].append({"file": entry.relative_to(folder).as_posix(), "sha256": digest(entry)})
            write_json(candidate, doc)
            report(candidate)
            require(digest(manifest) == before, "manifest changed")
            os.replace(candidate, manifest)
        except Exception:
            if candidate.exists() and not candidate.is_symlink():
                candidate.unlink()
            entry.unlink()
            raise
    return inspect(folder)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    make = sub.add_parser("freeze")
    make.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[2])
    for k in PINS:
        if k != "exemptions":
            make.add_argument("--" + k, type=Path, required=True)
    make.add_argument("--cases", type=Path, required=True)
    put = sub.add_parser("record")
    put.add_argument("--result", type=Path, required=True)
    verify = sub.add_parser("verify")
    verify.add_argument("--output", type=Path)
    for p in (make, put, verify):
        p.add_argument("--bundle", type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.action == "freeze":
            pins = {k: getattr(args, k) for k in PINS if k != "exemptions"}
            commit, source = source_state(args.repo.resolve())
            answer = freeze(args.bundle, {**pins, "exemptions": RULES}, load(args.cases), commit, source)
        elif args.action == "record":
            answer = record(args.bundle, load(args.result))
        else:
            answer = inspect(args.bundle)
            if args.output:
                from write_evidence import render
                render(answer, local(args.output))
        print(json.dumps(answer, ensure_ascii=False))
        return {"PASS": 0, "FAIL": 1, "BLOCKED": 2}[answer["status"]] if args.action == "verify" else 0
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RuntimeError, ImportError, subprocess.CalledProcessError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
