"""Recompute a local project/5 DN65 result from its original queries, not summary flags."""

import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_pml_readback as cli
import check_pml_tty as tty
from check_write_readiness import digest, local, regular
from pml_fixture import AMS, INPUTS, snapshot_pins
from pml_managed import PROTOCOL, canonical
from pml_report import audit_html
from pml_route import BRANCH_ID, ORDER
from write_evidence import load, require


def read_case(folder, ev, pins, copy, tokens, host):
    case = ev["case"]
    result = load(regular(folder / "result.json"))
    token = result["token"]
    require(
        token not in tokens
        and ev.get("protocol") == PROTOCOL
        and ev["publication"] == ("copy" if copy else "in-place"),
        "wrong evidence origin",
    )
    tokens.add(token)
    observed = load(regular(folder / "host.json"))
    require(
        not observed["blockers"]
        and tty.idle_count(observed["active_design_processes"])
        and observed["entry_files"] == tty.ENTRY_FILES
        and observed["setup_files"] == tty.SETUP_FILES
        and observed["runtime_files"] in cli.RUNTIMES.values()
        and (host is None or host == observed),
        "host or runtime mismatch",
    )
    driver = load(regular(folder / "driver.json"))
    project = Path(driver["lines"][0].removeprefix("E3D project root: "))
    stage = project.parent / ("read-" + token)
    require(
        project.name == "AvevaMarineSample" and project.parent.name.startswith("e3dio-pml-"),
        "not a private AMS query",
    )
    pid = tty.check_exit(
        "\n".join(driver["lines"]).encode("ascii"), driver["exit_code"], project, stage / "run.mac"
    )
    require(
        regular(folder / "run.mac").read_bytes() == cli.render(case, token, stage).encode("ascii"),
        "changed macro",
    )
    states = load(regular(folder / "states.json"))
    require(states["before"] == ev["state"], "wrong pre-query state")
    cli.check_states(ev, states["after"])
    deps = states["dependencies"]
    expected = {k: h for k, h in pins.items() if k not in tty.DESIGN.values()}
    expected[tty.DICTIONARY] = tty.DICTIONARY_PIN
    require(set(deps) == set(expected), "missing query dependencies")
    for name, h in expected.items():
        record = deps[name]
        require(record["before"] == h, f"wrong input {name}")
        if name == tty.COMMUNICATION:
            for page, words in record["changed_words"].items():
                require(
                    page in tty.COM_SLOTS and set(words) <= set(tty.COM_SLOTS[page]),
                    "unexplained communication file change",
                )
            require(
                (record["after"] != h) == bool(record["changed_words"]), "inconsistent communication file"
            )
        else:
            require(record["after"] == h, f"changed dependency {name}")
    raw_path = regular(folder / "attributes.log")
    require(raw_path.stat().st_size <= 1024 * 1024, "oversized native log")
    raw = raw_path.read_bytes()
    actual = cli.verify_log(ev, raw, token)
    for key in (
        "operation_id",
        "case",
        "sessions",
        "session_details",
        "log_sha256",
        "comparisons",
        "comparison",
    ):
        require(canonical(result[key]) == canonical(actual[key]), f"{case}: wrong {key}")
    require(
        result["native_started"] is True
        and result["pid"] == pid
        and result["status"] == "COMPARED"
        and result["scope"] == "ENTRY_TTY_ONLY"
        and result["pml"] == "READ"
        and result["provenance"] == "gen-model-entry"
        and result["disk"] == "PASS"
        and result["production_accepted"] is result["g1_accepted"] is result["replay_allowed"] is False
        and result["databases"] == ev["databases"]
        and result["fields"] == len(actual["comparisons"]),
        "not a completed Design query",
    )
    controls = raw.count(b"NO DATA INCONSISTENCIES")
    require(controls == (3 if case == "create" else 4), "incomplete CHECK CE")
    return {**result, "ce": controls, "copy": copy, "protocol": PROTOCOL}, observed


def compact(row):
    values = {r["field"]: r["actual"] for r in row["comparisons"] if r["refno"] == BRANCH_ID}
    return dict(
        case=row["case"],
        operation_id=row["operation_id"],
        copy=row["copy"],
        pid=row["pid"],
        sessions=row["sessions"],
        fields=row["fields"],
        ce=row["ce"],
        href=values["HREF"],
        tref=values["TREF"],
        log_sha256=row["log_sha256"],
        mismatches=[v for v in row["comparisons"] if not v["matched"]],
    )


def validate_source(folder, ev, baseline):
    plan = load(regular(folder / "connection.json"))
    files = {k.replace("\\", "/"): v["sha256"] for k, v in plan["dependencies"]["files"].items()}
    require(
        len(files) == len(plan["dependencies"]["files"]) and files == baseline, "snapshot baseline mismatch"
    )
    require(
        load(regular(folder / "request.json")) == load(regular(folder / "operation.json")),
        "the submitted request and the recorded operation differ",
    )
    require(ev["publication"] in ("copy", "in-place"), "invalid publication kind")


def check_batch(batch, report):
    require(
        batch["format"] == "ams-entry-batch/1"
        and batch["scope"] == report["scope"]
        and batch["g1_accepted"] is False
        and batch["production_accepted"] is False
        and batch["cases"] == [v["case"] for v in report["cases"]]
        and all(batch[k] == report[k] for k in ("not_run", "comparison", "fields", "differences")),
        "batch summary does not match raw evidence",
    )


def copy_inputs(folder, originals):
    # Each copy is independently published from the matching in-place preimage.
    require(tuple(originals) == ORDER, "wrong reference sequence")
    rows = {}
    pins = None
    for case, original in originals.items():
        single, source = cli.disk_inputs(folder, case)
        if pins is None:
            pins = source
        sample = single[case]
        require(
            source == pins
            and sample.get("protocol") == original.get("protocol") == PROTOCOL
            and sample["publication"] == "copy"
            and original["publication"] == "in-place"
            and sample["previous_hashes"] == original["previous_hashes"]
            and sample["sessions"] == original["sessions"]
            and sample["records"] == original["records"],
            f"{case}: copy from a different write state",
        )
        rows[case] = sample
    all_rows = list(rows.values()) + list(originals.values())
    for key in ("token", "operation_id"):
        require(len({v[key] for v in all_rows}) == len(all_rows), f"reused copy {key}")
    return rows, pins


def copy_sequence(root, cases, pins, source, programs, results, used, host):
    inputs = root / "copy-input"
    extra, copy_pins = copy_inputs(inputs, cases)
    require(copy_pins == pins, "wrong copy baseline")
    require(not used.intersection({v["token"] for v in extra.values()}), "copy token collision")
    used.update(v["token"] for v in extra.values())
    baseline = dict(source)
    rows = []
    for original in results:
        case = original["case"]
        ev = extra[case]
        require(
            ev["reader_sha256"] == programs["e3d-descriptor.exe"]
            and ev["points_sha256"] == programs["pml_points.exe"],
            "wrong copy readers",
        )
        validate_source(inputs / case, ev, baseline)
        row, _ = read_case(local(root / "copy-tty" / case), ev, pins, True, used, host)
        rows.append(row)
        if row["comparison"] == "DIFFERENT":
            break
        require(row["comparisons"] == original["comparisons"], "copy differs from in-place")
        baseline.update({f"{AMS}/{name}": cases[case]["databases"][k] for k, name in tty.DESIGN.items()})
    summary = dict(
        scope="ENTRY_TTY_ONLY",
        cases=[compact(row) for row in rows],
        not_run=list(cases)[len(rows) :],
        fields=sum(row["fields"] for row in rows),
        check_ce=sum(row["ce"] for row in rows),
        differences=sum(not f["matched"] for row in rows for f in row["comparisons"]),
        comparison=rows[-1]["comparison"],
        complete_sequence=len(rows) == len(cases),
    )
    check_batch(load(regular(root / "copy-tty" / "summary.json")), summary)
    require(
        not summary["complete_sequence"] or (summary["fields"], summary["check_ce"]) == (987, 35),
        "incomplete copy coverage",
    )
    return summary, rows


def verify(root, single=False):
    inputs = local(root / "input")
    cases, pins = cli.disk_inputs(inputs, "create" if single else None)
    source = load(regular(root / "baseline.json"))
    programs = load(regular(root / "programs.json"))
    require(
        set(programs) == {"e3d-write.exe", "e3d-descriptor.exe", "pml_points.exe"}
        and len(set(programs.values())) == 3
        and all(len(h) == 64 and all(c in "0123456789abcdef" for c in h) for h in programs.values()),
        "invalid managed program set",
    )
    for ev in cases.values():
        require(
            ev["reader_sha256"] == programs["e3d-descriptor.exe"]
            and ev["points_sha256"] == programs["pml_points.exe"],
            "wrong managed readers",
        )
    require(set(source) == set(INPUTS) and pins == snapshot_pins(source), "wrong write baseline")
    results, host = [], None
    current = dict(source)
    independent = None
    used = {v["token"] for v in cases.values()}
    for case, ev in cases.items():
        if case.endswith("-return"):
            require(
                all(ev["records"][ref] == fields for ref, fields in cases["create"]["records"].items()),
                "return did not restore original route",
            )
        require(ev.get("publication") == "in-place", "copy counted as main publication")
        if case == "tail-offset":
            independent = dict(current)
        validate_source(inputs / case, ev, current)
        current.update({f"{AMS}/{name}": ev["databases"][key] for key, name in tty.DESIGN.items()})
        folder = root / "tty" if single else root / "tty" / case
        row, host = read_case(local(folder), ev, pins, False, used, host)
        results.append(row)
        if row["comparison"] != "MATCH":
            break
    sample = None
    full_copy = not single and (root / "copy-input" / "create").exists()
    copy_rows = []
    complete = not single and len(results) == len(ORDER) and results[-1]["comparison"] == "MATCH"
    if full_copy and complete:
        copy_report, copy_rows = copy_sequence(root, cases, pins, source, programs, results, used, host)
    elif complete:
        copy, other = cli.disk_inputs(root / "copy-input", "tail-offset")
        extra = copy["tail-offset"]
        original = cases["tail-offset"]
        require(
            extra["reader_sha256"] == programs["e3d-descriptor.exe"]
            and extra["points_sha256"] == programs["pml_points.exe"],
            "wrong copy readers",
        )
        require(
            other == pins
            and extra["operation_id"] not in {v["operation_id"] for v in cases.values()}
            and extra["previous_hashes"] == cases["head-return"]["databases"]
            and extra["sessions"] == original["sessions"]
            and extra["records"] == original["records"],
            "copy from a different write state",
        )
        validate_source(root / "copy-input" / "tail-offset", extra, independent)
        require(extra["token"] not in used, "reused copy token")
        used.add(extra["token"])
        sample, _ = read_case(local(root / "copy-tty"), extra, pins, True, used, host)
        require(
            sample["comparison"] == "DIFFERENT"
            or sample["comparisons"] == next(v["comparisons"] for v in results if v["case"] == "tail-offset"),
            "copy readback differs from in-place",
        )
    cases_report = [compact(row) for row in results]
    bad = sum(len(c["mismatches"]) for c in cases_report)
    report = dict(
        format="ams-managed-tty/1",
        protocol=PROTOCOL,
        scope="ENTRY_TTY_ONLY",
        replay_allowed=False,
        g1_accepted=False,
        production_accepted=False,
        requested=list(cases),
        cases=cases_report,
        complete_sequence=not single and len(results) == len(ORDER),
        not_run=list(cases)[len(results) :],
        copy=compact(sample) if sample else None,
        fields=sum(row["fields"] for row in results),
        differences=bad,
        comparison="DIFFERENT" if bad else "MATCH",
        check_ce=sum(row["ce"] for row in results),
        sessions=2 * len(results),
    )
    if not single:
        check_batch(load(regular(root / "tty" / "summary.json")), report)
    require(
        not report["complete_sequence"] or report["fields"] == 987 and report["check_ce"] == 35,
        "unexpected full sequence coverage",
    )
    report["programs"] = programs
    report["copy_differences"] = len(report["copy"]["mismatches"]) if sample else None
    if full_copy:
        report["format"] = "ams-managed-tty/2"
        report["copy"] = copy_report if copy_rows else None
        report["copy_differences"] = copy_report["differences"] if copy_rows else None
    report["overall"] = "DIFFERENT" if bad or report["copy_differences"] else "MATCH"
    if (root / "summary.json").exists():
        require(
            canonical(load(regular(root / "summary.json"))) == canonical(report), "changed managed summary"
        )
    return report, results, copy_rows if full_copy else sample


def export(root, out, single=False):
    report, rows, sample = verify(root, single)
    cli.save(out / "summary.json", report)
    detail = dict(
        report, environment="project/5 · AMS /ALL · Design TTY", receipt_sha256=digest(out / "summary.json")
    )
    if isinstance(sample, list):
        if sample:
            copied = report["copy"]
            detail["extra"] = (
                f"副本独立核验：{len(sample)} 步，{copied['fields']} 项，"
                f"差异 {copied['differences']} 项，CHECK CE {copied['check_ce']} 次。"
            )
            rows = rows + [dict(r, case="副本 / " + r["case"]) for r in sample]
        sample = None
    if sample:
        detail["extra"] = (
            f"副本抽测另计：{sample['fields']} 项，差异 {report['copy_differences']} 项，CHECK CE {sample['ce']} 次。"
        )
    with (out / "index.html").open("x", encoding="utf8", newline="\n") as f:
        f.write(audit_html(detail, rows + ([sample] if sample else []), native=True))
    print(json.dumps({k: v for k, v in report.items() if k not in ("cases", "copy")}, ensure_ascii=False))
    return int(report["overall"] == "DIFFERENT")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--create-only", action="store_true")
    args = parser.parse_args()
    try:
        cli.safe_environment()
        return export(local(args.root), cli.fresh(args.out, args.root), args.create_only)
    except tty.ERRORS as error:
        parser.exit(2, f"BLOCKED: {error}\n")


if __name__ == "__main__":
    sys.exit(main())
