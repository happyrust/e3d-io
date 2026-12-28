"""Read only explicitly named RC2/RC3 comparison evidence. No archived path is executed."""

import argparse
from pathlib import Path
import re
import sys
import struct
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_managed_drift as drift
import check_pml_readback as cli
import check_pml_tty as tty
import managed_layout as layout
from check_write_readiness import local, regular, digest
from pml_snapshot import DESIGN
from write_evidence import RULES, RULES_SHA256, document_hash, load, require, strict_result
from verify_cache_steps import check_edit


def same(left, right, error):
    require(document_hash(left) == document_hash(right), error)


def locations(data):
    mode = data.get("mode")
    require(mode in ("all", "x5", "move"), "wrong mode")
    if mode != "x5":
        for i, lift in enumerate((50, 100, 25, 0)):
            for db in (8000, 7997):
                yield f"move/{i}", db, (1216 if db == 8000 else 533) + i, lift, None, None
    if mode != "move":
        count = data["trials"]
        require(type(count) is int and 1 <= count <= 20, "invalid trials")
        for i in range(count):
            yield f"x5/create-{i + 1:02d}", 7999, 243, None, None, None
        sequence = data["geometry"]
        require(sequence in ("both", "aligned", "original"), "wrong geometry selection")
        modes = ("original", "aligned") if sequence == "both" else (sequence,)
        for key in seed_names(data["x5"]["create"]):
            for geometry in modes:
                for n in range(244, 249):
                    prefix = "" if data["format"] == "ams-diagnostic/1" else geometry + "-"
                    yield f"x5/continue-{prefix}{key}-{n}", 7999, n, None, key, geometry


def seed_names(rows):
    result = {}
    for i, r in enumerate(rows, 1):
        key = "one" if r["cache"][0] == 1 else "other"
        result.setdefault(key, i)
    return result


def check_diff(folder, db, n, row):
    path = regular(folder / f"diff-{db}.json")
    d = load(path)
    from pathlib import PureWindowsPath

    for side in "ab":
        p = PureWindowsPath(d["input_" + side])
        require(
            p.is_absolute()
            and ".." not in p.parts
            and len(p.parents) >= 3
            and str(p.name) == f"ams{db}_0001"
            and p.parent.name == "ams000"
            and p.parents[1].name == "AvevaMarineSample"
            and p.parents[2].name.startswith("e3dio-pml-"),
            "bad input database identity",
        )
    require(
        row["dbno"] == db
        and row["session"] == n
        and row["diff_sha256"] == digest(path)
        and d["session_a"] == d["session_b"] == n
        and d["input_a"] != d["input_b"]
        and d["content"]["base_session"]
        == row["base_session"]
        == ((242 if n == 243 else 243) if db == 7999 else {7997: 531, 8000: 1214}[db])
        and strict_result(d, n, "diagnostic") is row["strict"],
        "wrong comparison or base",
    )
    same([d["session_page_a"], d["session_page_b"]], row["pages"], "changed head pages")
    same(
        {k: v["unexempted"] for k, v in d["summary"]["scopes"].items() if v["unexempted"]},
        row["unexempted"],
        "changed strict result",
    )
    x, y = row["previous_pages"]
    prev = [v for v in d["session"]["diffs"] if v["word"] == 1]
    require(
        row["previous_page_delta"] == x - y
        and (
            not prev
            if x == y
            else len(prev) == 1
            and 1 in d["session"]["unexempted"]
            and [prev[0]["a"], prev[0]["b"]] == [x, y]
        ),
        "mismatched PREVSP",
    )
    if db == 7999:
        changes = [
            v
            for v in d["content"]["record"]["diffs"]
            if v["key"] == "explicit:CACHID" and v["refno"] == drift.X5_REF
        ]
        x, y = row["cache"]
        require(
            type(x) is type(y) is int
            and (
                not changes
                if x == y
                else len(changes) == 1
                and changes[0]["exempt"] is False
                and changes[0]["a"] == [3072, x]
                and changes[0]["b"] == [3072, y]
            ),
            "mismatched cache",
        )
    return d


def check_driver(folder, record, seen):
    token = record["token"]
    require(re.fullmatch("[0-9a-f]{32}", token) and token not in seen, "reused or invalid token")
    seen.add(token)
    driver = load(regular(folder / "driver.json"))
    project = Path(driver["lines"][0].removeprefix("E3D project root: "))
    stage = project.parent / ("read-" + token)
    require(
        project.name == "AvevaMarineSample"
        and project.parent.name.startswith("e3dio-pml-")
        and tty.check_exit(
            "\n".join(driver["lines"]).encode("ascii"), driver["exit_code"], project, stage / "run.mac"
        )
        == record["pid"],
        "wrong Design process",
    )
    log = regular(folder / "attributes.log")
    require(log.stat().st_size < 1024 * 1024 and record["log_sha256"] == digest(log), "wrong Design log")
    return token, stage, log.read_bytes()


def validate_rows(root, data):
    old = data["format"] == "ams-diagnostic/1"
    require(old or data["format"] == "ams-diagnostic/2", "unsupported drift archive")
    require(
        data["scope"] == "LOCAL_ONLY"
        and data["g1_accepted"] is data["production_accepted"] is False
        and not data["host"]["blockers"]
        and data["host"]["runtime_files"] in cli.RUNTIMES.values()
        and data["host"]["entry_files"] == tty.ENTRY_FILES
        and data["host"]["setup_files"] == tty.SETUP_FILES
        and digest(RULES) == RULES_SHA256,
        "wrong scope, host or rules",
    )
    if not old:
        require(
            type(data["trace_layout"]) is type(data["cache_trials"]) is bool
            and data["replay_allowed"] is False
            and data["rules_sha256"] == RULES_SHA256
            and (not data["cache_trials"] or data["trace_layout"] and "x5" in data),
            "wrong diagnostic scope or rules",
        )
    if not old:
        require(
            type(data["trials"]) is int
            and 1 <= data["trials"] <= 20
            and data["geometry"] in ("original", "aligned", "both")
            and ("controls" in data.get("x5", {})) == data["cache_trials"],
            "bad diagnostic range",
        )
    if old:
        mode = "all" if "x5" in data and "move" in data else "x5" if "x5" in data else "move"
        data = dict(
            data,
            mode=mode,
            trials=len(data.get("x5", {}).get("create", [])),
            geometry="original",
            trace_layout=False,
        )
    require(
        ("move" in data) == (data["mode"] != "x5") and ("x5" in data) == (data["mode"] != "move"),
        "missing or extra group",
    )
    if "x5" in data:
        seeds = seed_names(data["x5"]["create"])
        require(
            data["x5"]["missing_seeds"] == sorted({"one", "other"} - seeds.keys()), "wrong seed coverage"
        )
    require(len(data.get("move", [])) == (8 if "move" in data else 0), "missing move rows")
    if "x5" in data:
        require(len(data["x5"]["create"]) == data["trials"], "missing creation rows")
        require(
            len(data["x5"]["continuation"]) == len(seeds) * 5 * (2 if data["geometry"] == "both" else 1),
            "missing continuation rows",
        )
    rows = [
        *data.get("move", []),
        *data.get("x5", {}).get("create", []),
        *data.get("x5", {}).get("continuation", []),
    ]
    seen, checked, folders = set(), [], set()
    for row, loc in zip(rows, locations(data), strict=True):
        name, db, n, lift, key, mode = loc
        folder = local(root / name)
        folders.add(name)
        path = folder / ("observation.json" if db == 7999 else f"observation-{db}.json")
        same(row, load(regular(path)), "row and summary disagree")
        diff = check_diff(folder, db, n, row)
        if key:
            reference = data["x5"]["create"][seeds[key] - 1]
            require(
                row["seed"] == key
                and row["seed_sha256"] == reference["sha256"][0]
                and (old or row["geometry"] == mode),
                "not the first real native input",
            )
            if n != 248:
                check_edit(
                    folder,
                    n,
                    load(regular(folder / "preview.json")),
                    load(regular(folder / "writer.json")),
                    aligned=mode == "aligned",
                )
        if n == 243:
            same(load(regular(folder / "ops.json")), load(regular(drift.FIXTURE))["ops"], "wrong creation")
        if db == 7999 and n < 248:
            preview = load(regular(folder / "preview.json"))
            commit = load(regular(folder / "writer.json"))
            require(
                preview["dry_run"] is True
                and commit["dry_run"] is False
                and all(x["primary_dbno"] == 7999 and not x["error"] for x in (preview, commit))
                and commit["commit"]["written"]["sesno"] == n
                and commit["commit"]["previous"]["sesno"] == n - 1
                and commit["commit"]["written"]["page"] == row["pages"][1]
                and commit["commit"]["previous"]["page"] == row["previous_pages"][1],
                "unrelated writer report",
            )
            same(preview["ops"], commit["ops"], "preview and commit differ")
        if lift is not None:
            if lift == 50:
                rec = load(regular(folder / "recovery.json"))
                require(
                    rec["status"] == "verified"
                    and rec["replay_allowed"] is False
                    and not rec["copy"]
                    and rec["operation_id"] == row["writer"]["operation_id"]
                    and [v["dbno"] for v in rec["databases"]] == [7997, 8000],
                    "unverified move",
                )
                fact = next(v for v in rec["databases"] if v["dbno"] == db)
                require(
                    fact["state"] == "published"
                    and fact["publication_confirmed"] is True
                    and fact["session"] == n
                    and fact["sha256"] == row["sha256"][1],
                    "wrong move commit",
                )
            require(row["lift_mm"] == lift, "wrong move order")
            if db == 7997:
                prior = checked[-1][1]
                same(
                    [row["native"], row["writer"]],
                    [prior["native"], prior["writer"]],
                    "inconsistent move pair",
                )
        if db != 7997:
            sources = [(folder, row)] if db == 7999 else [(folder / "native", row["native"])]
            if n == 248 or (db == 8000 and lift != 50):
                sources.append((folder / "handoff", row["handoff"] if db == 7999 else row["writer"]))
            for native, receipt in sources:
                token, stage, raw = check_driver(native, receipt, seen)
                move = None if lift is None else (50, 100, 25, 0).index(lift)
                create = n if move is None else None
                expected = drift.save_program(stage, token, create, move, mode == "aligned")
                require(regular(native / "run.mac").read_bytes() == expected, "unexpected save commands")
                drift.check_native_log(raw, token, create, move, mode == "aligned")
        checked.append((loc, row, diff))
    for group in ("x5", "move"):
        if group in data:
            found = {f"{group}/{p.name}" for p in local(root / group).iterdir() if p.is_dir()}
            if group == "x5" and data.get("cache_trials"):
                folders.add("x5/controls")
            require(
                found == {n for n in folders if n.startswith(group + "/")}, "unexpected comparison folder"
            )
    return data, checked, seen


def pairs(root, data, checked, args):
    """Rebuild chains using installed read-only inputs and the immutable create snapshot, never a logged path."""
    cases, pins = cli.disk_inputs(local(args.bundle), "create")
    ev = cases["create"]
    require(
        ev["protocol"] == "project/5"
        and pins == data["source"]
        and data["points_sha256"] == digest(args.bin / "pml_points.exe") == ev["points_sha256"]
        and ev["sessions"] == {"8000": 1215, "7997": 532}
        and data["programs"] == {n: digest(args.bin / n) for n in ("e3d-write.exe", "e3d-descriptor.exe")}
        and all(
            load(regular(args.bundle.parent / "programs.json"))[k] == h for k, h in data["programs"].items()
        ),
        "unrelated program or managed input",
    )
    with drift.private(args, pins, ev) as project:
        initial = {
            db: regular(project / name).read_bytes()
            for db, name in ((7999, drift.X5), (7997, DESIGN["7997"]), (8000, DESIGN["8000"]))
        }
    require(
        layout.sha(initial[7999]) == pins[drift.X5]
        and all(layout.sha(initial[int(k)]) == h for k, h in ev["databases"].items()),
        "wrong initial files",
    )
    seeds, states = {}, {}
    for loc, row, diff in checked:
        name, db, n, lift, key, mode = loc
        if n == 243 or lift == 50:
            old = [initial[db]] * 2
        elif n == 244:
            old = [seeds[key]] * 2
        else:
            old = states[db]
        folder = root / name
        trace_path = regular(folder / f"layout-{db}.json")
        require(digest(trace_path) == row["layout_sha256"], "altered layout")
        trace = load(trace_path)
        result = []
        for i, side in enumerate("ab"):
            r = trace[side]
            current = layout.reconstruct(folder, side, db, n, old[i], r)
            require(
                r["sha256"] == row["sha256"][i]
                and r["previous_page"] == row["previous_pages"][i]
                and r["page"] == row["pages"][i]
                and (db != 7999 or r["cache"] == row["cache"][i]),
                "layout and comparison disagree",
            )
            result.append(current)
        for side in ("a", "b"):
            if side == "b" and not (n == 248 or db != 7999 and lift != 50):
                continue
            native = folder if db == 7999 else folder / "native"
            if side == "b":
                native = folder / "handoff"
            from managed_reopen import stamp
            from pml_session import verify_stamp

            meta = stamp(result[0 if side == "a" else 1], db, n)
            log = regular(native / "attributes.log").read_text(encoding="utf-8-sig").splitlines()
            require(log.count(f"Session {n}:") == 1, "ambiguous native save")
            verify_stamp(log[log.index(f"Session {n}:") + 1], meta, db)
        same(trace["divergence"], layout.divergence(trace["a"], trace["b"]), "wrong page divergence")
        same(trace["divergence"], row["divergence"], "wrong summary divergence")
        if n == 243:
            seeds.setdefault("one" if row["cache"][0] == 1 else "other", result[0])
        states[db] = result
        if getattr(args, "recompare", False):
            compare_rebuilt(args, db, n, result, row, diff)
        yield loc, row, diff, result


def compare_rebuilt(args, db, n, states, row, saved):
    """Re-run the real seven-domain comparator with the caller's pinned reader, not stored paths."""
    with TemporaryDirectory(prefix="e3dio-compare-") as tmp:
        folder = local(Path(tmp))
        inputs = []
        for side, blob in zip("ab", states, strict=True):
            path = cli.fresh(folder / side) / f"ams{db}_0001"
            with path.open("xb") as f:
                f.write(blob)
            inputs.append(path)
        current = drift.compare(args, *inputs, db, n, folder, row["base_session"])
        raw = load(regular(folder / f"diff-{db}.json"))
        for field in ("input_a", "input_b"):
            raw[field] = saved[field]
        same(raw, saved, "reconstructed session-diff differs")
        for field in current.keys() - {"diff_sha256"}:
            same(current[field], row[field], "reconstructed " + field + " differs")


def verify(root, args):
    data, checked, seen = validate_rows(root, load(regular(root / "summary.json")))
    trace = data["trace_layout"]
    require(type(trace) is bool, "bad layout option")
    if trace:
        require(
            args is not None, "provide --source, --bundle, --bin and --schema for physical verification"
        )
        args.reader = regular(args.bin / "e3d-descriptor.exe")
        local(args.schema)
        args.recompare = True
        from managed_reopen import read_chain

        actual = read_chain(root, args, data, checked, seen, capture=False)
        same(actual, data["readbacks"], "different independent readbacks")
        if data["cache_trials"]:
            check_trials(root, data, args, seen)
    if not trace:
        require(
            "readbacks" not in data and all("layout_sha256" not in r for _, r, _ in checked),
            "unverified physical readbacks",
        )
    return data, checked, seen


def check_trials(root, data, args, seen):
    import managed_cache_trials as trials

    x5 = root / "x5"
    groups = seed_names(data["x5"]["create"])
    require(len(data["x5"]["controls"]) == len(groups) * 3, "wrong number of native controls")
    controls = iter(data["x5"]["controls"])
    for key, index in groups.items():
        source = x5 / f"create-{index:02d}"
        before = local(args.source / drift.X5).read_bytes()
        seed = layout.reconstruct(
            source, "a", 7999, 243, before, load(regular(source / "layout-7999.json"))["a"]
        )
        for i in range(1, 4):
            folder = local(x5 / f"controls/{key}-{i}")
            record = load(regular(folder / "result.json"))
            same(record, next(controls, None), "missing or different control")
            require(
                record["seed"] == key
                and record["seed_sha256"] == layout.sha(seed)
                and record["initial"] == layout.physical(seed, 7999, 243)["cache"],
                "wrong control seed",
            )
            token, stage, raw = check_driver(folder, record, seen)
            require(
                regular(folder / "run.mac").read_bytes() == trials.program(stage, token),
                "wrong trial commands",
            )
            db = layout.restore_delta(folder, "controls.zip", seed, record["delta"])
            same(trials.inspect(raw, token, db), record["steps"], "changed controls")
    names = {p.name for p in local(x5 / "controls").iterdir() if p.is_dir()}
    require(names == {f"{key}-{i}" for key in groups for i in range(1, 4)}, "missing or extra trial")
    require(next(controls, None) is None, "unexpected additional control")


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    for k in ("root", "source", "bundle", "bin", "schema"):
        parser.add_argument("--" + k, type=Path, required=k == "root")
    args = parser.parse_args()
    try:
        cli.safe_environment()
        root = local(args.root)
        if not all((args.source, args.bundle, args.bin, args.schema)):
            args = None
        data, checked, seen = verify(root, args)
        print(
            "Confirmed comparisons:",
            len(checked),
            "Design receipts:",
            len(seen),
            "layout:",
            data["trace_layout"],
        )
        if data.get("x5", {}).get("missing_seeds"):
            return 2
        return int(
            any(not row["strict"] for _, row, _ in checked)
            or any(not r["engineering"] for r in data.get("readbacks", []))
        )
    except tty.ERRORS + (struct.error,) as exc:
        parser.exit(2, f"BLOCKED: {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
