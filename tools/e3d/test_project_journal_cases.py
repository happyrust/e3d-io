"""Exercise recovery against genuine prepared, partial and published AMS pairs."""
import argparse
import copy
import hashlib
import json
import os
import subprocess
from pathlib import Path


def sha(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def encode(obj):
    return json.dumps(obj, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()


def journal(items):
    lines = []
    previous = ""
    for number, raw in enumerate(items):
        item = dict(raw, previous=previous, sequence=number)
        previous = hashlib.sha256(encode(item)).hexdigest()
        lines.append(encode(dict(digest=previous, item=item)))
    return b"\n".join(lines) + b"\n"


def run(root, descriptor):
    path = root / "all.jsonl"
    data = [json.loads(line)["item"] for line in path.read_bytes().splitlines()]
    if len(data) != 6 or journal(data).splitlines() != path.read_bytes().splitlines():
        raise ValueError("expected an intact two-database journal")
    if data[0]["data"]["format"] != "project/3":
        raise ValueError("requires project/3")
    folder = root / "all"
    files = list(folder.glob("ams*_0001"))
    if len(files) != 2:
        raise ValueError("expected two independent published files")
    before = {f: sha(f) for f in files}
    results = []
    cases = root / "contradictions"
    cases.mkdir()
    mutations = [
        "unbound-kind", "missing-kind", "spurious-pipe", "missing-direction", "missing-cref", "duplicate-cref", "missing-preimage",
        "wrong-operation", "omit-peer", "fake-notice", "missing-id", "missing-notices",
        "wrong-end", "wrong-previous", "wrong-byte-count", "wrong-page1", "wrong-intent",
        "wrong-target", "wrong-order", "duplicate-db", "unknown-request", "wrong-noun",
        "unbound-cref", "wrong-owner", "missing-publish", "wrong-kind", "empty-peer-intent",
        "duplicate-peer-target", "wrong-page0", "wrong-appended", "wrong-file",
    ]
    for name in ["control", *mutations]:
        rows = copy.deepcopy(data)
        first, staged = rows[0]["data"], rows[1]["data"]
        peer = staged["databases"][1]
        links = staged["references"]
        endpoint = next(r for r in links if r["attribute"] != "CREF" and r["target"])
        reverse = next(r for r in links if r["attribute"] == "CREF")
        if name == "unbound-kind":
            first["kind"] = "reconnect_nozzle" if staged["kind"] != "reconnect_nozzle" else "create_pipe"
        elif name == "missing-kind":
            del first["kind"]
        elif name == "spurious-pipe":
            staged["pipe"] = {}
        elif name == "missing-direction":
            links.pop(0)
        elif name == "missing-cref":
            links.remove(reverse)
        elif name == "duplicate-cref":
            links.append(reverse)
        elif name == "missing-preimage":
            del first["databases"][0]["before_sha256"]
        elif name == "wrong-operation":
            staged["kind"] = "unknown"
        elif name in ("omit-peer", "fake-notice"):
            rows = rows[:4]
            staged["databases"].pop()
            links.remove(reverse)
            if name == "fake-notice":
                staged["one_way"] = [dict(dbno=peer["dbno"], target=reverse["refno"], reason="locked")]
        elif name == "missing-id":
            del first["operation_id"]
        elif name == "missing-notices":
            del staged["one_way"]
        elif name == "wrong-end":
            peer["expected"]["end"] += 1
        elif name == "wrong-previous":
            peer["previous"] += 1
        elif name == "wrong-byte-count":
            peer["expected"]["bytes"] = 0
        elif name == "wrong-page1":
            peer["expected"]["page1"] = "0" * 64
        elif name == "wrong-intent":
            first["databases"][1]["previous"] += 4
        elif name == "wrong-target":
            reverse["target"] = "24383/1"
        elif name == "wrong-order":
            staged["databases"].reverse()
        elif name == "duplicate-db":
            staged["databases"].append(peer)
        elif name == "unknown-request":
            del endpoint["write_peer_cref"]
        elif name == "wrong-noun":
            endpoint["target_noun"] = "PIPE"
        elif name == "unbound-cref":
            links.append(dict(refno=staged["parent_pipe"], attribute="CREF", target=None))
        elif name == "wrong-owner":
            staged["parent_pipe"] = "24383/1"
        elif name == "missing-publish":
            rows = rows[:4]
        elif name == "wrong-kind":
            staged["kind"] = "create_branch" if first["kind"] == "create_pipe" else "create_pipe"
        elif name == "empty-peer-intent":
            first["databases"][1]["targets"] = []
        elif name == "duplicate-peer-target":
            first["databases"][1]["targets"] *= 2
        elif name == "wrong-page0":
            peer["expected"]["page0"] = "0" * 64
        elif name == "wrong-appended":
            peer["expected"]["appended_sha256"] = "0" * 64
        elif name == "wrong-file":
            peer["expected"]["sha256"] = "0" * 64
        log = cases / (name + ".jsonl")
        log.write_bytes(journal(rows))
        expected = ("verified", 0) if name == "control" else ("indeterminate", 2)
        cmd = [descriptor, "verify-recovery", "--root", folder, "--journal", log,
               "--schema", Path(__file__).resolve().parents[2] / "schema/e3d31"]
        proc = subprocess.run(cmd, capture_output=True, timeout=120, check=False)
        (cases / (name + ".json")).write_bytes(proc.stdout)
        verdict = json.loads(proc.stdout)
        results.append(dict(case=name, status=verdict["status"], exit=proc.returncode))
        if (verdict["status"], proc.returncode) != expected or verdict.get("replay_allowed") is not False:
            raise ValueError(f"{name} returned {verdict}")
    if before != {f: sha(f) for f in files}:
        raise ValueError("recovery modified the inputs")
    (cases / "results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    print(f"PASS one control and {len(mutations)} checksummed journal contradictions")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("descriptor", type=Path)
    options = parser.parse_args()
    root = options.root.resolve(strict=True)
    if os.name == "nt" and (root.drive.upper() == "C:" or not root.drive[:1].isalpha()):
        parser.error("use a non-system local scratch root")
    run(root, options.descriptor)
