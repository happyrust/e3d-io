"""Reopen a two-database project publication before it can support an engineering claim."""
import hashlib
import json
import re
from pathlib import PureWindowsPath

from write_evidence import document_hash, load, obj, require, SHA
from verify_equipment_move_evidence import same_plan
from write_g1_capture import digest


def journal(path):
    raw = path.read_bytes()
    require(raw.endswith(b"\n"), "partial project journal")
    previous = ""
    result = []
    for line in raw.splitlines():
        record = json.loads(line, object_pairs_hook=obj)
        item = record["item"]
        prefix = b'{"digest":"' + record["digest"].encode("ascii") + b'","item":'
        require(set(record) == {"digest", "item"} and line.startswith(prefix) and line.endswith(b"}"),
                "invalid project journal record")
        payload = line[len(prefix):-1]
        previous_digest = hashlib.sha256(payload).hexdigest()
        require(type(item["sequence"]) is int and item["sequence"] == len(result)
                and item["previous"] == previous and previous_digest == record["digest"]
                and json.loads(payload, object_pairs_hook=obj) == item, "broken project journal chain")
        result.append(item)
        previous = previous_digest
    return result


def _same(a, b):
    return json.dumps(a, sort_keys=True, separators=(",", ":")) == json.dumps(b, sort_keys=True, separators=(",", ":"))


def _identity(folder):
    preview = load(folder / "preview.json")
    op = preview["operation_id"]
    name = PureWindowsPath(preview["plan"]).name
    require(isinstance(op, str) and re.fullmatch(r"equipment-[a-f0-9]+-\d+-\d+", op)
            and re.fullmatch(r"(?:move|change)-[a-f0-9]{64}\.json", name)
            and PureWindowsPath(preview["plan"]).parent.name == op, "invalid change operation or plan")
    return preview, op, name


def files(folder):
    # Do not open an external path from a receipt.
    digest(folder / "preview.json")
    _, op, name = _identity(folder)
    return ["preview.json", "commit.json", "recovery.json", f"state/{op}/{name}", f"state/{op}/journal.jsonl"]


def _intent(action, plan, begin, receipt, recovery):
    if action == "move-multi":
        import math
        delta = plan["delta_mm"]
        require(plan["format"] == recovery["format"] == "move-equipment/1"
                and plan["equipment"] == begin["equipment"] == receipt["equipment"] == recovery["equipment"]
                and isinstance(delta, list) and len(delta) == 3
                and all(type(v) in (int, float) and math.isfinite(v) for v in delta)
                and any(delta) and delta == begin["delta_mm"], "wrong equipment move intent")
        eq, pipe = plan["databases"]
        connected = {(b["branch"], b["nozzle"]) for b in pipe["branches"]}
        require(connected and eq["equipment"]["refno"] == plan["equipment"]
                and connected == {(n["cref"], n["refno"]) for n in eq["equipment"]["nozzles"] if n["cref"]},
                "incorrect equipment move connections")
        return
    impact = plan["impact"]
    require(plan["format"] == receipt["journal_format"] == recovery["journal_format"] == "project/4"
            and plan["target"] == begin["target"] == receipt["target"]
            and all(_same(impact, row["impact"]) for row in (begin, receipt, recovery)),
            "wrong project change intent")
    edges = impact["connections"]
    body = impact["action"]
    require(isinstance(edges, list) and edges and all(e["attribute"] in ("HREF", "TREF") for e in edges),
            "missing project change connections")
    design, peer = plan["databases"]
    expected = [{"refno": e["peer"], "attribute": "CREF", "old": e["branch"]} for e in edges]
    require(not peer["removed"] and _same(peer["cleared"], expected)
            and design["removed"] == impact["removed"], "wrong project change removals")
    if action.startswith("disconnect-"):
        end = action.split("-")[1]
        field = "HREF" if end == "head" else "TREF"
        require(body["kind"] == "disconnect_branch_end" and body["end"] == end
                and not impact["removed"]
                and edges == [{"attribute": field, "branch": plan["target"], "peer": body["expected_old"]}]
                and design["cleared"] == [{"refno": plan["target"], "attribute": field, "old": body["expected_old"]}],
                "wrong branch disconnect")
    else:
        require(action in ("delete-pipe", "delete-branch") and body["kind"] == action.replace("-", "_")
                and plan["target"] in impact["removed"] and all(e["branch"] in impact["removed"] for e in edges)
                and not design["cleared"], "wrong project deletion")


def checked_plan(folder, action, mode, bases):
    for relative in files(folder):
        digest(folder / relative)
    preview, op, name = _identity(folder)
    move = action == "move-multi"
    copy = mode == "copy"
    require(mode in ("copy", "isolated-in-place") and name.startswith("move-" if move else "change-"),
            "wrong change mode or plan type")
    state = folder / "state" / op
    plan = load(state / name)
    fingerprint = digest(state / name)
    require(name.endswith(fingerprint + ".json") and preview.pop("status") == "previewed",
            "changed project preview")
    preview.pop("plan")
    visible = plan if move else {k: v for k, v in plan.items() if k != "dependencies"}
    require(_same(preview, visible)
            and plan["project"] == "AMS" and plan["mdb"] == "/ALL", "preview differs from pinned plan")
    receipt, recovery = (load(folder / f"{part}.json") for part in ("commit", "recovery"))
    require(receipt["operation_id"] == recovery["operation_id"] == op
            and receipt["status"] == recovery["status"] == "verified"
            and receipt["copy"] is copy and (not move or recovery["copy"] is copy)
            and recovery["finalised"] is True and recovery["reason"] is None
            and receipt["replay_allowed"] is False and recovery["replay_allowed"] is False
            and PureWindowsPath(receipt["journal"]).parts[-2:] == (op, "journal.jsonl"),
            "unverified change publication or wrong mode")
    events = journal(state / "journal.jsonl")
    prefix = "move" if move else "project"
    phases = [prefix + "_prepared", prefix + "_backed_up", prefix + "_staged", "publishing", "published",
              "publishing", "published", prefix + "_verified"] + (["copy_published"] if copy else [])
    require([v["phase"] for v in events] == phases, "incomplete change publication")
    begin = events[0]["data"]
    require(begin["copy"] is copy and begin["plan_sha256"] == fingerprint
            and all(_same(begin[k], plan[k]) for k in ("format", "operation_id", "session", "project", "mdb"))
            and begin["schema"] == plan["dependencies"]["schema"]
            and same_plan(begin["changes"], plan["databases"])
            and begin["dependencies_sha256"] == document_hash(plan["dependencies"])
            and events[1]["data"] == events[7]["data"] == {"count": 2}, "change journal differs from plan")
    if move:
        require(begin.get("cross_database_in_place", False) is (not copy), "wrong multi-database mode")
    if copy:
        require(begin["destination"] == receipt["output"] == events[-1]["data"]["output"]
                and begin["destination"] != plan["root"], "missing copy publication")
    else:
        require(begin["root"] == plan["root"] and begin["destination"] is None and receipt.get("output") is None,
                "unexpected in-place destination")
    ids = [7997, 8000] if move else [8000, 7997]
    expected = events[2]["data"]["expected"]
    for rows in (plan["databases"], begin["databases"], receipt["databases"], recovery["databases"]):
        require([row["dbno"] for row in rows] == ids and all(type(row["dbno"]) is int for row in rows),
                "wrong change database order")
    require(len(expected) == 2, "missing staged database")
    _intent(action, plan, begin, receipt, recovery)
    for i, db in enumerate(ids):
        before, after = bases[str(db)], bases[str(db)] + 1
        change = plan["databases"][i]
        start = begin["databases"][i]
        original = start["source"]
        staged, saved, checked = expected[i], receipt["databases"][i], recovery["databases"][i]
        path = PureWindowsPath(start["relative"])
        require(path == PureWindowsPath(f"AvevaMarineSample/ams000/ams{db}_0001")
                and original["dbno"] == db and original["session"] == before
                and change["previous"] == before and change["written"] == after
                and all(type(n) is int for n in (original["session"], change["previous"], change["written"]))
                and events[3 + 2*i]["data"] == events[4 + 2*i]["data"] == {"dbno": db},
                f"wrong change source, session or publication order for {db}")
        pin = plan["dependencies"]["files"][start["relative"]]
        require(pin["sha256"] == original["sha256"] and pin["bytes"] == original["bytes"]
                and original["sha256"] != staged["sha256"]
                and type(change["append_pages"]) is int and change["append_pages"] > 0
                and original["bytes"] + original["page_size"] * change["append_pages"]
                == staged["bytes"] == checked["bytes"], f"wrong change footprint for {db}")
        require(staged["session"] == saved["session"] == checked["session"] == after
                and all(type(row["session"]) is int for row in (staged, saved, checked))
                and all(isinstance(h, str) and SHA.fullmatch(h) for h in
                        (original["sha256"], staged["sha256"], staged["appended_sha256"]))
                and staged["sha256"] == saved["sha256"] == checked["sha256"]
                and staged["appended_sha256"] == saved["appended_sha256"]
                and checked["state"] == "published" and checked["publication_attempted"] is True
                and checked["publication_confirmed"] is True and checked["append_verified"] is True
                and checked["pending_marker"] is False and checked["old_head_visible"] is False,
                f"wrong change publication or recovery for {db}")
    return plan


def publication(folder, action, mode, bases):
    return checked_plan(folder, action, mode, bases)["operation_id"]
