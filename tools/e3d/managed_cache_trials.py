"""Independent empty-BRAN cache trials. Only the two original native saves can supply inputs."""

import re
import secrets

import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import regular
import managed_layout as layout
from write_evidence import require
from write_history_pages import window
from write_session_pages import indexed_cache, session
from pml_route import xyz
from pml_session import session_page, verify_stamp
from write_session_pages import PAGE

DB = "ams000/ams7999_0001"
NAME = "/E3DIO-X5-V2-BRAN"
REF = "24383/101743"
# Every change has a unique description to force a business save even when geometry is unchanged.
ACTIONS = (
    ("description", None),
    ("same-position", 12000),
    ("same-direction", "W"),
    ("move", 13000),
    ("return", 12000),
    ("again", 13000),
    ("unchanged", 13000),
)


def program(folder, token):
    lines = [
        f'ALPHA LOG "{folder.as_posix()}/attributes.log" OVER',
        "PREC 6 DP",
        f"$P CONTROL-BEGIN {token}",
        "Q PROJ",
        "Q MDB",
        NAME,
    ]
    for n, (action, edit) in enumerate(ACTIONS, 244):
        lines.append(f"DESC 'CONTROL-{n}'")
        if type(edit) is int:
            lines.append(f"TPOS E {edit} N 9341.29 D 4004.8")
        elif edit == "W":
            lines.append("TDIR W")
        lines.extend(
            ["SAVEWORK", f"$P STEP {n} {action}", "Q REFNO", "Q DESC", "Q TPOS", "Q TDIR", "Q SESSION"]
        )
    return ("\n".join([*lines, f"$P CONTROL-END {token}", "ALPHA LOG END", "FINISH"]) + "\n").encode(
        "ascii"
    )


def inspect(raw, token, data):
    lines = [line.strip() for line in raw.decode("utf-8-sig").splitlines() if line.strip()]
    require(
        len(lines) > 8
        and lines[0] == "CONTROL-BEGIN " + token
        and lines[-1] == "CONTROL-END " + token
        and lines[1] == "Number ProjAMS"
        and lines[5:8] == ["ID ProjAMS", "MDB: /ALL", "BRANCH " + NAME]
        and not any(re.match(r"^\(\d+,\d+\)|PML-ERR", line, re.I) for line in lines),
        "wrong native control project or failed session",
    )
    rows = window(data, 7999, 244, 243 + len(ACTIONS))
    starts = [i for i, v in enumerate(lines) if v.startswith("STEP ")]
    require(len(starts) == len(rows) and starts[0] == 8, "incomplete cache trial")
    output = []
    for row, (action, edit), start, stop in zip(
        rows, ACTIONS, starts, starts[1:] + [len(lines) - 1], strict=True
    ):
        n = row["sesno"]
        block = lines[start:stop]
        east = 12000 if n in (244, 245, 246, 248) else 13000
        require(
            len(block) == 9
            and block[:3] == [f"STEP {n} {action}", "Ref =" + REF, f"Description CONTROL-{n}"]
            and block[3].startswith("Tposition ")
            and xyz(block[3][10:]) == [east, 9341.29, -4004.8]
            and block[4:8]
            == [
                "Tdirection W",
                "Db MASTER/DESIGN, number 7999",
                f"Last saved session number {n}",
                f"Session {n}:",
            ]
            and block[8].startswith("Date:"),
            f"wrong cache control step {n}",
        )
        previous = session(data, row["previous_page"], n - 1)
        page = row["page"]
        detail = session_page(
            data[page * PAGE : (page + 1) * PAGE], n, page, row["previous_page"], row["end_page"]
        )
        verify_stamp(block[8], detail, 7999)
        output.append(
            dict(
                session=n,
                action=action,
                east=east,
                cache=indexed_cache(data, row, previous),
                page=row["page"],
                previous=row["previous_page"],
            )
        )
    return output


def run(args, project, seed, key, root):
    from check_managed_drift import replace_private

    initial = regular(seed).read_bytes()
    state = layout.physical(initial, 7999, 243)
    require(key in ("one", "other") and (key == "one") == (state["cache"] == 1), "wrong trial type")
    rows = []
    for i in range(3):
        for name in ("ams000/amssys", tty.COMMUNICATION):
            replace_private(args.source / name, project / name, args.pins[name], project)
        replace_private(seed, project / DB, state["sha256"], project)
        out = cli.fresh(root / f"{key}-{i + 1}")
        token = secrets.token_hex(16)
        folder = cli.fresh(project.parent / ("read-" + token))
        path = folder / "run.mac"
        body = program(folder, token)
        with path.open("xb") as f:
            f.write(body)
        try:
            with tty.query_inputs(args.source, project, _diagnostic_db=DB):
                pid = tty.launch(args.install, args.entry, project, path, body, args.host)
        finally:
            for name in ("driver.json", "run.mac", "attributes.log"):
                if (folder / name).is_file():
                    with (out / name).open("xb") as stream:
                        stream.write(regular(folder / name).read_bytes())
        override = regular(project.parent / "custom_evars.bat")
        require(
            override.read_bytes() == tty.CUSTOM_EVARS and not tty.design_processes(),
            "busy or changed setup",
        )
        override.unlink()
        raw = regular(out / "attributes.log").read_bytes()
        final = regular(project / DB).read_bytes()
        steps = inspect(raw, token, final)
        delta = layout.capture_series(out, initial, final)
        row = dict(
            seed=key,
            pid=pid,
            token=token,
            log_sha256=layout.sha(raw),
            initial=state["cache"],
            seed_sha256=state["sha256"],
            steps=steps,
            delta=delta,
        )
        cli.save(out / "result.json", row)
        rows.append(row)
        print("cache control", key, i + 1, state["cache"], [s["cache"] for s in steps], flush=True)
    return rows
