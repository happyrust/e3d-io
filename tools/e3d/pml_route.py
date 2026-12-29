"""Field-by-field readback for the AMS DN65 equipment pipe and its nozzle edits."""

import math
import re

from compare_equipment import BRANCH, OWNERS, PIPE, TARGETS, nozzle_names, route_data
from pml_session import verify_stamp
from write_evidence import require

# Frozen from the AMS /ALL SYS declaration, independently of the returned text.
# DBNO, FINO and project are checked before a full-MDB query.
AMS_SYS = "039d32edbad691f366999c55ab65050d1919d0dcc4676b507fc1f0480c14bd89"
AMS_ROUTE = {"8000": "MASTER/DESIN", "7997": "MASTER/HVAC"}


def check_binding(rows):
    for db, name in AMS_ROUTE.items():
        matches = [v for v in rows if v["dbno"] == int(db)]
        require(len(matches) == 1, f"missing or duplicate AMS route database {db}")
        row = matches[0]
        require(
            row["project"] == "AMS" and row["file_number"] == int(db) and row["styp"] == 1
            and row["name"] == "*" + name,
            f"unexpected AMS route binding {db}",
        )


ZONE = "24384/47"
SPEC = "13245/838763"
TUBE = "13245/838807"
ELBOW = "13245/838941"
PIPE_ID, BRANCH_ID, *BENDS = [f"24384/{i}" for i in range(26731, 26737)]
TUBE_NAME = "/UAC1/CPP00124:P,65"
ELBOW_NAME = "/UAC1/CPE00508:EL,65,65"
EDITS = ("tail", "head", "tail-offset", "head-offset")
ORDER = ("create", *(case for edit in EDITS for case in (edit, edit + "-return")))
CASES = ("create", *EDITS, *(end + "-return" for end in EDITS))
# P1, P2 in catalogue order, then both connected nozzles.
DIRECTIONS = ("S 34 E", "U", "S", "D", "N", "D", "W 3.6 S", "U", "N 34 W", "E 3.6 N")
INDEXES = (1, 2, 4, 3, 5, 6, 8, 7, 0, 9)
EPS_MM = 0.000003
EPS_DIR = 1e-8


def scenario(case):
    """Return final layout, selectors in query order, and the required edit."""
    require(case in CASES, "unknown route")
    if case == "create":
        return None, TARGETS, nozzle_names(None), None
    change = case.removesuffix("-return")
    end = change.split("-")[0]
    index = 0 if end == "head" else 1
    targets, _, _ = route_data(change)
    labels = nozzle_names(change)
    old, new = TARGETS[index], targets[index]
    if case.endswith("-return"):
        labels = [*nozzle_names(None), labels[index]]
        targets = (*TARGETS, new)
        old, new = new, old
        change = None
    return change, targets, labels, dict(kind="reconnect_nozzle", end=end, expected_old=old, new=new)


def direction(label):
    axes = {"N": (0, 1, 0), "S": (0, -1, 0), "E": (1, 0, 0), "W": (-1, 0, 0), "U": (0, 0, 1), "D": (0, 0, -1)}
    if label in axes:
        return list(axes[label])
    a, degrees, b = label.split()
    require(
        a in axes
        and b in axes
        and a in "NSEW"
        and b in "NSEW"
        and ((a in "NS") != (b in "NS"))
        and re.fullmatch(r"[0-9]+(?:[.][0-9]+)?", degrees)
        and 0 < float(degrees) < 90,
        f"invalid direction: {label}",
    )
    angle = math.radians(float(degrees))
    return [x * math.cos(angle) + y * math.sin(angle) for x, y in zip(axes[a], axes[b])]


def equal(a, b, field):
    if isinstance(a, list) and len(a) == 3 and all(type(x) in (int, float) for x in a):
        return (
            type(b) is list
            and len(b) == 3
            and all(type(v) in (int, float) and math.isfinite(v) for v in b)
            and math.dist(a, b) <= (EPS_DIR if field.endswith("DIR") or field == "ORI" else EPS_MM)
        )
    if type(a) in (float, int):
        return type(b) in (float, int) and math.isfinite(b) and a == b
    return type(a) is type(b) and a == b


def compare(expected, observed):
    require(expected.keys() == observed.keys(), "different object set")
    results = []
    for ref, fields in expected.items():
        for key, wanted in fields.items():
            actual = observed[ref]
            require(key in actual, f"missing {ref}.{key}")
            results.append(
                dict(
                    refno=ref,
                    field=key,
                    expected=wanted,
                    actual=actual[key],
                    matched=equal(wanted, actual[key], key),
                )
            )
    return results


def route(case, spec):
    """The fixed route is independent of the commit report and disk capture."""
    change, targets, _, _ = scenario(case)
    _, points, _ = route_data(change)
    src = spec["branch"]
    require(
        spec["kind"] == "create_pipe"
        and spec["name"] == PIPE
        and src["name"] == BRANCH
        and len(src["members"]) == 4
        and spec["pspe"] == "/UAC1"
        and all(
            src[k] == dict(mode="connect_to", target=target, ppoint=1, write_peer_cref=True)
            for k, target in zip(("head", "tail"), TARGETS, strict=True)
        )
        and all(
            member["spec_query"] == {"type": "ELBO", "bore": 65, "answers": {"STYP": "ELA"}}
            for member in src["members"]
        ),
        "wrong equipment fixture",
    )
    plain = {
        PIPE_ID: dict(TYPE="PIPE", NAME=PIPE, OWNER=ZONE, PSPE=SPEC, MEMBERS=[BRANCH_ID]),
        BRANCH_ID: dict(
            TYPE="BRAN",
            NAME=BRANCH,
            OWNER=PIPE_ID,
            PSPE=SPEC,
            MEMBERS=BENDS,
            HREF=targets[0],
            TREF=targets[1],
            HPOS=list(points[0]),
            TPOS=list(points[-1]),
            HDIR=direction(DIRECTIONS[8]),
            TDIR=direction(DIRECTIONS[9]),
            HBOR=65,
            TBOR=65,
            HCON="FBD",
            TCON="FBD",
            HSTU=TUBE,
        ),
    }
    for index, (ref, member) in enumerate(zip(BENDS, src["members"], strict=True)):
        pos = member["pos"].copy()
        if change and change.startswith("head") and index == 0:
            pos[2] = points[0][2]
        if change and change.startswith("tail") and index == 3:
            pos[2] = points[-1][2]
        if change == "head-offset" and index in (0, 1):
            pos[1] = points[2][1]
        if change == "tail-offset" and index in (2, 3):
            pos[1] = points[7][1]
        plain[ref] = dict(
            TYPE=member["noun"],
            NAME=member["name"],
            OWNER=BRANCH_ID,
            POS=pos,
            ORI=member["ori"],
            ARRI=member["arrive"],
            LEAV=member["leave"],
            SPRE=ELBOW,
            LSTU=TUBE,
            CREF=None,
        )
    for i, ref in enumerate(targets):
        side = 0 if ref.startswith("24381/577") else 1
        plain[ref] = dict(
            TYPE="NOZZ", OWNER=("24381/57707", "24381/57798")[side], CREF=BRANCH_ID if i < 2 else None
        )
    for i, point in enumerate(INDEXES):
        ref = BENDS[i // 2] if i < 8 else targets[i - 8]
        number = i % 2 + 1 if i < 8 else 1
        plain[ref][f"P{number}_POS"] = list(points[point])
        plain[ref][f"P{number}_DIR"] = direction(DIRECTIONS[i])
        plain[ref][f"P{number}_BORE"] = 65
        plain[ref][f"P{number}_CON"] = "BWD" if i < 8 else "FBD"
    return plain


def names(case):
    targets = scenario(case)[1]
    return [PIPE, BRANCH, *(BRANCH + f"/E{i}" for i in range(1, 5)), *("=" + v for v in targets)]


def macro(case, token):
    """Only known fixture selectors. Never insert text from a receipt into PML."""
    require(re.fullmatch("[a-f0-9]{32}", token), "invalid invocation token")
    targets = scenario(case)[1]
    lines = [
        'ALPHA LOG "@DIR@/attributes.log" OVER',
        "PREC 6 DP",
        f"$P E3DIO-READ-BEGIN {token}",
        "Q PROJ",
        "Q MDB",
    ]
    # Both files must be current. A route can look identical after a round trip.
    for dbno, selector in (("8000", BRANCH), ("7997", "=" + targets[0])):
        lines.extend(["$P DATABASE " + dbno, selector, "Q REFNO", "Q DBNAME", "Q SESSION"])
    for i, name in enumerate(names(case)):
        lines.extend(["$P ELEMENT " + name, name, "Q REFNO", "Q OWNER", "Q ATT"])
        if i < 2:
            lines.append("Q MEM")
        elif i < 8:
            for number in [1, 2] if i < 6 else [1]:
                for key in ("POS WRT /*", "DIR WRT /*", "BORE", "CONN"):
                    lines.append(f"Q P{number} {key}")
    lines.append("$P CHECK-BEGIN")
    for name in (BRANCH, *("=" + v for v in targets)):
        lines.extend([name, "CHECK CE"])
    lines.extend([f"$P E3DIO-READ-END {token}", "ALPHA LOG END", "FINISH"])
    return "\n".join(lines) + "\n"


def xyz(text):
    m = re.fullmatch(
        r"([EW]) ([0-9]+(?:[.][0-9]+)?)mm ([NS]) ([0-9]+(?:[.][0-9]+)?)mm ([UD]) ([0-9]+(?:[.][0-9]+)?)mm", text
    )
    require(m, f"invalid position: {text}")
    return [number_mm(m[i + 1] + "mm") * (-1 if m[i] in "WSD" else 1) for i in (1, 3, 5)]


def number_mm(text):
    require(re.fullmatch(r"[0-9]+(?:[.][0-9]+)?mm", text), "expected millimetres")
    result = float(text[:-2])
    require(math.isfinite(result), "non-finite length")
    return result


def orientation(label):
    # Equipment fixture uses only +/-90 deg X, zero Y and a rotation about Z.
    m = re.fullmatch(r"Y is ([UD]) and Z is (.+)", label)
    require(m, f"invalid elbow orientation: {label}")
    x, y, z = direction(m[2])
    require(z == 0, "elbow Z must be horizontal")
    sign = 1 if m[1] == "U" else -1
    return [sign * 90, 0, math.degrees(math.atan2(sign * x, -sign * y))]


def read_sessions(lines, targets, labels, sessions, details, *, mdb="/ALL"):
    require(
        len(lines) >= 6
        and lines[0] == "Number ProjAMS"
        and lines[1].startswith("Name ")
        and mdb in ("/ALL", "/E3DIO")
        and lines[4:6] == ["ID ProjAMS", "MDB: " + mdb]
        and lines[2].startswith("Description ")
        and lines[3].startswith("Message "),
        "wrong AMS or MDB",
    )
    starts = [i for i, line in enumerate(lines) if line.startswith("DATABASE ")]
    require(
        [lines[i] for i in starts] == ["DATABASE 8000", "DATABASE 7997"] and starts[0] == 6,
        "missing or duplicate database query",
    )
    for i, (db, title, ref) in enumerate(
        (("8000", "BRANCH " + BRANCH, BRANCH_ID), ("7997", labels[0], targets[0]))
    ):
        block = lines[starts[i] + 1 : starts[i + 1] if i == 0 else None]
        require(block[:2] == [title, "Ref =" + ref], f"wrong session target for {db}")
        require(
            len(block) == 8
            and block[2] == f"Dbname {AMS_ROUTE[db]}"
            and block[3] == f"Db {AMS_ROUTE[db]}, number {db}"
            and not block[4].strip()
            and block[5] == f"Last saved session number {sessions[db]}"
            and block[6] == f"Session {sessions[db]}:"
            and block[7].strip().startswith("Date:"),
            f"stale or missing session for {db}",
        )
        verify_stamp(block[7], details[db], db)


def parse_log(raw, case, token, sessions, details, *, mdb="/ALL"):
    """Take identity, values and order from TTY, never from the writer's response."""
    require(re.fullmatch("[a-f0-9]{32}", token), "invalid invocation token")
    lines = raw.decode("utf-8-sig").splitlines()
    require(
        lines
        and lines[0] == f"E3DIO-READ-BEGIN {token}"
        and lines[-1] == f"E3DIO-READ-END {token}"
        and sum(x.startswith("E3DIO-READ-") for x in lines) == 2
        and lines.count("CHECK-BEGIN") == 1,
        "wrong or incomplete invocation",
    )
    require(not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", x, re.I) for x in lines), "PML error")
    _, targets, nozzles, _ = scenario(case)
    check = lines.index("CHECK-BEGIN")
    starts = [i for i, line in enumerate(lines) if line.startswith("ELEMENT ")]
    require(
        [lines[i][8:] for i in starts] == names(case) and starts[0] > 1 and starts[-1] < check,
        "missing, duplicate or reordered object",
    )
    read_sessions(lines[1 : starts[0]], targets, nozzles, sessions, details, mdb=mdb)
    clean = ["END", "*--* NO DATA INCONSISTENCIES *--*"]
    ce = ["BRANCH " + BRANCH] * 2 + clean
    for label, target in zip(nozzles, targets, strict=True):
        ce.extend([label, "NOZZLE =" + target, *clean])
    actual = [" ".join(v.split()) for v in lines[check + 1 : -1] if not v.startswith("Date ")]
    require(actual == ce, "CHECK CE not clean or incomplete")
    objects = []
    for i, (start, stop) in enumerate(zip(starts, starts[1:] + [check], strict=True)):
        section = lines[start + 1 : stop]
        require(
            len(section) > 4
            and section[1].startswith("Ref =")
            and section[2].startswith("Owner ")
            and section[3] == "Attributes",
            "missing Q REFNO, Q OWNER or Q ATT",
        )
        ref = section[1][5:]
        require(re.fullmatch(r"[1-9][0-9]*/[1-9][0-9]*", ref), "malformed object identity")
        size = 79 if i == 0 else 107 if i == 1 else 60 if i < 6 else 23
        fields = {}
        seen = set()
        for line in section[4 : 4 + size]:
            key, _, val = line.partition(" ")
            require(key and key.casefold() not in seen, f"duplicate or empty Q ATT field {key}")
            seen.add(key.casefold())
            fields[key] = val
        require(len(fields) == size and fields["Owner"] == section[2][6:], "truncated or inconsistent Q ATT")
        title = (["PIPE", "BRANCH"] + ["ELBOW"] * 4)[i] + " " + fields["Name"] if i < 6 else fields["Name"]
        require(section[0] == title, "incorrect object heading")
        objects.append((ref, fields, section[4 + size :]))
    ids = [obj[0] for obj in objects]
    require(ids == [PIPE_ID, BRANCH_ID, *BENDS, *targets], "wrong or reordered object identity")
    by_name = dict(zip(names(case)[:6] + nozzles, ids, strict=True))
    by_name.update(
        {
            "/1RX03-MSUP": ZONE,
            OWNERS[0]: "24381/57707",
            OWNERS[1]: "24381/57798",
            "Nulref": None,
            "/UAC1": SPEC,
            TUBE_NAME: TUBE,
            ELBOW_NAME: ELBOW,
        }
    )

    def resolve(label):
        require(label in by_name, f"unexpected reference label {label!r}")
        return by_name[label]

    records = {}
    for i, (ref, fields, suffix) in enumerate(objects):
        row = dict(TYPE=fields["Type"], OWNER=resolve(fields["Owner"]))
        if i < 6:
            require(fields["Deldsg"] == "FALSE", "deleted design object")
            row["NAME"] = fields["Name"]
        else:
            require(fields["Name"] == nozzles[i - 6], "wrong Q ATT nozzle")
        if i < 2:
            row["PSPE"] = resolve(fields["Pspec"])
            require(suffix and suffix[0] == "Members", "missing Q MEM")
            members = []
            for j, text in enumerate((v for v in suffix[1:] if v), 1):
                pos, noun, ordinal, name = text.split()
                require(pos == ordinal == str(j) and noun == ("BRAN" if not i else "ELBO"), "invalid Q MEM")
                members.append(resolve(name))
            row["MEMBERS"] = members
        if i == 1:
            for end in ("H", "T"):
                row[end + "REF"] = resolve(fields[end + "ref"])
                row[end + "POS"] = xyz(fields[end + "position"])
                row[end + "DIR"] = direction(fields[end + "direction"])
                row[end + "BOR"] = number_mm(fields[end + "bore"])
                row[end + "CON"] = fields[end + "connect"]
            row["HSTU"] = resolve(fields["Hstube"])
        if i >= 2:
            row["CREF"] = resolve(fields["Cref"])
            if i < 6:
                row.update(
                    ORI=orientation(fields["Orientation"]),
                    POS=xyz(fields["Position"]),
                    ARRI=int(fields["Arrive"]),
                    LEAV=int(fields["Leave"]),
                    SPRE=resolve(fields["Spref"]),
                    LSTU=resolve(fields["Lstube"]),
                )
            ports = 2 if i < 6 else 1 if i < 8 else 0
            require(len(suffix) == ports * 4, "incomplete or extra P points")
            for number in range(1, ports + 1):
                group = suffix[(number - 1) * 4 : number * 4]
                labels, values = zip(*(v.split(" ", 1) for v in group))
                require(
                    labels == ("Pposition", "Pdirection", "Ppbore", "Ppconnect"), "incorrect P point sequence"
                )
                row[f"P{number}_POS"] = xyz(values[0])
                row[f"P{number}_DIR"] = direction(values[1])
                row[f"P{number}_BORE"] = number_mm(values[2])
                row[f"P{number}_CON"] = values[3]
        records[ref] = row
    return records
