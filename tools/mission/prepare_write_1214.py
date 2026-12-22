"""Read only the pinned 1214 sample's session chain and ELEMENT indexes.

This independent check is for a local conformance run. It never edits a database
or the original 1198 golden files. No e3d-io or SDK reader is imported.
"""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import struct
import os

DB_HASH = "885abaf1401f107e1ffee9b96ef3afcb7ba0b48c41c11f7e3cc841a2d41d9633"
GOLDENS = {
    "S03-write-transaction.json": "ddfa955a5738b0840fff98e69a7af8d613c0b0334fec8e37baf7d256b3d51234",
    "S04-session-changes.json": "924e32c5e81320466fa5d23c9755ab6d49e938ef1fddba55d70a682413a0fd48",
}
SOURCE_DIGEST = "ce4f07812814194d94dc64ff5552a6cd2b24fce2ed4f001933f16cb7a5e2dc60"


def require(condition, why):
    if not condition:
        raise ValueError(why)


def read_pinned(path, expected):
    data = path.read_bytes()
    require(hashlib.sha256(data).hexdigest() == expected, f"wrong input {path.name}")
    return data


def audit(raw):
    def page(number):
        require(0 <= number < len(raw) // 2048, "page outside 1214 sample")
        return struct.unpack_from(">512I", raw, number * 2048)

    def index(number):
        addresses = {}
        visited = set()

        def walk(n, level):
            require(n > 1 and n not in visited, "bad index child")
            visited.add(n)
            words = page(n)
            used = 512 - words[6]
            require(words[:5] == (5, 0xcc47df, level, 2, 2) and 7 <= used <= 512
                    and (used - 7) % 4 == 0, f"unexpected index page {n} {words[:7]}")
            for i in range(7, used, 4):
                a, b, address, packed = words[i:i+4]
                if level:
                    walk(address, level - 1)
                elif (a, b) != (0x80000001, 0x80000001):
                    require((a, b) not in addresses, "duplicate key")
                    addresses[a, b] = (address, packed >> 12)

        walk(number, page(number)[2])
        return addresses

    head = page(0)
    require(head[2] == 8000 and head[13] == 512, "not the pinned database layout")
    chain = {}
    p = head[10]
    for expected in range(1214, 0, -1):
        words = page(p)
        require(words[0] == 3 and words[3] == expected, f"unexpected session {expected}")
        chain[expected] = (p, words[7])
        p = words[1]
    steps = []
    old = index(chain[1209][1])
    for session in range(1210, 1215):
        updated = index(chain[session][1])
        diff = []
        for key in sorted(old.keys() | updated.keys()):
            if old.get(key) != updated.get(key):
                kind = "inserted" if key not in old else "deleted" if key not in updated else "modified"
                diff.append({"refno": "%d/%d" % key, "kind": kind})
        counts = Counter(d["kind"] for d in diff)
        steps.append({"from": session-1, "to": session, "changes": diff,
                      **{k: counts[k] for k in ("inserted", "modified", "deleted")}})
        old = updated
    return {"database_sha256": DB_HASH, "head": max(chain), "session_count": len(chain),
            "steps": steps, "roots": [chain[s] for s in range(1209, 1215)]}


def check_local_path(path):
    require(path.is_absolute() and path.drive.upper() in ("D:", "E:") and path.resolve() == path,
            "absolute non-system path required")
    for parent in (path, *path.parents):
        require(not parent.is_symlink() and not parent.is_junction(), "linked input or output")


def pinned_scenarios(source):
    # Hash the exact bytes copied, including the other ten cases and S12 streams.
    files = {}
    for p in source.rglob("*"):
        check_local_path(p)
        if p.is_file():
            files[p.relative_to(source)] = p.read_bytes()
    hashes = {str(name): hashlib.sha256(payload).hexdigest() for name, payload in files.items()}
    canonical = json.dumps(hashes, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    require(hashlib.sha256(canonical).hexdigest() == SOURCE_DIGEST, "wrong SDK scenario tree")
    return files


def prepare(db, source, output):
    # A checked local fixture qualifies only this supplemental comparison.
    for path in (db, source, output):
        check_local_path(path)
    require(os.name == "nt" and not output.is_relative_to(db.parent),
            "use Windows and keep the comparison outside the database directory")
    require(not output.exists() and output.parent.is_dir()
            and not output.is_relative_to(source) and not source.is_relative_to(output),
            "choose a new directory outside the original conformance data")
    evidence = audit(read_pinned(db, DB_HASH))
    files = pinned_scenarios(source)
    expected = {name: json.loads(files[Path("golden") / name]) for name in GOLDENS}
    s03, s04 = expected.values()
    head = evidence["head"]
    require(s03["receipt_sessions"] == [1198, 1199] and s04["session_numbers"] == list(range(1, 1199)),
            "wrong original controls")
    s03["receipt_sessions"] = [head, head + 1]
    s04["session_numbers"] = list(range(1, head + 1))
    s04["step_counts"] = [{k: v for k, v in row.items() if k != "changes"} for row in evidence["steps"]]
    require({k: s04["step_counts"][-1][k] for k in s04["change_counts"]} == s04["change_counts"],
            "different latest interval")
    for name, record in expected.items():
        files[Path("golden") / name] = (json.dumps(record, indent=2) + "\n").encode()
    output.mkdir()
    for name, payload in files.items():
        dest = output / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("xb") as stream:
            stream.write(payload)
    evidence["scope"] = "LOCAL_ONLY"
    evidence["historical_1198_acceptance"] = "NOT_RUN"
    evidence["source_goldens"] = GOLDENS
    evidence["source_digest"] = SOURCE_DIGEST
    evidence["files"] = {p.as_posix(): hashlib.sha256(v).hexdigest() for p, v in files.items()}
    with (output / "LOCAL-ONLY.json").open("x", encoding="utf8") as stream:
        json.dump(evidence, stream, indent=2)
    return evidence


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("db", "source", "output"):
        parser.add_argument("--" + arg, type=Path, required=True)
    print(json.dumps(prepare(**vars(parser.parse_args())), indent=2))
