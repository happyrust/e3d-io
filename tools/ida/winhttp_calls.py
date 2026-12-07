# -*- coding: utf-8 -*-
"""Report the WinHTTP imports in the loaded IDB and every caller of them.

Run through tools/ida/ib.ps1:
  exec -f tools/ida/winhttp_calls.py --json
"""
import json

import idaapi
import idautils

hits = []
count = idaapi.get_import_module_qty()
for index in range(count):
    module = idaapi.get_import_module_name(index) or ""

    def collect(ea, name, ordinal, module=module):
        if module.lower().startswith("winhttp"):
            hits.append((ea, name or f"ord{ordinal}"))
        return True

    idaapi.enum_import_names(index, collect)

out = []
for ea, name in hits:
    callers = []
    for xref in idautils.XrefsTo(ea, 0):
        func = idaapi.get_func(xref.frm)
        callers.append(
            {
                "from": hex(xref.frm),
                "type": xref.type,
                "func": hex(func.start_ea) if func else None,
                "func_name": idaapi.get_func_name(func.start_ea) if func else None,
            }
        )
    out.append({"import": name, "iat": hex(ea), "xrefs": callers})

print(json.dumps(out, indent=1))
