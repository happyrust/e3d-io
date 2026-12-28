"""Synthetic X5 continuation files for testing offline verification only."""
import hashlib
import json
from copy import deepcopy
from pathlib import Path
import struct

from write_evidence import document_hash, load


WRITER = {244: {'input': [{'op': 'set', 'refno': '24383/101743', 'attrs': {'DESC': 'V2-EQUAL-INPUT'}}],
       'output': [{'attrs': ['DESC'], 'index': 0, 'op': 'set', 'refno': '24383/101743'}]},
 245: {'input': [{'op': 'set', 'refno': '24383/101743', 'attrs': {'TPOS': '13000 9341.29 -4004.8'}}],
       'output': [{'attrs': ['TPOS'], 'index': 0, 'op': 'set', 'refno': '24383/101743'}]},
 246: {'input': [{'op': 'insert',
                  'owner': '24383/101743',
                  'id': 'el',
                  'noun': 'ELBO',
                  'attrs': {'DELDSG': 'FALS',
                            'NAME': '/V2-VERIFY-ELBO',
                            'POSI': 'true',
                            'ORIL': 'true',
                            'SPRE': '=13245/838941',
                            'LSTU': '=13245/838807',
                            'ARRI': '1',
                            'LEAV': '2',
                            'POS': '10800 9341.29 -4004.8',
                            'ORI': '0 0 0'}}],
       'output': [{'attrs': ['DELDSG',
                             'NAME',
                             'POSI',
                             'ORIL',
                             'SPRE',
                             'LSTU',
                             'ARRI',
                             'LEAV',
                             'POS',
                             'ORI'],
                   'given': '24383/101744',
                   'id': 'el',
                   'index': 0,
                   'noun': 'ELBO',
                   'op': 'insert',
                   'owner': '24383/101743',
                   'refno': '24383/101744'}]},
 247: {'input': [{'op': 'delete', 'refno': '24383/101744'}],
       'output': [{'index': 0, 'op': 'delete', 'refno': '24383/101744'}]}}


for number, index, pos, axis in ((246, 0, "10800 11541.29 -4004.8", "0 -1 0"),
                                (247, 1, "13000 9341.29 -4004.8", "-1 0 0")):
    WRITER[number]["input"].insert(index, dict(op="set", refno="24383/101743", attrs=dict(TPOS=pos, TDIR=axis)))
    WRITER[number]["output"].insert(index, dict(op="set", refno="24383/101743", attrs=["TPOS","TDIR"]))
    for j, result in enumerate(WRITER[number]["output"]):
        result["index"] = j


def tube():
    # One DN65 tube between the expected final endpoints, in an RVM container.
    out = bytearray()

    def block(name, payload=b""):
        end = len(out) + 28 + len(payload)
        out.extend(struct.pack(">7I", *name.encode(), end, 0, 1))
        out.extend(payload)

    def string(value):
        words = (len(value) + 3) // 4
        return struct.pack(">I", words) + value.ljust(4 * words, b"\0")

    block("HEAD", string(b"") * 2 + string(b"Mon Dec 21 10:00:00 2026") + string(b"") * 2)
    block("MODL")
    for name in (b"TEST", b"ZONE", b"PIPE", b"/E3DIO-X5-V2-BRAN", b"TUBE 1 of BRANCH /E3DIO-X5-V2-BRAN"):
        block("CNTB", string(name))
    block("PRIM", struct.pack(">I20f", 8, 0, .001, 0, 0, 0, .001, .001, 0, 0,
                              11.5, 9.34129, -4.0048, -36.5, -36.5, -1500, 36.5, 36.5, 1500, 36.5, 3000))
    for _ in range(5):
        block("CNTE")
    block("COLR")
    block("END:")
    return out.ljust(1760, b"\0")


def pin(base):
    return document_hash({p.relative_to(base).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                          for p in base.rglob("*") if p.is_file()})


def initial(cache):
    return dict(format="x5-start/1", database=("a" if cache == 1 else "b") * 64, cache=cache,
                head=dict(sesno=243, page=2430, previous_page=2420, end_page=2431, index_root=2429),
                base_sesno=242, reason=0)


def variant_pin():
    tokens = [f"{n+10000:032x}" for n in range(20)]
    tokens[2] = "d" * 32
    return dict(format="x5-native-seed/2",branch="24383/101743",session=243,dbno=7999,
                preparation_tokens=tokens,
                start_sha256=document_hash(initial(1055)),
                cache=1055,round=3,token="d"*32,
                **{k:"b"*64 for k in ("batch","database","project","preflight","core","reader")})


def capture(test, folder, start, comparison):
    base = folder / "x5" / start
    sample = "first-0" if start == "baseline" else "first-1"
    root = base / sample
    if root.exists():
        return root
    root.mkdir(parents=True)
    preflight = folder / "preflight"
    pins = load(preflight / "inputs.json")
    test.write(base / "inputs.json", [pins[i] for i in (0, 1, 2, 3, 5, 4)] + [
        dict(Path="D:/tools/parity_exempt.tsv", Hash=test.digest(folder / "pins/exemptions"))])
    test.write(base / "preflight-sha256.json", {p.name: test.digest(p) for p in preflight.iterdir()})
    cache = 1 if start == "baseline" else 1055
    test.write(root / "source-243.json", initial(cache))
    if start == "variant":
        test.write(root / "seed.json", variant_pin())
    for side in ("native", "writer"):
        for n in range(243, 249):
            p = root / side / str(n)
            p.mkdir(parents=True)
            test.write(p / "session.json", dict(
                sesno=n, page=n*10, previous_page=n*10-10, end_page=n*10+1, index_root=n*10-1,
                tail=dict(base_sesno=n-1, reason=0)))
            if n == 243:
                test.write(p / "source-243.json", initial(cache))
            desc = {"kind": "unset"} if n == 243 else ("V2-REOPENED" if n == 248 else "V2-EQUAL-INPUT")
            value = cache + (n >= 246) + (n >= 247)
            count = 3 if n == 246 else 1
            elements = 2 if n == 246 else 1
            spatial = dict(agree=elements, total=elements)
            keys = [[1399959587, 24383, 101743, 1, 100000, 93048, 4294926883,
                     107050 if n == 246 else 120000 if n < 245 else 130000, 93778, 4294927613, 2]]
            test.write(p / "record.json", dict(side=side, session=n, initial=sample, explicit="decoded_explicit",
                       description=desc, cache=value, keys=keys, entries=count, spatial=spatial))
            test.write(p / "BRAN.json", dict(noun_name="BRAN", noun_hash=808220, selected_session_number=n,
                       refno=dict(display="24383/101743", word0=24383, word1=101743), attributes=[
                           dict(name="NAME", value="/E3DIO-X5-V2-BRAN"), dict(name="DESC", value=desc),
                           dict(name="TPOS", value=[10800, 11541.29, -4004.8] if n == 246 else [12000 if n < 245 else 13000, 9341.29, -4004.8]),
                           dict(name="TDIR", value=[0, -1, 0] if n == 246 else [-1, 0, 0]), dict(name="HDIR", value=[1, 0, 0]),
                           dict(name="HPOS", value=[10000, 9341.29, -4004.8]),
                           dict(name="HSTU", value={"display": "13245/838807"}),
                           dict(name="CACHID", value=value, status=dict(kind="decoded_explicit"),
                                storage_type_code=3, hash=0x03bf50d7, storage=dict(storage_words=1))]))
            test.write(p / "map.json", dict(entries=keys, sesno=n, refno="24383/101743"))
            test.write(p / "check.json", dict(errors=[], databases=[
                dict(refno="24383/101743", sesno=n, entries=count, coverage=spatial)]))
            if n in (245, 247, 248):
                test.write(p / "elbow-map.json", dict(refno="24383/101744", sesno=n, entries=[]))
            if n == 246:
                head, tail = [10000, 9341.29, -4004.8], [10800, 11541.29, -4004.8]
                p1, p2 = [10705, 9341.29, -4004.8], [10800, 9436.29, -4004.8]
                test.write(p / "elbow-geometry.json", dict(
                    refno="24383/101744", sesno=246, noun="ELBO", role="member", rules="confirmed",
                    p_points=[dict(number=1, bore_mm=65, position_mm=p1, direction=[-1, 0, 0]),
                              dict(number=2, bore_mm=65, position_mm=p2, direction=[0, 1, 0])]))
                test.write(p / "branch-geometry.json", dict(
                    refno="24383/101743", sesno=246, noun="BRAN", role="owner", rules="confirmed",
                    needs_unconfirmed=None, segments=[
                        dict(entry="head", refno="24383/101743", holds=True, ends_mm=[p1, head]),
                        dict(entry="tube", refno="24383/101744", holds=True, ends_mm=[tail, p2])]))
                test.write(p / "elbow-map.json", dict(
                    refno="24383/101744", sesno=246, entries=[
                        [1399959587, 24383, 101744, 0, 107050, 93048, 4294926883, 108365, 94363, 4294927613, 2],
                        [1399959587, 24383, 101744, 1, 107635, 94363, 4294926883, 108365, 115413, 4294927613, 2]]))
            if side == "writer" and 244 <= n < 248:
                args = dict(project="AMS", mdb="/ALL", primary_dbno=7999, error=None,
                            ops=WRITER[n]["output"])
                test.write(p / "ops.json", dict(ops=WRITER[n]["input"]))
                test.write(p / "preview.json", dict(**args, dry_run=True, commit=None))
                test.write(p / "commit.json", dict(**args, dry_run=False, commit=dict(
                    written=dict(sesno=n), previous=dict(sesno=n-1))))
        for step in ([244, 245, 246, 247, 248, "export"] if side == "native" else [248, "export"]):
            p = root / side / str(step)
            p.mkdir(exist_ok=True)
            mark = f"{sample} {side} {step}"
            note = "" if step == 246 else "C540 THIS BRANCH HAS NO COMPONENTS\n"
            header, done = "", "CREATE-DONE"
            if step == "export":
                header = "BRAN-BEGIN\nAttributes\nDescription V2-REOPENED\n" + "Field\n"*106 + "Members unset\n"
                done = "PIPE-EXPORTED"
                (p / "pipe.rvm").write_bytes(tube())
            (p / "attributes.log").write_text(
                f"{header}X5-CE-BEGIN {mark}\nBRANCH /E3DIO-X5-V2-BRAN\n"
                f"A 10 HEAD REFERENCE NOT SET\nB 10 TAIL REFERENCE NOT SET\n{note}END\nX5-CE-END {mark}\n{done}\n",
                encoding="utf-8-sig")
            pid = 5000 + (start == "variant") * 100 + (side == "writer") * 20 + (step == "export")
            (p / "tty.pid").write_text(str(pid), encoding="ascii")
            test.runtime(p / "runtime.jsonl", "run.mac", pid, pins[1]["Hash"], pins[2]["Hash"])
    for n in range(244, 249):
        diff = dict(comparison, session_a=n, session_b=n, session_page_a=n*10, session_page_b=n*10)
        for letter, side in zip("ab", ("native", "writer")):
            diff["input_" + letter] = f"E:/{folder.name}/{sample}/{side}/AvevaMarineSample/ams000/ams7999_0001"
        diff["content"]["record"]["compared"] = 1
        test.write(root / f"diff-{n}.json", diff)
    return root


def creation_batch(case, folder, batch, comparison, *, independent=False, label=None):
    batch.mkdir(parents=True)
    pins = load(folder / "preflight/inputs.json")
    write, sha = case.write, case.digest
    root = Path(__file__).resolve().parents[1] / "e3d"
    spec = root / "parity_cases/project/x5-v2"
    meta = [pins[i] for i in (7, 8, 9, 0, 1, 2, 3, 5, 4)]
    meta.extend(dict(Path=str(p), Hash=sha(p)) for p in
                     (spec / "project.json", spec / "e3d.pml", spec / "dbs.txt",
                      root / "parity_exempt.tsv"))
    write(batch / "inputs.json", dict(
        evidence_version=2, repeat=20, base=242, extraction_session=243, version="3.1.9.0",
        independent_roots=independent,
        install=load(folder / "preflight/preflight.json")["install"],
        preflight={p.name: sha(p) for p in (folder / "preflight").iterdir()},
        files=[x["Path"] for x in meta], sha256=[x["Hash"].upper() for x in meta]))
    locations = {}
    for n in range(1, 21):
        token = f"{n+5000+1000*(folder.name == 'secondary'):032x}"
        relative = "x5-v2" if n == 1 or independent else f"x5-v2\\run-{n:032x}"
        group = batch / f"round-{n}" if independent else batch
        path = group / "live" / Path(*relative.split("\\"))
        origin = f"D:\\{label}\\round-{n}\\live" if independent else r"D:\sample\live"
        paths = [origin + "\\" + side + r"\AvevaMarineSample\ams000\ams7999_0001"
                      for side in ("e3d", "io")]
        path.mkdir(parents=True)
        locations[n] = path
        compare = deepcopy(comparison)
        compare["session_a"] = compare["session_b"] = 243
        compare.update(input_a=paths[0], input_b=paths[1])
        compare["content"]["record"]["compared"] = 2
        write(path / "diff_ams7999_0001.json", compare)
        write(batch / f"round-{n}.json", dict(
            round=n, directory=relative, exit=0, inputs_sha256=sha(batch / "inputs.json").upper()))
        write(path / "project.report.json", dict(
            dry_run=False, primary_path=paths[1], primary_dbno=7999, project="AMS", mdb="/ALL",
            ops_file=origin + "\\" + relative + "\\project.ops.json",
            commit=dict(previous=dict(sesno=242), written=dict(sesno=243)),
            ops=[dict(op="insert", owner="24383/66458", refno="24383/101743", noun="BRAN")]))
        write(path / "project.ops.json", load(spec / "project.json")["ops"])
        log = (origin + "\\" + relative + "\\e3d.log").replace("\\", "/")
        commands = ["ONERROR CONTINUE", f'ALPHA LOG "{log}" OVER', f"$P PARITY-BEGIN {token}"]
        for i, line in enumerate((spec / "e3d.pml").read_text(encoding="utf-8-sig").splitlines(), 1):
            if line.strip() and not line.lstrip().startswith("--"):
                commands.extend([line, "handle any", f"  $P PML-ERR line {i} $!!error.text", "endhandle"])
        commands.extend(["SAVEWORK", "handle any", "  $P PML-ERR savework $!!error.text", "endhandle",
                         f"$P PARITY-END {token}", "ALPHA LOG END", "FINISH"])
        (path / "e3d.mac").write_text("\n".join(commands) + "\n", encoding="ascii")
        (path / "e3d.log").write_text(f"PARITY-BEGIN {token}\nBRANCH /E3DIO-X5-V2-BRAN\nPARITY-END {token}\n")
        case.runtime(path / "runtime.jsonl", "e3d.mac", 7100+n, pins[1]["Hash"], pins[2]["Hash"])
        (path / f"runner-{token}.pid").write_text(str(7100+n), encoding="ascii")
        fields = dict(NAME="/E3DIO-X5-V2-BRAN", HPOS=[10000,9341.29,-4004.8], TPOS=[12000,9341.29,-4004.8],
                      HDIR=[1,0,0], TDIR=[-1,0,0], HBOR=65, TBOR=65, LHEA=True, LTAI=True)
        for name, first, second in (("HSTU",13245,838807), ("HREF",0,0), ("TREF",0,0)):
            fields[name] = dict(display=f"{first}/{second}", word0=first, word1=second)
        fields["TCON"] = fields["HCON"] = dict(text="FBD",raw=534417)
        attrs = [dict(name=name, value=value, status=dict(kind="decoded")) for name,value in fields.items()]
        attrs.append(dict(name="CACHID", value=1, hash=0x03bf50d7, storage_type_code=3,
                          storage=dict(storage_words=1), status=dict(kind="decoded_explicit")))
        for side in ("e3d", "io"):
            write(path / f"{side}-v2-branch.json", dict(
                selected_session_number=243, refno=dict(display="24383/101743", word0=24383, word1=101743),
                noun_name="BRAN", noun_hash=808220, format_word_10=537788416, attributes=attrs))
    return locations


def creation_links(folder, locations):
    digest = pin(folder / "x5/create")
    result = {}
    for n, path in locations.items():
        names = {"comparison": path / "diff_ams7999_0001.json", "runtime_log": path / "runtime.jsonl",
                 "pid_file": next(path.glob("runner-*.pid"))}
        result[n] = dict(x5_create_sha256=digest, **{
            name: {"file": p.relative_to(folder).as_posix(), "sha256": hashlib.sha256(p.read_bytes()).hexdigest()}
            for name, p in names.items()})
    return result
