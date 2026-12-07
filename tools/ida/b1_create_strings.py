# B1 create probe (docs/evidence/2026-12-06-core-dll-db-create.md): where core.dll
# keeps the text a database creation writes, and which functions read it.
# exec -f tools/ida/b1_create_strings.py -c "_result_ = b1_strings(['Create Initial elements'])"
import ida_bytes
import ida_funcs
import ida_name
import ida_segment
import idautils
import idc


def _find_all(needle):
    data = needle.encode('ascii')
    hits = []
    for seg_ea in idautils.Segments():
        seg = ida_segment.getseg(seg_ea)
        ea = seg.start_ea
        while True:
            ea = ida_bytes.find_bytes(data, ea, None, seg.end_ea)
            if ea == idc.BADADDR or ea >= seg.end_ea:
                break
            hits.append(ea)
            ea += 1
    return hits


def _refs(ea):
    out = []
    for x in idautils.XrefsTo(ea, 0):
        f = ida_funcs.get_func(x.frm)
        out.append({
            'from': hex(x.frm),
            'func': hex(f.start_ea) if f else None,
            'func_name': ida_name.get_name(f.start_ea) if f else None,
        })
        if len(out) >= 200:
            break
    return out


def b1_strings(needles):
    result = {}
    for needle in needles:
        rows = []
        for ea in _find_all(needle):
            rows.append({'ea': hex(ea), 'name': ida_name.get_name(ea), 'refs': _refs(ea)})
        result[needle] = rows
    return result
