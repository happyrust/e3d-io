# -*- coding: utf-8 -*-
"""Decompile the swupdate request function, its wrapper, and the wrapper's callers."""
import json

import ida_funcs
import ida_hexrays
import idaapi
import idautils

ROOTS = [0x5B83FB0, 0x5B849F0, 0x5B6DF7E]


def pseudo(ea):
    f = ida_funcs.get_func(ea)
    if not f:
        return None
    try:
        return str(ida_hexrays.decompile(f.start_ea))
    except Exception as exc:  # noqa: BLE001
        return f"<decompile failed: {exc}>"


out = []
seen = set()
for root in ROOTS:
    f = ida_funcs.get_func(root)
    if not f:
        out.append({"ea": hex(root), "error": "no function"})
        continue
    callers = []
    for xref in idautils.XrefsTo(f.start_ea, 0):
        cf = ida_funcs.get_func(xref.frm)
        if not cf:
            continue
        callers.append(
            {
                "from": hex(xref.frm),
                "type": xref.type,
                "func": hex(cf.start_ea),
                "name": idaapi.get_func_name(cf.start_ea),
                "pseudo": pseudo(cf.start_ea) if cf.start_ea not in seen else None,
            }
        )
        seen.add(cf.start_ea)
    out.append(
        {
            "ea": hex(root),
            "name": idaapi.get_func_name(f.start_ea),
            "pseudo": pseudo(root),
            "callers": callers,
        }
    )
print(json.dumps(out, indent=1))
