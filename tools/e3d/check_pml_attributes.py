"""Compare new, private AMS writes with the 2026-10-05 archived PML output.

Fixture-specific semantic regression, not a new Design run. IDs are local to
each database and are joined by operation and input id, not allocation order.
"""

import argparse
import hashlib
import subprocess
from decimal import Decimal, ROUND_HALF_UP
import json
from pathlib import Path
import re
import shutil
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from check_pml_readback import fresh, query, safe_environment, save
from check_write_readiness import database, digest, local, regular
from pml_route import ZONE, xyz
from pml_snapshot import source_file
from write_evidence import load, require

ARCHIVE = HERE.parents[1] / "docs/evidence/assets/2026-10-05-s6b/regression"
BATCHES = ("30_hunk_equis", "40_hunk_fixing", "70_strings")
OWNER = "/1RX03-MSUP"
LABELS = ("equi1", "equi2", "fixing", "equi", "fixing")
OBJECTS = ("EQUI", "EQUI", "FIXING", "EQUI", "FIXING")


def block(folder, name, ref):
    gate = name.split("_")[0]
    lines = regular(folder / (name + ".log")).read_text(encoding="utf-8-sig").splitlines()
    require(
        lines
        and lines[0] == f"GATE-{gate}-BEGIN"
        and lines[-1] == f"GATE-{gate}-END"
        and sum(v.startswith("GATE-") for v in lines) == 2
        and not any(re.search(r"^\s*\(\d+,\d+\)|PML-ERR", v, re.I) for v in lines),
        f"{name}: incomplete or failed PML block",
    )
    body = lines[1:-1]
    require([v for v in body if v.startswith("Ref ")] == ["Ref =" + ref], f"{name}: wrong archived RefNo")
    return body


def field(line, label):
    require(line.startswith(label + " ") and len(line) > len(label) + 1, f"missing {label}")
    return line[len(label) + 1 :]


def string_list(lines, key):
    require(len(lines) > 1 and lines[0] == key, "missing " + key)
    values = []
    for i, line in enumerate(lines[1:], 1):
        n, value = line.strip().split(" ", 1)
        require(n == str(i) and value, "missing, duplicate or reordered " + key)
        values.append(value)
    return values


def archived(folder, index, ref):
    def read(name):
        return block(folder, name, ref)

    identity = "Ref =" + ref
    if index < 3:
        tag = ("30_equi1_nav", "35_equi2_nav", "40_fixing_nav")[index]
        title, number, noun, owner = read(tag)
        require(
            number == identity
            and title == ("EQUIPMENT 1", "EQUIPMENT 2", "FIXING 1")[index] + " of ZONE " + OWNER,
            "unexpected historical navigation",
        )
        data = {"TYPE": field(noun, "Type"), "OWNER": field(owner, "Owner")}
        if index == 2:
            for k, name in (("ROKEYS", "41_fixing_rokeys"), ("ROVALS", "42_fixing_rovals")):
                rows = read(name)
                require(rows[0] == identity, "wrong FIXING")
                data[k] = string_list(rows[1:], k.capitalize())
        else:

            def attr(n, key):
                rows = read(f"{n + 5 * index}_equi{index + 1}_{key}")
                require(rows[0] == identity, "wrong EQUI")
                return rows[1:]

            (desc,) = attr(31, "desc")
            (uuid,) = attr(33, "uuidia")
            data["DESC"] = field(desc, "Description")
            data["UUIDIA"] = [int(n) for n in field(uuid, "Uuidia").split()]
            values = field(" ".join(attr(32, "desp")), "Desparam").split()
            require(
                len(values) == 100 and all(re.fullmatch(r"\d+\.\d", x) for x in values),
                "expected all 100 DESP values at the recorded precision",
            )
            data["DESP"] = values
        return data
    title, number, name, *attrs = read("96_str_equi" if index == 3 else "97_str_fixing")
    name = field(name, "Name")
    require(
        number == identity and title == ("EQUIPMENT " if index == 3 else "FIXING ") + name,
        "wrong named element in archive",
    )
    if index == 3:
        desc, pos, func, purpose = attrs
        return dict(
            NAME=name,
            DESC=field(desc, "Description"),
            POS=xyz(field(pos, "Position")),
            FUNC=field(func, "Function"),
            PURP=field(purpose, "Purpose"),
        )
    built, n, cref = attrs[-3:]
    require(field(built, "Built") in ("true", "false"), "wrong boolean")
    return dict(
        NAME=name,
        ROKEYS=string_list(attrs[:-3], "Rokeys"),
        BUIL=field(built, "Built") == "true",
        NUMB=int(field(n, "Number")),
        CREF=field(cref, "Cref"),
    )


def requested(op):
    require(op["op"] == "insert" and op["owner"] == OWNER, "unexpected fixture request")
    values = {"NAME": op["name"]} if "name" in op else {"TYPE": op["noun"], "OWNER": op["owner"]}
    for key, value in op["attrs"].items():
        if isinstance(value, dict):
            require(value["hunk"] is True, "hunk not requested")
            value = value["value"]
        if key in ("DESP", "POS"):
            value = list(map(float, value.split()))
        elif key == "UUIDIA":
            value = list(map(int, value.split()))
        elif key in ("ROKEYS", "ROVALS"):
            value = value.split("|")
        elif key == "BUIL":
            require(value in ("true", "false"), "wrong request boolean")
            value = value == "true"
        elif key == "NUMB":
            value = int(value)
        values[key] = value
    return values


def disk_values(element, record, op, ref, session):
    require(
        element["selected_session_number"] == session
        and element["refno"]["display"] == ref
        and element["noun_name"] == record["type"] == op["noun"]
        and record["owner"] == ZONE,
        "incorrect disk identity or owner",
    )
    values = {"TYPE": record["type"], "OWNER": OWNER}
    for key in [*op["attrs"], *(["NAME"] if "name" in op else [])]:
        (attr,) = [a for a in element["attributes"] if a["name"] == key]
        require(attr["status"]["kind"] in ("decoded", "decoded_explicit"), f"undecoded {key}")
        value = attr["value"]
        if key == "PURP":
            value = value["text"]
        if key == "CREF":
            require(record["attrs"]["CREF"] == value["display"], "inconsistent decoded CREF")
            value = OWNER if value["display"] == ZONE else value["display"]
        values[key] = value
    if "name" in op:
        require(record["name"] == values["NAME"], "inconsistent decoded NAME")
        del values["TYPE"], values["OWNER"]
    return values


def compare_fields(wanted, disk, tty):
    require(wanted.keys() == disk.keys() == tty.keys(), "mismatched field set")
    result = []
    for key, expected in wanted.items():
        actual, shown = disk[key], tty[key]
        vector = type(expected) is list
        if vector:
            require(
                type(actual) is list and type(shown) is list and len(expected) == len(actual) == len(shown),
                f"missing or extra {key} entries",
            )
        for n, (x, y, z) in enumerate(
            zip(expected, actual, shown, strict=True) if vector else [(expected, actual, shown)], 1
        ):
            # This archived gate prints .25 as .3. The raw database must still contain exactly .25.
            projected = (
                str(Decimal(str(x)).quantize(Decimal("0.1"), rounding=ROUND_HALF_UP)) if key == "DESP" else x
            )
            result.append(
                dict(
                    field=f"{key}[{n}]" if vector else key,
                    requested=x,
                    disk=y,
                    historical_pml=z,
                    matched=type(x) is type(y) and x == y and type(projected) is type(z) and projected == z,
                )
            )
    return result


def run(bundle, source, schema, out):
    reader = regular(bundle / "bin/e3d-descriptor.exe")
    writer = regular(bundle / "bin/e3d-write.exe")
    programs = load(regular(bundle / "summary.json"))["programs"]
    expected = load(regular(bundle / "source.json"))["ams000/ams8000_0001"]
    require(
        digest(reader) == programs[reader.name] and digest(writer) == programs[writer.name],
        "use only the verified kit binaries",
    )
    original = source_file(source, "ams000/ams8000_0001")
    local(schema)
    ops, tty = ARCHIVE / "tty-ops", ARCHIVE / "tty-logs"
    files = [regular(ops / (b + suffix)) for b in BATCHES for suffix in (".json", ".report.json")]
    files.extend(
        regular(p)
        for p in tty.glob("*.log")
        if p.name[:2] in {"30", "31", "32", "33", "35", "36", "37", "38", "40", "41", "42", "96", "97"}
    )
    frozen = {p.relative_to(ARCHIVE).as_posix(): digest(p) for p in files}
    require(len(frozen) == 19, "missing historical inputs")
    cases = []
    with tempfile.TemporaryDirectory(prefix="ams-attributes-") as temp:
        workspace = local(Path(temp))
        require(not workspace.is_relative_to(source), "temporary folder inside source")
        db = workspace / original.name
        with original.open("rb") as src, db.open("xb") as dest:
            shutil.copyfileobj(src, dest)
        require(digest(db) == expected, "unexpected source database")
        prior = database(db, 8000)
        for batch in BATCHES:
            request = load(regular(ops / (batch + ".json")))
            historical = load(regular(ops / (batch + ".report.json")))
            report = workspace / (batch + ".report.json")
            require(digest(ops / (batch + ".json")) == frozen[f"tty-ops/{batch}.json"], "changed request")
            subprocess.run(
                [
                    writer,
                    "apply",
                    "--db",
                    db,
                    "--ops",
                    ops / (batch + ".json"),
                    "--schema",
                    schema,
                    "--spatial",
                    "off",
                    "--report",
                    report,
                ],
                cwd=workspace,
                capture_output=True,
                check=True,
                timeout=180,
            )
            result = load(regular(report))
            current = database(db, 8000)
            session = current["session"]
            for w in (historical, result):
                require(
                    w["dry_run"] is False and w["error"] is None and w["comment"] == request["comment"],
                    "missing commit or wrong operation",
                )
            require(
                session == prior["session"] + 1
                and result["commit"]["written"]["sesno"] == session
                and result["commit"]["written"]["page"] == current["page"]
                and result["commit"]["previous"]["page"] == prior["page"],
                "incorrect session transition",
            )
            refs = [op["refno"] for op in result["ops"]]
            facts = query(
                reader,
                "change-facts",
                "--db",
                db,
                "--schema",
                schema,
                "--base-session",
                session - 1,
                "--refnos",
                ",".join([ZONE, *refs]),
            )
            require(
                facts["sha256"] == current["sha256"]
                and facts["session"] == session
                and facts["after"][ZONE]["record"]["name"] == OWNER,
                "wrong ZONE or current file",
            )
            batch_rows = []
            for op, old, new in zip(request["ops"], historical["ops"], result["ops"], strict=True):
                index = len(cases)
                require(
                    op["id"] == old["id"] == new["id"] == LABELS[index]
                    and op["noun"] == old["noun"] == new["noun"] == OBJECTS[index]
                    and old["owner"] == new["owner"] == ZONE,
                    "wrong archived operation",
                )
                ref = new["refno"]
                record = facts["after"][ref]
                require(
                    facts["before"][ref]["record"] is None
                    and facts["after"][ZONE]["record"]["members"].count(ref) == 1
                    and (not op.get("name") or record["lookup"] == ref),
                    "object not newly inserted",
                )
                element = query(
                    reader, "extract", "--db", db, "--schema", schema, "--session", session, "--refno", ref
                )
                disk = disk_values(element, record["record"], op, ref, session)
                historical_values = archived(tty, index, old["refno"])
                fields = compare_fields(requested(op), disk, historical_values)
                cases.append(
                    dict(
                        batch=batch,
                        id=op["id"],
                        refno=ref,
                        historical_refno=old["refno"],
                        session=session,
                        historical_write_session=historical["commit"]["written"]["sesno"],
                        sha256=current["sha256"],
                        comparisons=fields,
                    )
                )
                batch_rows.extend(fields)
            require(digest(db) == current["sha256"], "readback changed database")
            prior = current
            if not all(v["matched"] for v in batch_rows):
                break
    with original.open("rb") as src:
        require(hashlib.file_digest(src, "sha256").hexdigest() == expected, "source changed")
    require(frozen == {p.relative_to(ARCHIVE).as_posix(): digest(p) for p in files}, "changed historical files")
    fields = [row for c in cases for row in c["comparisons"]]
    failed = [row for row in fields if not row["matched"]]
    summary = dict(
        format="ams-pml-attributes/1",
        scope="HISTORICAL_REFERENCE_ONLY",
        native_started=False,
        pml="NOT_RUN",
        production_accepted=False,
        source_sha256=expected,
        archive=frozen,
        objects=len(cases),
        fields=len(fields),
        differences=len(failed),
        cases=cases,
    )
    save(out / "historical.json", summary)
    print(json.dumps({k: v for k, v in summary.items() if k not in ("cases", "archive")}))
    return 1 if failed else 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("bundle", "source", "schema", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    try:
        safe_environment()
        result = run(
            local(args.bundle),
            local(args.source),
            local(args.schema),
            fresh(args.out, args.bundle, args.source, args.schema),
        )
    except (
        ValueError,
        KeyError,
        TypeError,
        IndexError,
        OSError,
        RuntimeError,
        subprocess.SubprocessError,
    ) as exc:
        parser.exit(2, f"BLOCKED: {exc}\n")
    sys.exit(result)
