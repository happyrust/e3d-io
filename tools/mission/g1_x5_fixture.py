"""Synthetic X5 continuation files for testing offline verification only."""
import hashlib
import json
import struct

from write_evidence import document_hash, load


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
    for side in ("native", "writer"):
        for n in range(243, 249):
            p = root / side / str(n)
            p.mkdir(parents=True)
            test.write(p / "session.json", dict(
                sesno=n, page=n*10, previous_page=n*10-10, end_page=n*10+1, tail=dict(base_sesno=n-1, reason=0)))
            desc = "V2-REOPENED" if n == 248 else "V2-EQUAL-INPUT"
            value = cache + (n >= 246) + (n >= 247)
            count = 2 if n == 246 else 1
            spatial = dict(agree=count, total=count)
            test.write(p / "record.json", dict(side=side, session=n, initial=sample, explicit="decoded_explicit",
                       description=desc, cache=value, keys=[0], entries=count, spatial=spatial))
            test.write(p / "BRAN.json", dict(noun_name="BRAN", selected_session_number=n,
                       refno=dict(display="24383/101743"), attributes=[
                           dict(name="NAME", value="/E3DIO-X5-V2-BRAN"), dict(name="DESC", value=desc),
                           dict(name="TPOS", value=[12000 if n < 245 else 13000, 9341.29, -4004.8]),
                           dict(name="CACHID", value=value, status=dict(kind="decoded_explicit"),
                                storage_type_code=3, hash=0x03bf50d7, storage=dict(storage_words=1))]))
            test.write(p / "map.json", dict(entries=[0]))
            test.write(p / "check.json", dict(errors=[], databases=[
                dict(refno="24383/101743", sesno=n, entries=count, coverage=spatial)]))
            if side == "writer" and 244 <= n < 248:
                test.write(p / "ops.json", dict(ops=[dict(attrs=dict(DELDSG="FALS"))]))
                test.write(p / "preview.json", dict(dry_run=True, commit=None))
                test.write(p / "commit.json", dict(dry_run=False, commit=dict(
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
