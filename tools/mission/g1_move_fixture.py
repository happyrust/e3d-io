"""Synthetic AMS movement histories. No E3D process or external project is used."""
import hashlib
import json
from pathlib import Path
import math
import struct
import compare_equipment as equip

import move_first_save as first
from test_write_first_save import sample
from write_evidence import document_hash, load
from verify_equipment_move_evidence import OFFSETS, SIDES
import write_g1_move as move


def inputs():
    return [dict(Path="D:/prepared/" + first.relative(n).as_posix(), Hash=str(i+1)*64)
            for i, (n, _, _) in enumerate(first.PAIRS)]


def publication(path, env):
    op = "equipment-abc-10-" + ("0" if env == "primary" else "1")
    folder = path / "state" / op
    folder.mkdir(parents=True)
    databases = []
    files = {}
    expected = []
    committed = []
    for pin, (n, _, session) in zip(inputs(), first.PAIRS):
        relative = first.relative(n).as_posix()
        snap = dict(sha256=pin["Hash"], bytes=10*2048)
        files[relative] = snap
        databases.append(dict(relative=relative, dbno=n,
                               source=dict(snap, session=session-1, page=4, end=5)))
        item = dict(session=session, page=10, end=10, sha256="4"*64, appended_sha256="3"*64)
        expected.append(item)
        committed.append(dict(item, dbno=n, state="published"))
    route = dict(nozzle="24381/57801", end="tail", branch="24384/26732",
                 elbows=[dict(refno="24384/26736")], selection=[dict(tube="13245/838807")]*5)
    changes = [dict(dbno=7997, equipment=dict(nozzles=[{}]*8), branches=[]),
               dict(dbno=8000, equipment=None, branches=[route])]
    plan = dict(operation_id=op, databases=changes, in_place=False, equipment="24381/57737",
                delta_mm=[0,0,50], session=dict(user="TEST", comment="test"),
                dependencies=dict(files=files, schema={}))
    content = json.dumps(plan).encode()
    plan_hash = hashlib.sha256(content).hexdigest()
    name = f"move-{plan_hash}.json"
    (folder / name).write_bytes(content)
    write(path / "preview.json", dict(plan, plan=name, status="previewed"))
    receipt = dict(operation_id=op, status="verified", copy=True, replay_allowed=False,
                   finalised=True, output="D:/fixture/writer", databases=committed)
    for file in ("commit.json", "recovery.json"):
        write(path / file, receipt)
    phases = [
        ("move_prepared", dict(operation_id=op, changes=changes, plan_sha256=plan_hash,
                               schema={}, copy=True, session=plan["session"], delta_mm=[0,0,50],
                               databases=databases, destination=receipt["output"])),
        ("move_backed_up", dict(count=2)), ("move_staged", dict(expected=expected)),
        ("publishing", dict(dbno=7997)), ("published", dict(dbno=7997)),
        ("publishing", dict(dbno=8000)), ("published", dict(dbno=8000)),
        ("move_verified", dict(count=2)), ("copy_published", dict(output=receipt["output"]))]
    previous = ""
    with (folder / "journal.jsonl").open("xb") as file:
        for i, (phase, body) in enumerate(phases):
            item = dict(sequence=i, previous=previous, phase=phase, data=body)
            raw = json.dumps(item, separators=(",", ":")).encode()
            previous = hashlib.sha256(raw).hexdigest()
            file.write(b'{"digest":"' + previous.encode() + b'","item":' + raw + b'}\n')


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value), encoding="utf8")


def make_move(test, path, side, i, pins):
    folder = path / side / f"move-{i}"
    folder.mkdir(parents=True)
    pid = 8000 + i + 10 * (side == "writer")
    (folder / "tty.pid").write_text(str(pid))
    test.runtime(folder / "runtime.jsonl", "run.mac", pid, pins[4]["Hash"], pins[5]["Hash"])
    marker = f"MOVE-{pid:032x}"
    branch = "/IO-EQUIP-065/B1"
    desc = f"MOVE-CONTINUE-{i}" if i else "unset"
    note = [f"DESC '{desc}'"] if i else []
    z, height = 3966.8 - OFFSETS[i], 5111 - OFFSETS[i]
    commands = ["=24381/57737", f"POS E 596.16 S 9475.14 D {height}", *note, branch,
                f"TPOS E 3114.392535356683 S 13150.270902140908 D {z:.1f}", *note, branch + "/E4",
                f"POS E 7528.578337 S 12872.553871 D {z:.1f}", "SAVEWORK",
                "=24381/57737", "Q POS", "Q DESC", branch, "Q TPOS", "Q DESC"]
    macro = ["ONERROR CONTINUE", f'ALPHA LOG "D:/fixture/{side}/move-{i}/attributes.log" OVER', "PREC 6 DP"]
    for command in commands:
        macro.extend([command, "handle any", "  $P PML-ERR $!!error.text", "endhandle"])
    macro.extend(["$P " + marker, "ALPHA LOG END", "FINISH"])
    (folder / "run.mac").write_text("\n".join(macro), encoding="ascii")
    log = ["SIMULATED", "EQUIPMENT", "BRANCH", "EQUIPMENT",
           f"Position E 596.16mm S 9475.14mm D {height}mm", f"Description {desc}", "BRANCH",
           f"Tposition E 3114.392535mm S 13150.270902mm D {z:.1f}mm", f"Description {desc}", marker]
    (folder / "attributes.log").write_text("\n".join(log), encoding="ascii")


def capture(test, folder, compare):
    path = folder / "move"
    archive = path / "first-save"
    if not path.exists():
        pre = folder / "preflight"
        orig = load(pre / "inputs.json")
        pins = [orig[i] for i in (5,4,3,0,1,2)]
        for name in ("parity_exempt.tsv", "equipment_export.mac"):
            pins.append(dict(Path="D:/tools/"+name, Hash=test.digest(Path(move.__file__).with_name(name))))
        write(path / "pins.json", pins)
        write(path / "inputs.json", inputs())
        write(path / "preflight-sha256.json", {p.name: test.digest(p) for p in pre.iterdir()})
        publication(path, folder.name)
        for n, role, session in first.PAIRS:
            file = path / "native" / first.relative(n)
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(sample(n, session))
        make_move(test, path, "native", 0, pins)
        first_sha = first.capture(path)
        write(path / "first-save-pin.json", dict(sha256=first_sha))
        events = []
        for i, lift in enumerate(OFFSETS):
            for side in SIDES:
                if i:
                    make_move(test, path, side, i, pins)
            for n, role, begin in first.PAIRS:
                ses = begin + i
                row = dict(sesno=ses, page=10+i*6, end_page=10+i*6, previous_page=4+i*6,
                           index_root=9+i*6, user="TEST", comment="test")
                event = dict(db=role, session=ses, round=i, strict=0, lift=lift, native=row, writer=row)
                if not i:
                    event["first_save_sha256"] = first_sha
                events.append(event)
                diff = json.loads(json.dumps(compare))
                diff.update(session_a=ses, session_b=ses, session_page_a=row["page"], session_page_b=row["page"])
                diff["content"]["base_session"] = begin-2
                diff["content"]["record"]["compared"] = 2
                for letter, side in zip("ab", SIDES):
                    diff[f"input_{letter}"] = f"D:/{folder.name}/{side}/" + first.relative(n).as_posix()
                test.write(path / f"{role}-{i}.json", diff)
        write(path / "events.json", events)
        for i, lift in enumerate(OFFSETS):
            for side in SIDES:
                make_export(test, path, side, i, lift, pins)
    return path, document_hash(move.snapshot(path, archive)), test.digest(archive / "capture.json")


def route_rvm(ports, centres):
    """An independent nine-part tube/elbow RVM with the same tangent points."""
    out = bytearray()

    def block(name, payload=b""):
        out.extend(struct.pack(">7I", *name.encode(), len(out)+28+len(payload), 0, 2))
        out.extend(payload)

    def string(value):
        words = (len(value) + 3) // 4
        return struct.pack(">I", words) + value.ljust(4*words, b"\0")

    def group(name):
        block("CNTB", string(name.encode()) + bytes(16))

    def axis(start, end):
        diff = [b-a for a, b in zip(start, end)]
        return [x/math.hypot(*diff) for x in diff]

    def cross(a, b):
        return [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]]

    block("HEAD", string(b"") * 2 + string(b"Mon Dec 21 10:00:00 2026") + string(b"") * 2)
    block("MODL")
    for name in ("/1RX03-PIPEBJ", "/1RX03-MSUP", equip.PIPE, equip.BRANCH):
        group(name)
    for i, (a, b) in enumerate(zip(ports, ports[1:])):
        if i % 2:
            key = f"E{i//2+1}"
            group(equip.BRANCH + "/" + key)
            centre = centres[key]
            x, y = axis(centre, a), axis(centre, b)
            z = cross(x, y)
            shape = [0, 0, -36.5, 131.5, 131.5, 36.5, 95, 36.5, math.pi/2]
            kind = 4
        else:
            group(f"TUBE {i//2+1} of BRANCH " + equip.BRANCH)
            centre = [(a[j]+b[j])/2 for j in range(3)]
            z = axis(a, b)
            x = axis([0]*3, cross([1,0,0] if abs(z[0]) < .9 else [0,1,0], z))
            y = cross(z, x)
            length = math.dist(a, b)
            shape = [-36.5, -36.5, -length/2, 36.5, 36.5, length/2, 36.5, length]
            kind = 8
        transform = [v*.001 for v in (*x, *y, *z, *centre)]
        block("PRIM", struct.pack(">I" + "f"*(12+len(shape)), kind, *transform, *shape))
        block("CNTE")
    for _ in range(4):
        block("CNTE")
    block("COLR")
    block("END:")
    return out.ljust(3520, b"\0")


def attributes(ports):
    result = ["EQUIPMENT-BEGIN"]
    labels = equip.nozzle_names(None)
    names = [equip.PIPE, equip.BRANCH] + [equip.BRANCH + f"/E{i}" for i in range(1,5)]
    names += ["=" + ref for ref in equip.TARGETS]
    for i, name in enumerate(names):
        typ = (["PIPE", "BRAN"] + ["ELBO"]*4 + ["NOZZ"]*2)[i]
        display = name if i < 6 else labels[i-6]
        title = (["PIPE", "BRANCH"] + ["ELBOW"]*4)[i]+" "+name if i < 6 else display
        owner = (["/1RX03-MSUP", equip.PIPE] + [equip.BRANCH]*4 + list(equip.OWNERS))[i]
        ref = f"24384/{26731+i}" if i < 6 else equip.TARGETS[i-6]
        result.extend(["ELEMENT "+name, title, "Ref ="+ref, "Owner "+owner, "Attributes"])
        body = ["Name "+display, "Type "+typ, "Owner "+owner]
        if i < 6:
            body.append("Deldsg FALSE")
        if i == 1:
            body += ["Href "+labels[0], "Tref "+labels[1], "Hposition "+equip.position(ports[0]),
                     "Tposition "+equip.position(ports[-1]), "Hbore 65mm", "Tbore 65mm",
                     "Hstube /UAC1/CPP00124:P,65", "Hdirection N 34 W", "Tdirection E 3.6 N"]
        if 2 <= i < 6:
            body += [f"Arrive {i%2+1}", f"Leave {2-i%2}", "Cref Nulref",
                     "Spref /UAC1/CPE00508:EL,65,65", "Lstube /UAC1/CPP00124:P,65"]
            if i in (2, 5):
                a, b = (2,1) if i == 2 else (7,8)
                body.append("Position "+equip.position((*ports[a][:2], ports[b][2])))
        if i >= 6:
            body.append("Cref "+equip.BRANCH)
        count = ([79,107]+[60]*4+[23]*2)[i]
        result += body + [f"Field{j} unset" for j in range(count-len(body))] + ["Members"]
    result += [" 1 BRAN 1 "+equip.BRANCH] + [f" {j} ELBO {j} {equip.BRANCH}/E{j}" for j in range(1,5)]
    dirs = ["S 34 E", "U", "S", "D", "N", "D", "W 3.6 S", "U", "N 34 W", "E 3.6 N"]
    for idx, direction in zip([1,2,4,3,5,6,8,7,0,9], dirs):
        result += ["Pposition "+equip.position(ports[idx]), "Pdirection "+direction, "Ppbore 65mm",
                   "Ppconnect "+("FBD" if idx in (0,9) else "BWD")]
    return "\n".join(result + ["GEOMETRY-START", "PIPE-EXPORTED"])


def make_export(test, root, side, i, lift, pins):
    folder = root / side / f"export-{i}"
    folder.mkdir(parents=True)
    pid = 9000+i+10*(side=="writer")
    (folder/"tty.pid").write_text(str(pid))
    test.runtime(folder/"runtime.jsonl", "run.mac", pid, pins[4]["Hash"], pins[5]["Hash"])
    macro = Path(move.__file__).with_name("equipment_export.mac").read_text(encoding="ascii")
    (folder/"run.mac").write_text(macro.replace("@DIR@",f"D:/fixture/{side}/export-{i}"),encoding="ascii")
    checks = []
    for label in ("BRANCH "+equip.BRANCH, "NOZZLE =24381/57710", "NOZZLE =24381/57801"):
        checks.extend(["check", "start", label, "detail", "*--* NO DATA INCONSISTENCIES *--*"])
    (folder/"check.log").write_text("\n".join(checks+["CHECK-DONE"]))
    state = [dict(sha256_except_expng="a"*64, expng=3)]*2
    write(folder/"states.json", dict(before=state, after=state))
    ports = equip.PORTS[:7]+[(x,y,z+lift) for x,y,z in equip.PORTS[7:]]
    x,y,z = equip.CENTRES["E4"]
    (folder/"pipe.rvm").write_bytes(route_rvm(ports, dict(equip.CENTRES, E4=(x,y,z+lift))))
    (folder/"attributes.log").write_text(attributes(ports))
    def counts(n):
        return dict(agree=n,total=n,waiting=0,counterexamples=0)
    branch = dict(catalogue_unreachable=dict(count=0), entries_k=counts(5), head=counts(1),
                  tube=counts(4), member_built_in=counts(4))
    write(folder/"spatial.json", dict(rules="confirmed",errors=[],databases=[
        dict(unreadable_records=[], refno="24384/26732", sesno=1216+i, authored_elements=5,
             entries=9, coverage=counts(5), flags=counts(9), key0=counts(9), branch=branch)]))
    for rid, noun in zip(move.IDS, ("EQUI","SUBE","SUBE","NOZZ","SUBE","NOZZ","BRAN","ELBO"), strict=True):
        high, session = (24381,525+i) if rid > 50000 else (24384,1216+i)
        ref = f"{high}/{rid}"
        vals = {}
        if rid == 57737:
            vals = dict(POS=[596.16,-9475.14,-5111+lift], ORI=[0,-90,93.6])
        if noun == "SUBE":
            vals["CACHID"] = i+(2 if rid==57798 else 1)
        if noun == "NOZZ":
            vals["CREF"] = dict(display="24384/26732")
        if rid == 57801:
            vals.update(POS=[1163.2,-2282.5,3826],ORI=[180,0,90])
        if rid == 26732:
            vals.update(TPOS=[3114.392535356683,-13150.270902140908,-3966.8+lift],
                        HREF=dict(display="24381/57710"),TREF=dict(display="24381/57801"))
        if rid == 26736:
            vals["POS"] = [7528.578337,-12872.553871,-3966.8+lift]
        if i and rid in (57737,26732):
            vals["DESC"] = f"MOVE-CONTINUE-{i}"
        record = dict(selected_session_number=session, noun_name=noun, refno=dict(display=ref),
                      attributes=[dict(name=k,value=v) for k,v in vals.items()])
        write(folder/f"{rid}.json",record)
        write(folder/f"map-{rid}.json",dict(sesno=session,refno=ref,entries=[[1,high,rid]+[0]*8]))
        if i<3 and rid in move.HISTORY:
            write(folder/f"historical-{rid}.json",record)
