"""DN65 successful project/5 evidence. Rust verify-recovery owns recovery state classification."""

import json
import hashlib
from pathlib import PureWindowsPath

from check_write_readiness import digest, regular
from pml_route import BENDS, BRANCH_ID, PIPE_ID, ZONE, scenario
from pml_snapshot import DESIGN
from write_evidence import load, require, obj, reference_dbno

PROTOCOL = "project/5"


def plain_path(value):
    """Only remove the local extended prefix from Rust's canonical Windows paths."""
    return PureWindowsPath(value.removeprefix("\\\\?\\"))


def publication_order(impact):
    """The unchanged endpoint is a read dependency, not a published peer."""
    primary = reference_dbno(impact["parent_pipe"])
    branches = impact["branches"]
    require(isinstance(branches, list) and branches, "empty managed branch set")
    for branch in branches:
        require(reference_dbno(branch["branch"]) == primary, "foreign branch")
    if impact["kind"] == "reconnect_nozzle":
        require(len(branches) == 1 and type(impact["head"]) is bool, "invalid reconnect")
        side, other = ("head", "tail") if impact["head"] else ("tail", "head")
        current, fixed = branches[0][side], branches[0][other]
        targets = [impact["old_nozzle"], impact["new_nozzle"]]
        require(
            targets[0] != targets[1]
            and current["target"] == targets[1]
            and impact["fixed"] == (None if fixed is None else fixed["target"])
            and impact["fixed"] not in targets,
            "inconsistent reconnect endpoints",
        )
    else:
        require(impact["kind"] in ("create_pipe", "create_branch"), "unsupported connection")
        targets = [b[side]["target"] for b in branches for side in ("head", "tail") if b[side] is not None]
    peers = {reference_dbno(ref) for ref in targets} - {primary}
    return [primary, *sorted(peers)]


def complete(items):
    """A capture can only be made after the final verification, including the copy rename."""
    require(items and items[0]["phase"] == "project_prepared", "missing preparation")
    begin = items[0]["data"]
    require(type(begin["copy"]) is bool, "invalid publication mode")
    order = publication_order(begin["impact"])
    require(
        canonical([row["dbno"] for row in begin["databases"]]) == canonical(order),
        "unexpected prepared participants",
    )
    phases = [
        ("project_prepared", None),
        ("project_backed_up", {"count": len(order)}),
        ("project_staged", None),
        *((phase, {"dbno": db}) for db in order for phase in ("publishing", "published")),
        ("project_verified", {"count": len(order)}),
    ]
    if begin["copy"]:
        require(isinstance(begin["destination"], str) and begin["destination"], "missing copy destination")
        phases.append(("copy_published", {"output": begin["destination"]}))
    else:
        require(begin["destination"] is None, "unexpected copy destination")
    for item, (phase, data) in zip(items, phases, strict=True):
        require(
            item["phase"] == phase and (data is None or canonical(item["data"]) == canonical(data)),
            "incomplete or reordered publication",
        )


def participants(proof):
    require(proof.get("journal_format") == PROTOCOL, "not a project/5 receipt")
    require(
        proof["status"] == "verified" and proof["finalised"] is True and proof["replay_allowed"] is False,
        "managed publication not confirmed",
    )
    rows = proof["databases"]
    require(
        canonical([v["dbno"] for v in rows]) == canonical(publication_order(proof["impact"])),
        "wrong participant order",
    )
    for row in rows:
        require(
            row["state"] == "published"
            and row["publication_attempted"] is True
            and row["publication_confirmed"] is True
            and row["append_verified"] is True
            and row["pending_marker"] is False
            and row["old_head_visible"] is False,
            "unverified managed participant",
        )
    return rows


SOURCES = ("connection.json", "preview.json", "publication.json")


def canonical(value):
    return json.dumps(
        value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False
    ).encode()


def journal(path):
    raw = regular(path).read_bytes()
    require(raw.endswith(b"\n"), "truncated managed journal")
    entries = []
    prior = ""
    for index, line in enumerate(raw.splitlines()):
        row = json.loads(line, object_pairs_hook=obj)
        item = row["item"]
        require(
            set(row) == {"digest", "item"}
            and set(item) == {"sequence", "previous", "phase", "data"}
            and type(item["sequence"]) is int
            and item["sequence"] == index
            and item["previous"] == prior
            and hashlib.sha256(canonical(item)).hexdigest() == row["digest"],
            "invalid managed journal chain",
        )
        entries.append(item)
        prior = row["digest"]
    complete(entries)
    return entries[0]["data"], entries[2]["data"]["expected"]


def reference(value):
    a, b = map(int, value.split("/"))
    return {"RefNo": {"word0": a, "word1": b}}


def action_for(request):
    """Convert the public DN65 request to the serialized Rust intent, independent of preview."""
    if request["kind"] == "reconnect_nozzle":
        return dict(
            kind=request["kind"],
            spec=dict(
                end=request["end"].capitalize(),
                expected_old=reference(request["expected_old"]),
                new=reference(request["new"]),
            ),
        )
    branch = request["branch"]
    members = []
    for member in branch["members"]:
        query = member["spec_query"]
        members.append(
            dict(
                name=member["name"],
                noun=member["noun"],
                pos_mm=list(map(float, member["pos"])),
                ori_deg=list(map(float, member["ori"])),
                arrive=member["arrive"],
                leave=member["leave"],
                extra_attrs={},
                lstu=None,
                spre=None,
                spec_query=dict(
                    component_type=query["type"],
                    bores_mm=[float(query["bore"])],
                    answers={"STYP": {"Text": query["answers"]["STYP"]}},
                ),
            )
        )
    ends = {}
    for side in ("head", "tail"):
        p = branch[side]
        ends[side] = {
            "ConnectTo": dict(
                ppoint=p["ppoint"], target=reference(p["target"]), write_peer_cref=p["write_peer_cref"]
            )
        }
    return dict(
        kind="create_pipe",
        additional=[],
        spec=dict(
            name=request["name"],
            pspe={"Name": request["pspe"]},
            branch=dict(name=branch["name"], extra_attrs={}, pspe=None, hstu=None, members=members, **ends),
        ),
    )


def check_intent(plan, case, request):
    target = ZONE if case == "create" else BRANCH_ID
    require(
        plan["format"] == PROTOCOL
        and plan["project"] == "AMS"
        and plan["mdb"] == "/ALL"
        and plan["target"] == target
        and canonical(plan["action"]) == canonical(action_for(request)),
        "managed plan differs from original request",
    )
    _, ends, _, edit = scenario(case)
    impact = plan["impact"]
    (branch,) = impact["branches"]
    require(
        impact["kind"] == request["kind"]
        and impact["parent_pipe"] == PIPE_ID
        and branch["branch"] == BRANCH_ID
        and branch["members"] == BENDS
        and [branch[k]["target"] for k in ("head", "tail")] == list(ends[:2]),
        "wrong managed branch or endpoints",
    )
    if edit:
        head = edit["end"] == "head"
        require(
            impact["head"] is head
            and impact["new_nozzle"] == edit["new"]
            and impact["old_nozzle"] == edit["expected_old"]
            and impact["fixed"] == ends[int(head)],
            "wrong managed reconnect assignment",
        )


def normalize(out, proof, case, request):
    """Validate the success envelope only. Never open paths taken from an archived plan."""
    rows = participants(proof)
    begin, staged = journal(out / "journal.jsonl")
    plan = load(regular(out / "connection.json"))
    preview = load(regular(out / "preview.json"))
    receipt = load(regular(out / "publication.json"))
    check_intent(plan, case, request)
    op = plan["operation_id"]
    pin = digest(out / "connection.json")
    require(
        begin["plan_sha256"] == pin
        and begin["format"] == PROTOCOL
        and begin["dependencies_sha256"] == hashlib.sha256(canonical(plan["dependencies"])).hexdigest()
        and begin["schema"] == plan["dependencies"]["schema"]
        and begin["changes"] == plan["databases"]
        and all(
            begin[k] == plan[k]
            for k in ("operation_id", "target", "project", "mdb", "session", "action", "impact", "readback")
        ),
        "wrong managed plan or dependencies",
    )
    require(
        isinstance(op, str)
        and op
        and preview["status"] == "previewed"
        and preview["replay_allowed"] is False
        and plain_path(preview["plan"]).name == "connection-" + pin + ".json"
        and plain_path(preview["plan"]).parent.name == op
        and all(preview[k] == v for k, v in plan.items() if k != "dependencies"),
        "changed preview",
    )
    require(
        receipt["status"] == "verified"
        and receipt["journal_format"] == PROTOCOL
        and receipt["replay_allowed"] is False
        and receipt["target"] == plan["target"]
        and op == receipt["operation_id"] == proof["operation_id"]
        and plan["impact"] == proof["impact"] == receipt["impact"]
        and plain_path(receipt["journal"]) == plain_path(preview["plan"]).with_name("journal.jsonl")
        and receipt["copy"] is begin["copy"],
        "different publication receipt",
    )
    if begin["copy"]:
        require(
            plain_path(receipt["output"]) == plain_path(begin["destination"])
            and len({plain_path(plan["root"]), plain_path(begin["root"]), plain_path(begin["destination"])})
            == 3,
            "invalid published copy",
        )
    else:
        require(
            begin["root"] == plan["root"]
            and begin["design_ids"] == plan["identities"]
            and begin["catalogue_inputs"] == plan["catalogue_inputs"],
            "different in-place inputs",
        )
    projected = []
    total = 0
    actual_root = plain_path(begin["destination"] if begin["copy"] else begin["root"])
    for row, entry, change, expected, saved in zip(
        rows, begin["databases"], plan["databases"], staged, receipt["databases"], strict=True
    ):
        n = row["dbno"]
        prior = entry["source"]
        relative = entry["relative"]
        original = plan["dependencies"]["files"][relative]
        require(
            plain_path(relative) == PureWindowsPath("AvevaMarineSample") / DESIGN[str(n)]
            and plain_path(prior["path"]) == plain_path(begin["root"]) / relative
            and begin["design_ids"][str(n)] == prior["file_id"]
            and n == entry["dbno"] == prior["dbno"] == saved["dbno"] == change["dbno"]
            and prior["session"] == change["previous"]
            and prior["session"] + 1
            == change["written"]
            == expected["session"]
            == row["session"]
            == saved["session"]
            and prior["end"] + change["append_pages"] == expected["end"] == expected["page"]
            and prior["sha256"] == original["sha256"]
            and prior["bytes"] == original["bytes"]
            and saved["sha256"] == expected["sha256"] == row["sha256"]
            and saved["appended_sha256"] == expected["appended_sha256"]
            and expected["bytes"] == row["bytes"],
            f"managed publication mismatch on {n}",
        )
        total += prior["bytes"]
        projected.append(
            dict(
                dbno=n,
                previous=prior["session"],
                page=prior["page"],
                end=prior["end"],
                before_sha256=prior["sha256"],
                expected=expected,
                path=str(actual_root / relative),
            )
        )
    require(total == plan["backup_bytes"], "wrong total backup length")
    return projected, dict(
        protocol=PROTOCOL,
        publication="copy" if begin["copy"] else "in-place",
        plan_sha256=pin,
        requested_session=plan["session"],
        previous_hashes={str(v["dbno"]): v["before_sha256"] for v in projected},
    )


def check_links(expected, facts):
    attr = facts["8000"]["after"][BRANCH_ID]["record"]["attrs"]
    for name in ("HREF", "TREF"):
        require(attr[name] == expected[BRANCH_ID][name], f"wrong managed {name}")
    for ref, row in facts["7997"]["after"].items():
        require(row["record"]["attrs"]["CREF"] == expected[ref]["CREF"], f"wrong managed CREF on {ref}")
