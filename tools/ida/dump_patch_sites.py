# -*- coding: utf-8 -*-
"""Dump entry bytes and epilogues of the two candidate patch sites."""
import json

import idc
import ida_funcs
import idautils

TARGETS = [0x5B849F0, 0x5B83FB0]


def lines(start, end):
    out = []
    for item in idautils.FuncItems(start):
        if item >= end:
            break
        out.append(f"{item:x}: {idc.generate_disasm_line(item, 0)}")
    return out


out = {}
for ea in TARGETS:
    f = ida_funcs.get_func(ea)
    head = []
    cur = f.start_ea
    for _ in range(12):
        head.append(f"{cur:x}: {idc.generate_disasm_line(cur, 0)}")
        cur = idc.next_head(cur)
    tail = []
    # last 12 instructions of the function
    items = list(idautils.FuncItems(f.start_ea))
    for item in items[-14:]:
        tail.append(f"{item:x}: {idc.generate_disasm_line(item, 0)}")
    out[hex(ea)] = {
        "name": idc.get_func_name(ea),
        "start": hex(f.start_ea),
        "end": hex(f.end_ea),
        "head": head,
        "tail": tail,
    }
print(json.dumps(out, indent=1))
