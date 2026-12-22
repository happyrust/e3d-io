"""Minimal simulated receipts for G1 validation tests. Never used for project acceptance."""
from copy import deepcopy
import hashlib
import json
from pathlib import PureWindowsPath

from write_evidence import document_hash, load
from write_g1_policy import ACTIONS
import write_g1_changes as changes


def write(path, data):
    path.parent.mkdir(exist_ok=True, parents=True)
    path.write_bytes(json.dumps(data, ensure_ascii=False, sort_keys=True).encode())


def chain(path, events):
    rows = []
    previous = ""
    for i, (phase, data) in enumerate(events):
        item = dict(phase=phase, data=data, sequence=i, previous=previous)
        payload = json.dumps(item, sort_keys=True, separators=(",", ":")).encode()
        previous = hashlib.sha256(payload).hexdigest()
        rows.append(b'{"digest":"' + previous.encode() + b'","item":' + payload + b'}\n')
    path.write_bytes(b"".join(rows))


def publication(target, dest, op, action, mode, bases):
    copy = mode == "copy"
    moving = action == "move-multi"
    prefix = "move" if moving else "project"
    file = "move" if moving else "change"
    fmt = "move-equipment/1" if moving else "project/4"
    source = dest.parent / "source" if copy else dest
    state = target / "state" / op
    state.mkdir(parents=True)
    member = "24384/26732"
    nozzle = "24381/57801"
    parent = "24384/26731"
    pipe = action == "delete-pipe"
    disconnect = action.startswith("disconnect-")
    end = action.split("-")[-1]
    field = "HREF" if end == "head" else "TREF"
    removed = [] if disconnect else ([parent, member] if pipe else [member])
    change = dict(kind=action.replace("-", "_"))
    if disconnect:
        change = dict(kind="disconnect_branch_end", end=end, expected_old=nozzle)
    impact = dict(action=change, owner="24384/47" if pipe else parent, removed=removed,
                  connections=[dict(branch=member, attribute=field, peer=nozzle)])
    base = dict(format=fmt, project="AMS", mdb="/ALL", operation_id=op,
                session={"user": "test", "comment": "fixture"})
    if moving:
        base.update(equipment="24381/57737", delta_mm=[0.0, 0.0, 50.0])
    else:
        base.update(impact=impact, target=parent if pipe else member)
    plan_rows, initial, staged, saved, final = [], [], [], [], []
    deps = dict(files={}, schema={"DESI": document_hash("DESI")}, dirs=[])
    for db in ([7997, 8000] if moving else [8000, 7997]):
        prior = bases[str(db)]
        relative = str(PureWindowsPath(f"AvevaMarineSample/ams000/ams{db}_0001"))
        sha = document_hash([action, db, prior])
        deps["files"][relative] = dict(sha256=sha, bytes=204800)
        initial.append(dict(dbno=db, relative=relative, source=dict(dbno=db, session=prior, bytes=204800,
                       page_size=2048, sha256=sha, extent=1, path=str(source / relative))))
        row = dict(dbno=db, previous=prior, written=prior+1, append_pages=2, spatial_pages=1)
        if moving:
            row.update(equipment=dict(refno=base["equipment"], nozzles=[dict(refno=nozzle, cref=member)])
                       if db == 7997 else None,
                       branches=[] if db == 7997 else [dict(branch=member, nozzle=nozzle)])
        elif db == 7997:
            row.update(cleared=[dict(refno=nozzle, attribute="CREF", old=member)], removed=[])
        else:
            row.update(cleared=[dict(refno=member, attribute=field, old=nozzle)] if disconnect else [],
                       removed=removed)
        plan_rows.append(row)
        published = dict(session=prior+1, sha256=document_hash([op, db, "written"]))
        result = dict(appended_sha256=document_hash([op, db, "append"]), **published)
        staged.append(dict(bytes=208896, **result))
        saved.append(dict(dbno=db, **result))
        final.append(dict(dbno=db, bytes=208896, **published, state="published", append_verified=True,
                          publication_attempted=True, publication_confirmed=True, pending_marker=False,
                          old_head_visible=False, page1_changed=False))
    plan = dict(base, databases=plan_rows, root=str(source), dependencies=deps, in_place=not moving)
    raw = json.dumps(plan, sort_keys=True).encode()
    pin = hashlib.sha256(raw).hexdigest()
    name = f"{file}-{pin}.json"
    (state / name).write_bytes(raw)
    preview = dict(plan, status="previewed", plan=str(state / name))
    if not moving:
        preview.pop("dependencies")
    write(target / "preview.json", preview)
    begin = dict(base, plan_sha256=pin, changes=plan_rows, schema=deps["schema"],
                 dependencies_sha256=document_hash(deps), databases=initial, copy=copy,
                 root=str(source), destination=str(dest) if copy else None)
    if moving and not copy:
        begin["cross_database_in_place"] = True
    events = [(prefix+"_prepared", begin), (prefix+"_backed_up", {"count": 2}),
              (prefix+"_staged", {"expected": staged})]
    for db in initial:
        events.extend([(p, {"dbno": db["dbno"]}) for p in ("publishing", "published")])
    events.append((prefix+"_verified", {"count": 2}))
    if copy:
        events.append(("copy_published", {"output": str(dest)}))
    chain(state / "journal.jsonl", events)
    common = dict(operation_id=op, status="verified", replay_allowed=False)
    commit = dict(common, copy=copy, journal=str(state / "journal.jsonl"), databases=saved)
    recovery = dict(common, databases=final, reason=None, finalised=True)
    if copy:
        commit["output"] = str(dest)
    if moving:
        commit["equipment"] = base["equipment"]
        recovery.update(format=fmt, equipment=base["equipment"], copy=copy)
    else:
        commit.update(target=base["target"], impact=impact, journal_format=fmt)
        recovery.update(impact=impact, journal_format=fmt)
    write(target / "commit.json", commit)
    write(target / "recovery.json", recovery)


def capture(test, folder, key, comparison, pins, operation):
    _, env, action, mode, db = key.split("/")
    op = "equipment-" + document_hash(operation or key.rsplit("/", 1)[0])[:8] + "-1-0"
    group = folder / "changes" / action / mode
    if not group.exists():
        prefix = PureWindowsPath("D:/change-test") / env / action / mode
        dest = prefix / "writer"
        bases = test.bases[action]
        publication(group, dest, op, action, mode, bases)
        proof = load(folder / "pins/inputs")["g1"]["preflight"]
        write(group / "preflight-sha256.json", {k: v["sha256"] for k, v in proof.items()})
        pid = 55000 + (env == "secondary") * 1000 + ACTIONS.index(action)*10 + (mode == "copy")*4
        for i, run in enumerate(changes.RUNS):
            launch = group / run
            launch.mkdir(parents=True)
            (launch / "tty.pid").write_text(str(pid+i), encoding="ascii")
            test.runtime(launch / "runtime.jsonl", "run.mac", pid+i, pins["core"], pins["core3d"])
            marker = f"G1-CHANGE {action} {op} {run}"
            macro = ("SAVEWORK\n" if i == 0 else "Q ATT\nCHECK CE\n") + "$P " + marker + "\n"
            (launch / "run.mac").write_text(macro, encoding="ascii")
            (launch / "attributes.log").write_text("BRANCH /IO/B1\n" + marker + "\n", encoding="ascii")
            if i:
                (launch / "check.log").write_text("*--* NO DATA INCONSISTENCIES *--*\nCHECK-DONE\n", encoding="ascii")
        for number, role in changes.PARTS.items():
            pair = deepcopy(comparison)
            for field, side in [("input_a", "native"), ("input_b", "writer")]:
                pair[field] = (prefix / side / "AvevaMarineSample/ams000" / f"ams{number}_0001").as_posix()
            pair["session_a"] = pair["session_b"] = bases[str(number)] + 1
            pair["content"]["base_session"] = bases[str(number)]
            write(group / (role + ".json"), pair)
    return group, op, document_hash(changes.snapshot(group)), group / (changes.PARTS[int(db)] + ".json")
