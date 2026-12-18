"""Check every transition from the paired X5 V2 cache experiment."""

import argparse
import hashlib
import json
import math
import re
import struct
from pathlib import Path

from compare_demo_pipe import primitive, require

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("root", type=Path)
base = parser.parse_args().root
output = []
for group in ["first-1", "first-0"]:
    root = base / group
    pair = []
    for relative in ["export/attributes.log", "export/pipe.rvm"] + [
        f"{j}/{n}.json" for j in range(243, 249) for n in ["record", "map", "check", "BRAN"]
    ]:
        require(not (root / "native" / relative).samefile(root / "writer" / relative), "shared edit input")
    for side in ["native", "writer"]:
        folder = root / side / "export"
        a = (folder / "attributes.log").read_bytes().splitlines()
        require(
            a[0] == b"\xef\xbb\xbfBRAN-BEGIN"
            and a[-1] == b"PIPE-EXPORTED"
            and b"Description V2-REOPENED" in a,
            "Invalid paired edit evidence",
        )
        n = a.index(b"Members unset") - a.index(b"Attributes") - 1
        require(n == 107, "Invalid paired edit evidence")
        att = b"\n".join(a[: a.index(b"Members unset") + 1])
        b = (folder / "pipe.rvm").read_bytes()
        require(len(b) == 1760, "incorrect RVM length")
        i = 0
        tags = []
        names = []
        norm = b
        while i + 28 <= len(b):
            tag = bytes(struct.unpack_from(">4I", b, i)).decode("ascii")
            tags.append(tag)
            end, _, ver = struct.unpack_from(">3I", b, i + 16)
            require(end > i and end <= len(b), "Invalid paired edit evidence")
            body = b[i + 28 : end]
            if tag == "HEAD":
                pos = 0
                for f in range(5):
                    m = 4 * struct.unpack_from(">I", body, pos)[0]
                    pos += 4
                    if f == 2:
                        stamp = body[pos : pos + m]
                        require(
                            re.fullmatch(rb"[A-Za-z]{3} [A-Za-z]{3} [ 0-9]\d \d\d:\d\d:\d\d \d{4}", stamp),
                            "Invalid paired edit evidence",
                        )
                        k = i + 28 + pos
                        norm = b[:k] + bytes(m) + b[k + m :]
                    pos += m
                require(pos == len(body), "Invalid paired edit evidence")
            elif tag == "CNTB":
                m = 4 * struct.unpack_from(">I", body)[0]
                names.append(body[4 : 4 + m].rstrip(b"\0").decode())
            elif tag == "PRIM":
                prim = primitive(body, None)

                require(prim.kind == 8 and prim.radii == (36.5,), "Invalid paired edit evidence")
                u = struct.unpack_from(">20f", body, 4)
                require(u[-1] == 3000, "Invalid paired edit evidence")
                ends = sorted([[1000 * (u[j + 9] + z * u[j + 6]) for j in range(3)] for z in [-1500, 1500]])
                require(
                    all(math.dist(p, [e, 9341.29, -4004.8]) < 0.01 for p, e in zip(ends, [10000, 13000])),
                    "Invalid paired edit evidence",
                )
            if tag == "END:":
                require(not any(b[end:]), "Invalid paired edit evidence")
                break
            i = end
        require(
            tags == ["HEAD", "MODL"] + ["CNTB"] * 5 + ["PRIM"] + ["CNTE"] * 5 + ["COLR", "END:"],
            "Invalid paired edit evidence",
        )
        require(
            names[-2:] == ["/E3DIO-X5-V2-BRAN", "TUBE 1 of BRANCH /E3DIO-X5-V2-BRAN"],
            "Invalid paired edit evidence",
        )
        cache = []
        for j in range(243, 249):
            path = root / side / str(j)
            row = json.loads((path / "record.json").read_text(encoding="utf-8-sig"))
            require(
                row["side"] == side
                and row["session"] == j
                and row["initial"] == group
                and row["explicit"] == "decoded_explicit",
                f"Invalid {group}/{side}/{j}",
            )
            branch = json.loads((path / "BRAN.json").read_text(encoding="utf-8-sig"))
            attributes = {d["name"]: d["value"] for d in branch["attributes"]}
            require(
                branch["refno"]["display"] == "24383/101743"
                and attributes["NAME"] == "/E3DIO-X5-V2-BRAN"
                and row["cache"] == attributes["CACHID"],
                "Wrong branch or cache value",
            )
            require(
                row["keys"] == json.loads((path / "map.json").read_text(encoding="utf-8-sig"))["entries"],
                "Inconsistent spatial keys",
            )
            if j > 243:
                require(
                    row["description"] == ("V2-REOPENED" if j == 248 else "V2-EQUAL-INPUT"), "Description"
                )
                diff = json.loads((root / f"diff-{j}.json").read_text(encoding="utf-8-sig"))
                require(diff["session_a"] == diff["session_b"] == j, "Wrong edit diff")
            check = json.loads((path / "check.json").read_text(encoding="utf-8-sig"))
            (db,) = check["databases"]
            require(
                check["errors"] == []
                and db["sesno"] == j
                and db["refno"] == "24383/101743"
                and db["coverage"] == row["spatial"]
                and db["coverage"]["agree"] == db["coverage"]["total"]
                and db["entries"] == row["entries"]
                and row["entries"] == (2 if j == 246 else 1),
                "Edit SPAMAP mismatch",
            )
            if j > 243 and side == "writer" and j < 248:
                before, after = [
                    json.loads((path / (n + ".json")).read_text(encoding="utf-8-sig"))
                    for n in ("preview", "commit")
                ]
                require(
                    before["dry_run"] is True
                    and before["commit"] is None
                    and after["dry_run"] is False
                    and after["commit"]["written"]["sesno"] == j
                    and after["commit"]["previous"]["sesno"] == j - 1,
                    "Missing preview or commit",
                )
            cache.append(row["cache"])
        require(
            (cache[0] == 1) == (group == "first-0")
            and cache[0] == cache[1]
            and cache[3] == cache[2] + 1
            and cache[4] == cache[5] == cache[3] + 1,
            "Invalid cache transitions",
        )
        pair.append((att, norm, cache))
    require(pair[0][:2] == pair[1][:2], "Invalid paired edit evidence")
    out = dict(
        sample=group,
        att_rows=n,
        att_sha256=hashlib.sha256(att).hexdigest(),
        normalized_rvm_sha256=hashlib.sha256(norm).hexdigest(),
        rvm_bytes=len(norm),
        endpoints=ends,
        native_cache=pair[0][2],
        writer_cache=pair[1][2],
    )
    output.append(out)
require(
    len(output) == 2 and all(output[0][k] == output[1][k] for k in ("att_sha256", "normalized_rvm_sha256")),
    "Missing or contradictory edit controls",
)
print(json.dumps(output, indent=2))
