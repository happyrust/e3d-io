# -*- coding: utf-8 -*-
"""Decompile the response-status helper and the caller's result handler."""
import json

import ida_funcs
import ida_hexrays
import idaapi

TARGETS = [0x5B84530, 0x5B6E980]


def pseudo(ea):
    f = ida_funcs.get_func(ea)
    if not f:
        return None
    try:
        return str(ida_hexrays.decompile(f.start_ea))
    except Exception as exc:  # noqa: BLE001
        return f"<decompile failed: {exc}>"


print(json.dumps({hex(ea): {"name": idaapi.get_func_name(ea), "pseudo": pseudo(ea)} for ea in TARGETS}, indent=1))
