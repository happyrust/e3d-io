"""Check a replaced and reordered DN65 valve against its original independently exported route."""

import argparse
import hashlib
import json
from pathlib import Path

from compare_demo_pipe import compare_tty, read_rvm, require
from verify_pipe_evidence import spatial, value


def check(root, baseline):
    pipe = "/IO-V-065"
    initial, _ = compare_tty(baseline / "native", baseline / "writer", "Valve")
    ids = []
    for side in ("native", "writer"):
        source = baseline / side / "export"
        folder = root / side
        for name in ("attributes.log", "pipe.rvm", "check.log"):
            require(
                not (root / "native" / "export" / name).samefile(root / "writer" / "export" / name),
                "shared evidence",
            )
        raw = (source / "attributes.log").read_bytes()
        old = b"Ref =24384/26736"
        new = b"Ref =24384/26740"
        updated = (folder / "export/attributes.log").read_bytes()
        require(
            raw.count(old) == 1 and raw.replace(old, new) == updated,
            "valve attribute or member order mismatch",
        )
        ids.append(hashlib.sha256(updated).hexdigest())

        def log(path):
            return [l for l in path.read_text(encoding="utf-8-sig").splitlines() if not l.startswith("Date ")]

        require(log(source / "check.log") == log(folder / "export/check.log"), "changed CHECK CE")
        rvm, _ = read_rvm((folder / "export/pipe.rvm").read_bytes(), pipe, "Valve")
        require(hashlib.sha256(rvm).hexdigest() == initial["normalized_rvm_sha256"], "changed geometry")
        spatial(folder / "spatial.json", "24384/26732", 1216, 7, 11)
        deleted = value(folder / "map-26736.json")
        replacement = value(folder / "map-26740.json")
        require(deleted["entries"] == [] and deleted["refno"] == "24384/26736", "old index remains")
        require(
            replacement["refno"] == "24384/26740"
            and len(replacement["entries"]) == 2
            and all(row[1:3] == [24384, 26740] for row in replacement["entries"]),
            "missing replacement index",
        )
    commit = value(root / "writer/commit.json")
    preview = value(root / "writer/preview.json")
    require(
        commit["commit"]["written"]["sesno"] == 1216
        and not commit["dry_run"]
        and preview["dry_run"]
        and preview["commit"] is None
        and commit["ops"] == preview["ops"],
        "invalid session or plan",
    )
    require(
        [op["op"] for op in commit["ops"]] == ["delete", "insert", "reorder"]
        and commit["ops"][2]["at"] == {"after": "24384/26735"}
        and commit["ops"][2]["refno"] == "24384/26740",
        "wrong order",
    )
    diff = value(root / "session-1216.json")
    require(ids[0] == ids[1] and diff["session_a"] == diff["session_b"] == 1216, "wrong evidence")
    return dict(
        session=1216,
        attributes=578,
        attribute_sha256=ids[0],
        rvm_sha256=initial["normalized_rvm_sha256"],
        strict_database_pass=diff["summary"]["pass"],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("baseline", type=Path)
    args = parser.parse_args()
    print(json.dumps(check(args.root, args.baseline), indent=2))
