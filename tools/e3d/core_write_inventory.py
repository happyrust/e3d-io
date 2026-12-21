"""Pinned read-only audit for the audited core.dll dispatch subset.

The list is intentionally a set of concrete names, not a coverage estimate.
The source of each row is the paired native routine name table, not the
availability of the C name as a PE export.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import struct
import sys

CORE = "a6cf7129eace0d277ed877804109cd60322bdd7d0c62bb39ec94a05e97953c4f"
TABLE_RVA = 0x6003900 - 0x5170000
GROUPS = (
    ("Open and save", "write/project.rs", "write_stage6_merge", (137, 197, 253, 417, 543, 603)),
    ("Elements", "write/transaction.rs", "write_stage6_transaction", (31, 35, 117, 179, 263, 597)),
    ("Reference assignment", "write/integrity.rs", "write_integrity", (139, 141, 161, 163, 631, 643)),
    ("Values", "write/attr.rs", "write_stage6_set_by_name", (143,145,147,149,151,153,155,157,159,571,639)),
    ("Bucket and claims", "write/bucket.rs", "write_stage10_bucket", (215,217,219,273,281,305,351,357,359,381)),
    ("Partial work and history", "write/merge/mod.rs", "write_stage3_merge", (125,171,199,203,209,211,213,245,277,459,465,467)),
    ("Extract", "write/merge/record_merge.rs", "write_stage3_merge", (41,295,297,343,349,391,393,395,397,407,545,567)),
    ("File and pages", "write/pages.rs", "write_stage1_empty_session", (27,33,289,291,331,333,405)),
)
ORACLES = {33: ("DDBNEW", "db_create_master_db"), 137: ("DOPENW", "db_open_write_db"),
           141: ("DPUTFA", "db_put_ref_array"), 163: ("DPUTXA", "db_put_ref_array_no_check"),
           197: ("DSVWRK", "db_save_work"),459: ("DPSWRK","db_partial_save_work")}


def inventory(path):
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != CORE:
        raise ValueError("unrecognized core.dll build, cannot reuse dispatch offsets")
    def u32(off):
        return struct.unpack_from("<I",raw,off)[0]
    base = u32(60)
    if raw[base:base+4] != b"PE\0\0" or struct.unpack_from("<H",raw,base+4)[0] != 0x14c:
        raise ValueError("expected x86 PE")
    opt = base+24
    image = u32(opt+28)
    first = opt + struct.unpack_from("<H",raw,base+20)[0]
    sections = [struct.unpack_from("<IIII",raw,first+i*40+8)
                for i in range(struct.unpack_from("<H",raw,base+6)[0])]
    def offset(rva):
        for _,start,n,ptr in sections:
            if start<=rva<start+n:
                return ptr+rva-start
        raise ValueError("missing section")
    def name(index):
        ptr = offset(u32(offset(TABLE_RVA+4*index))-image)
        return raw[ptr:raw.index(b"\0",ptr,ptr+160)].decode("ascii")
    rows = []
    for group,source,test,indices in GROUPS:
        for i in indices:
            pair = name(i),name(i+1)
            if i in ORACLES and ORACLES[i]!=pair:
                raise ValueError(f"inconsistent pair {i}")
            rows.append(dict(index=i,fortran=pair[0],routine=pair[1],area=group,
                             related_source="src/"+source,related_test="tests/"+test+".rs",
                             acceptance="NOT_RUN"))
    return {"core_sha256":CORE,"dispatch_table_rva":hex(TABLE_RVA),"rows":rows}


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dll",type=Path)
    try:
        print(json.dumps(inventory(parser.parse_args().dll),indent=2))
    except (OSError, ValueError, struct.error) as exc:
        print("BLOCKED",exc,file=sys.stderr)
        sys.exit(2)
