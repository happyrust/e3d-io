"""Check the nine deliveries saved to a single project against independent native exports."""

import argparse
import hashlib
import json
import re
from pathlib import Path

from compare_demo_pipe import PIPES, read_rvm, require
from compare_extended import PIPES as EXT
from compare_extended import geometry
from verify_pipe_evidence import check_commit, spatial, value

ORDER = ("straight", "elbow", "valve", *EXT, "nozzle")
GROUPS = (*PIPES, "Extended")


def files(root):
    """Explicit allow list. Never include project files or launcher logs."""
    yield "database-check.json"
    for case in ORDER:
        for phase in ("preview", "commit", "recovery"):
            yield f"{case}-{phase}.json"
        for branch in value(root / f"{case}-commit.json")["branches"]:
            ref = branch["branch"]
            require(re.fullmatch(r"24384/[0-9]+", ref), "invalid branch")
            yield f"{case}-{ref.replace('/', '-')}.json"
    for group in GROUPS:
        yield f"recheck-{group}/attributes.log"
        if group != "Straight":
            yield f"recheck-{group}/check.log"
        for name in EXT if group == "Extended" else ("pipe",):
            yield f"recheck-{group}/{name}.rvm"


def check(root, demos, extended):
    states = value(root / "database-check.json")
    require(set(states) == {"design", "peer"}, "missing export state")
    for pair in states.values():
        require(
            pair["before"] == pair["after"]
            and re.fullmatch("[0-9a-fA-F]{64}", pair["before"]["sha256_except_expng"]),
            "design changed during export",
        )
    commits = {}
    references = []
    branch_count = 0
    for session, case in enumerate(ORDER, 1215):
        data = check_commit(root, case + "-", session, case == "nozzle")
        commits[case] = data
        ids = [data["pipe"]]
        for b in data["branches"]:
            branch_count += 1
            ids.append(b["branch"])
            ids.extend(m["refno"] for m in b["members"])
            n = len(b["members"])
            count = {"nozzle": 15, "valve": 11}.get(case, 1 + 2 * n)
            spatial(root / f"{case}-{b['branch'].replace('/', '-')}.json", b["branch"], 1223, n, count)
        references.extend(ids)
    require(
        references == [f"24384/{n}" for n in range(26731, 26770)] and branch_count == 10,
        "unexpected AMS allocation or missing object",
    )
    head = commits["tee"]["branches"][1]["head_connection"]
    require(head["target"] == commits["tee"]["members"][0]["refno"] and head["ppoint"] == 3, "bad tee target")
    (target,) = value(root / "tee-recovery.json")["primary"]["local_targets"]
    require(
        target["actual_cref"] == commits["tee"]["branches"][1]["branch"]
        and target["target"] == head["target"],
        "bad tee CREF",
    )
    outcomes = {}
    for group in GROUPS:
        base = extended / "native/export" if group == "Extended" else demos / group / "native/export"
        live = root / ("recheck-" + group)
        ids = []
        for key in EXT if group == "Extended" else (group.lower(),):
            row = commits[key]
            ids.append(row["pipe"])
            for b in row["branches"]:
                ids.append(b["branch"])
                ids.extend(m["refno"] for m in b["members"])
        if group == "Nozzle":
            ids += ["24381/57710", "24381/57713"]

        def raw(where):
            return (where / "attributes.log").read_bytes()

        ref = re.compile(rb"(?m)^Ref =(\d+/\d+)(?=\r?$)")
        original = raw(base)
        observed = raw(live)
        require(not (base / "attributes.log").samefile(live / "attributes.log"), "shared attributes")
        require(
            [v.decode("ascii") for v in ref.findall(observed)] == ids,
            f"incorrect assigned identities in {group}",
        )
        require(len(ref.findall(original)) == len(ids), f"missing native identities in {group}")
        expected = iter(ids)
        require(
            ref.sub(lambda _: b"Ref =" + next(expected).encode("ascii"), original) == observed,
            f"{group} differs outside the allocated reference numbers",
        )
        if group != "Straight":

            def diagnostics(where):
                return [
                    line
                    for line in (where / "check.log").read_text(encoding="utf-8-sig").splitlines()
                    if not line.startswith("Date ")
                ]

            require(diagnostics(base) == diagnostics(live), f"changed diagnostics {group}")
        for name in EXT if group == "Extended" else ("pipe",):
            a, b = [d / (name + ".rvm") for d in (base, live)]
            require(not a.samefile(b), "shared RVM")

            def parse(path):
                data = path.read_bytes()
                if group == "Extended":
                    return geometry(data, name)
                return read_rvm(data, PIPES[group], group)[0]

            left, right = parse(a), parse(b)
            require(left == right, f"changed geometry {group}/{name}")
            outcomes[name if group == "Extended" else group.lower()] = hashlib.sha256(right).hexdigest()
    require(len(outcomes) == 9, "incomplete geometry set")
    return dict(
        result="PASS",
        design_session=1223,
        peer_session=524,
        branches=branch_count,
        created_elements=len(references),
        rvm_sha256=outcomes,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("root", "demos", "extended"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    print(json.dumps(check(args.root, args.demos, args.extended), indent=2))
