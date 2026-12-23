"""Minimal simulated receipts for G1 validation tests. Never used for project acceptance."""
from copy import deepcopy
import hashlib
import json
from pathlib import PureWindowsPath

from write_evidence import document_hash, load
from write_change_facts import PARTS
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
    zone = "24384/47"
    equip_zone = "24381/120"
    p0, p1 = [1., 2., 3.], [1., 2., 53.]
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
    if moving:
        deps["files"]["ams5053_0001"] = dict(sha256=document_hash("test"), bytes=2048)
        base["catalogue_inputs"] = [dict(dbno=5053, session=1, relative="ams5053_0001",
                                          file_id="fixture-catalogue", sha256=document_hash("test"))]
    for db in ([7997, 8000] if moving else [8000, 7997]):
        prior = bases[str(db)]
        relative = str(PureWindowsPath(f"AvevaMarineSample/ams000/ams{db}_0001"))
        sha = document_hash([action, db, prior])
        deps["files"][relative] = dict(sha256=sha, bytes=204800)
        initial.append(dict(dbno=db, relative=relative, source=dict(dbno=db, session=prior, bytes=204800,
                       page_size=2048, sha256=sha, extent=1, path=str(source / relative))))
        row = dict(dbno=db, previous=prior, written=prior+1, append_pages=2, spatial_pages=1)
        if moving:
            row.update(equipment=dict(refno=base["equipment"], owner=equip_zone, before_mm=p0, after_mm=p1,
                       world_before_mm=p0, world_after_mm=p1, members=[base["equipment"], nozzle],
                       nozzles=[dict(refno=nozzle, cref=member)])
                       if db == 7997 else None,
                       branches=[] if db == 7997 else [dict(branch=member, nozzle=nozzle, end="tail", pipe=parent,
                       opposite=None, fixed=dict(peer=None, pos_mm=[1., 2., -7.], direction=[1., 0., 0.],
                       bore_mm=65., connection="FBD"), members=[], elbows=[], before_mm=p0, after_mm=p1,
                       direction=[0., 0., -1.], bore_mm=65., connection="FBD",
                       unchanged=[], selection=[dict(span=0, tube="13245/838807")],
                       tube_geometry=[dict(span=0, refno=member,
                          spec=dict(spec="13245/838807", diameter_mm=1., flags=0, type_word=631901),
                          before_mm=[p0, [1., 2., -7.]], after_mm=[p1, [1., 2., -7.]])],
                       world_before_mm=p0, world_after_mm=p1, spans_before_mm=[10.], spans_after_mm=[60.])])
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

    def obj(ref, noun, owner, members, name=None, **attrs):
        spatial = []
        if noun in ("BRAN", "NOZZ"):
            spatial.append([100000000, *map(int, ref.split("/")), int(noun == "BRAN"), 0, 0, 0, 10, 20, 20, 0])
        return dict(record=dict(type=noun, owner=owner, name=name, members=members, attrs=attrs),
                    lookup=ref if name else None, entries=spatial)

    rows = {member: obj(member, "BRAN", parent, [], "/IO/B1", HREF=nozzle if field == "HREF" else None,
                        TREF=nozzle if field == "TREF" else None, TPOS=p0, HPOS=p0,
                        HDIR=[1., 0., 0.], HBOR=65., HCON=dict(raw=534417, text="FBD")),
            parent: obj(parent, "PIPE", zone, [member], "/IO"),
            nozzle: obj(nozzle, "NOZZ", "24381/57737", [], CREF=member, POS=p0)}
    if pipe:
        rows[zone] = obj(zone, "ZONE", "24384/1", [parent], "/ZONE")
    if moving:
        rows[member]["record"]["attrs"].update(
            HPOS=[1., 2., -7.], HSTU="13245/838807", TDIR=[0., 0., -1.],
            TBOR=65., TCON=dict(raw=534417, text="FBD"))
        # A vertical tube at (1, 2) mm, diameter 1 mm, from z=-7 to z=3.
        rows[member]["entries"] = [[700000015, 24384, 26732, 1, 5, 15, 2**32-70, 15, 25, 30, 0]]
        rows[equip_zone] = obj(equip_zone, "ZONE", "24381/1", [base["equipment"]], "/ZONE2")
        rows[base["equipment"]] = obj(base["equipment"], "EQUI", equip_zone, [nozzle], "/EQUIPMENT", POS=p0)
    after = deepcopy(rows)
    if moving:
        after[member]["record"]["attrs"]["TPOS"] = p1
        after[base["equipment"]]["record"]["attrs"]["POS"] = p1
        after[member]["entries"][0][9] += 500
        for idx in (6, 9):
            after[nozzle]["entries"][0][idx] += 500
    else:
        after[nozzle]["record"]["attrs"]["CREF"] = None
        if disconnect:
            after[member]["record"]["attrs"][field] = None
        else:
            after[impact["owner"]]["record"]["members"] = []
            for ref in removed:
                after[ref] = dict(record=None, lookup=None, entries=[])
    for db, role in PARTS.items():
        prev = bases[str(db)]
        relative = PureWindowsPath(f"AvevaMarineSample/ams000/ams{db}_0001")
        def selected(records):
            return {k: v for k, v in records.items() if k.startswith(str(16384+db)+"/")}
        current = dict(format="change-facts/1", dbno=db, base_session=prev, before=selected(rows))
        write(target / "before" / (role+".json"), dict(current, session=prev, db=str(source/relative),
              sha256=deps["files"][str(relative)]["sha256"], after=selected(rows)))
        for side in ("native", "writer"):
            result_hash = (document_hash([op, db, "written"]) if side == "writer"
                           else document_hash([op, db, "native"]))
            write(target / side / "reopen" / (role+".json"), dict(current, session=prev+1,
                  db=str(dest.parent/side/relative), sha256=result_hash, after=selected(after)))
    if moving:
        for where in ("before", "native/reopen", "writer/reopen"):
            original = load(target / where / "design.json")
            item = original["after"][member]
            spec = dict(spec="13245/838807", diameter_mm=1., flags=0, type_word=631901)
            report = dict(format="move-space/1", branch=member, pipe=parent, order=[member],
                          dbno=8000, session=original["session"], sha256=original["sha256"], db=original["db"],
                          origin_mm=[0.,0.,0.], rotation=[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],
                          catalogues=[dict(dbno=5053, session=1, sha256=document_hash("test"))],
                          segments=[dict(refno=member, entry="head", k=1, spec=spec, holds=True, failure=None,
                                    ends_mm=[item["record"]["attrs"][k] for k in ("TPOS", "HPOS")])],
                          entries={member:item["entries"]})
            write(target / where / changes.facts.write_move_space.name(member), report)
    focus = base["equipment"] if moving else base["target"]
    survivors = [focus, member, nozzle] if moving else [impact["owner"] if removed else member, nozzle]
    return focus, survivors


def capture(test, folder, key, comparison, pins, operation):
    _, env, action, mode, db = key.split("/")
    op = "equipment-" + document_hash(operation or key.rsplit("/", 1)[0])[:8] + "-1-0"
    group = folder / "changes" / action / mode
    if not group.exists():
        prefix = PureWindowsPath("D:/change-test") / env / action / mode
        dest = prefix / "writer"
        bases = test.bases[action]
        focus, survivors = publication(group, dest, op, action, mode, bases)
        proof = load(folder / "pins/inputs")["g1"]["preflight"]
        write(group / "preflight-sha256.json", {k: v["sha256"] for k, v in proof.items()})
        pid = 55000 + (env == "secondary") * 1000 + ACTIONS.index(action)*10 + (mode == "copy")*4
        for i, run in enumerate(changes.RUNS):
            launch = group / run
            launch.mkdir(parents=True, exist_ok=True)
            (launch / "tty.pid").write_text(str(pid+i), encoding="ascii")
            test.runtime(launch / "runtime.jsonl", "run.mac", pid+i, pins["core"], pins["core3d"])
            marker = f"G1-CHANGE {action} {op} {run}"
            refs = [focus] if not i else survivors
            queries = "".join(f"={ref}\nQ REFNO\n" + ("Q ATT\nCHECK CE\n" if i else "") for ref in refs)
            change = {"delete-pipe": "DELETE PIPE", "delete-branch": "DELETE BRAN",
                      "disconnect-head": "DISCONNECT HEAD", "disconnect-tail": "DISCONNECT TAIL",
                      "move-multi": "POS E 1 N 2 U 53\n=24384/26732\nTPOS E 1 N 2 U 53"}[action]
            macro = queries + (change + "\nSAVEWORK\n" if not i else "") + "$P " + marker + "\n"
            (launch / "run.mac").write_text(macro, encoding="ascii")
            lines = ""
            for ref in refs:
                lines += f"Ref ={ref}\n"
                if not i:
                    continue
                role = "peer" if ref.startswith("24381/") else "design"
                rec = load(launch / (role+".json"))["after"][ref]["record"]
                lines += "Attributes\nType " + rec["type"] + "\n"
                if rec["name"]:
                    lines += "Name " + rec["name"] + "\n"
                for attr in ("HREF", "TREF", "CREF"):
                    if attr in rec["attrs"]:
                        peer = rec["attrs"][attr]
                        lines += attr.title() + " " + ("=" + peer if peer else "Nulref") + "\n"
            (launch / "attributes.log").write_text(lines + marker + "\n", encoding="ascii")
            if i:
                (launch / "check.log").write_text("*--* NO DATA INCONSISTENCIES *--*\n" * len(refs) + "CHECK-DONE\n", encoding="ascii")
        for number, role in changes.PARTS.items():
            pair = deepcopy(comparison)
            for field, side in [("input_a", "native"), ("input_b", "writer")]:
                pair[field] = (prefix / side / "AvevaMarineSample/ams000" / f"ams{number}_0001").as_posix()
            pair["session_a"] = pair["session_b"] = bases[str(number)] + 1
            pair["content"]["base_session"] = bases[str(number)]
            write(group / (role + ".json"), pair)
    return group, op, document_hash(changes.snapshot(group)), group / (changes.PARTS[int(db)] + ".json")
