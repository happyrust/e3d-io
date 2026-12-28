"""Check a returned Design TTY capture against the local disk evidence, without starting E3D."""

from contextlib import contextmanager
import hashlib
import json
from pathlib import Path, PureWindowsPath
import re
import stat
import tempfile
import zipfile

from check_write_readiness import RUNTIMES, digest, regular
from pml_route import ORDER, compare, equal, macro, parse_log
from pml_snapshot import DBS, PROBE_FILES as SAMPLE_FILES
from write_evidence import SHA, load, obj, require
from write_g1_policy import PREFLIGHT, check_preflight
from write_runtime_evidence import check_launch

STAGE_INPUTS = (
    "launch.json",
    "states.json",
    "attributes.log",
    "tty.pid",
    "runtime.jsonl",
    "run.mac",
    "preflight-sha256.json",
)


def same(a, b):
    """Do not conflate true/1 or accept non-finite JSON in a returned report."""
    return json.dumps(a, sort_keys=True, allow_nan=False) == json.dumps(b, sort_keys=True, allow_nan=False)


def file_map(folder, names):
    return {name: digest(folder / name) for name in names}


def frozen_preflight(folder, runtime, runner, reader, writer, source):
    files = {name: regular(folder / name) for name in PREFLIGHT}
    hashes = file_map(folder, PREFLIGHT)
    pins = {"reader": reader, "writer": writer, "core": runtime["core.dll"], "core3d": runtime["Core3D.dll"]}
    token, originals = check_preflight(files, pins, runtime["des.exe"])
    require(
        SHA.fullmatch(runner) and load(files["preflight.json"])["runner_sha256"].lower() == runner.lower(),
        "launcher differs from independent review",
    )
    require(originals == [source[k] for k in SAMPLE_FILES], "wrong preflight sample")
    for row in load(files["inputs.json"]):
        windows_output(row["Path"])
    require(hashes == file_map(folder, PREFLIGHT), "preflight changed during inspection")
    return token, hashes


def keep_preflight(source, target, runtime, runner, reader, writer, sample):
    """Only the five evidence files. Never ship or copy the preflight project."""
    token, pins = frozen_preflight(source, runtime, runner, reader, writer, sample)
    target.mkdir()
    for name in PREFLIGHT:
        with (target / name).open("xb") as dest:
            dest.write(regular(source / name).read_bytes())
    require(pins == file_map(target, PREFLIGHT), "preflight changed while copying")
    return token, pins


def windows_output(value):
    # A historical path is text, not a local path to follow on the audit host.
    p = PureWindowsPath(value)
    require(
        p.is_absolute()
        and re.fullmatch("[D-Z]:", p.drive.upper())
        and ".." not in p.parts
        and all(":" not in v and v.rstrip(". ") == v for v in p.parts[1:]),
        "unsafe recorded output path",
    )
    return p


def check_host(host, runtime, runner):
    require(
        host["format"] == "e3d-g1-launch-check/1"
        and host["status"] == "INSPECTED"
        and host["native_started"] is False
        and host["native_preflight"] == "NOT_RUN"
        and host["licence_checked"] is False
        and host["production_accepted"] is False
        and host["isolation_verified"] is False
        and type(host["active_design_processes"]) is int
        and host["active_design_processes"] == 0
        and host["runtime_files"] == runtime
        and host["runner_sha256"] == runner.lower(),
        "wrong launch host, installation or launcher",
    )
    windows_output(host["report_archive"])
    windows_output(host["des_dump_folder"])


def check_program(out, case, token):
    text = regular(out / "run.mac").read_text(encoding="ascii")
    line, _, _ = text.partition("\n")
    match = re.fullmatch(
        r'ALPHA LOG "([D-Z]:/[A-Za-z0-9 _./-]+/e3dio-pml-[a-z0-9_]+/read-[a-f0-9]{32})/attributes.log" OVER',
        line,
    )
    require(
        match
        and windows_output(match[1]).name == "read-" + token
        and text == macro(case, token).replace("@DIR@", match[1]),
        "wrong recorded PML program",
    )


def checked_capture(out, evidence, token, runtime, runner, preflight):
    """Use raw bytes for both the live verdict and the independent return check."""
    pins = file_map(out, STAGE_INPUTS)
    check_host(load(regular(out / "launch.json")), runtime, runner)
    check_program(out, evidence["case"], token)
    pid, _ = check_launch(
        regular(out / "runtime.jsonl").read_bytes(),
        regular(out / "tty.pid").read_bytes(),
        runtime["core.dll"],
        runtime["Core3D.dll"],
        macro="run.mac",
    )
    require(load(regular(out / "preflight-sha256.json")) == preflight, "capture and preflight do not match")
    states = load(regular(out / "states.json"))
    require(same(states["before"], evidence["state"]), "wrong database before TTY")
    check_states(evidence, states["after"])
    response = verify_log(evidence, regular(out / "attributes.log").read_bytes(), token)
    require(
        pins == file_map(out, STAGE_INPUTS) and pins["attributes.log"] == response["log_sha256"],
        "capture changed during inspection",
    )
    response.update(
        inputs_sha256=pins,
        provenance="guarded-reopen",
        pid=pid,
        runner_sha256=runner.lower(),
        pml="PASS" if response["comparison"] == "MATCH" else "FAIL",
    )
    return response


def return_names(cases):
    names = {"return.json", "summary.json", *("preflight/" + k for k in PREFLIGHT)}
    names.update(f"{case}/{name}" for case in cases for name in (*STAGE_INPUTS, "result.json"))
    return names


def pack_return(folder, manifest):
    """Send data only. Never include a database, executable, or unrestricted console output."""
    path = folder / "return.zip"
    receipt_path = regular(folder / "return.json")
    pin = digest(receipt_path)
    require(same(manifest, load(receipt_path)), "different receipt before packing")
    files = {**manifest["files"], "return.json": pin}
    require(set(files) == return_names(manifest["cases"]), "unexpected file in return")
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, expected in files.items():
            data = regular(folder / name).read_bytes()
            require(hashlib.sha256(data).hexdigest() == expected, "capture changed before packing")
            archive.writestr(name, data)
    return pin


@contextmanager
def returned_files(folder, cases, expected_hash):
    """Only materialize known names in a fresh private directory. No extractall or commands."""
    if folder.is_dir():
        yield folder
        return
    require(regular(folder).stat().st_size <= 32 * 1024**2, "return archive too large")
    with zipfile.ZipFile(folder) as archive:
        entries = archive.infolist()
        allowed = return_names(cases)
        names = {item.filename for item in entries}
        require(
            len(entries) == len(names)
            and "return.json" in names
            and names <= allowed
            and sum(item.file_size for item in entries) <= 32 * 1024**2
            and all(
                item.filename == item.orig_filename
                and item.file_size <= 4 * 1024**2
                and not stat.S_ISLNK(item.external_attr >> 16)
                and not item.flag_bits & 1
                and item.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED)
                for item in entries
            ),
            "invalid files in return archive",
        )
        raw = archive.read("return.json")
        require(
            SHA.fullmatch(expected_hash) and hashlib.sha256(raw).hexdigest() == expected_hash.lower(),
            "return digest mismatch",
        )
        meta = json.loads(raw, object_pairs_hook=obj)
        actual = meta["cases"]
        require(
            type(actual) is list
            and actual == list(cases)[: len(actual)]
            and actual
            and names == return_names(actual),
            "missing or extra case data",
        )
        with tempfile.TemporaryDirectory(prefix="e3dio-return-") as tmp:
            directory = Path(tmp)
            for name in names:
                dest = directory / name
                dest.parent.mkdir(exist_ok=True)
                with dest.open("xb") as output:
                    output.write(archive.read(name))
            yield directory


def receipt(folder, cases, role, runner, writer, requested):
    """Use a closed list: no pathname from a received manifest is ever opened."""
    files = sorted(return_names(cases) - {"return.json"})
    return dict(
        format="ams-pml-return/1",
        environment=role,
        runner_sha256=runner.lower(),
        writer_sha256=writer,
        requested=list(requested),
        cases=list(cases),
        files=file_map(folder, files),
    )


def summarize(results):
    states = {row["pml"] for row in results}
    if states == {"NOT_RUN"}:
        verdict = "NOT_RUN"
    else:
        require(
            results
            and states <= {"PASS", "FAIL"}
            and all(
                r.get("provenance") == "guarded-reopen"
                and r.get("pid", 0) > 0
                and r["pml"]
                == (
                    "PASS"
                    if r["comparison"] == "MATCH" and all(v["matched"] for v in r["comparisons"])
                    else "FAIL"
                )
                for r in results
            ),
            "cannot score supplied or incomplete captures",
        )
        verdict = "FAIL" if "FAIL" in states else "PASS"
    return dict(
        format="ams-pml-batch/1",
        scope="LOCAL_ONLY",
        production_accepted=False,
        complete_sequence=tuple(r["case"] for r in results) == ORDER,
        cases=[
            dict(
                case=r["case"],
                sessions=r["sessions"],
                operation_id=r["operation_id"],
                fields=len(r["comparisons"]),
                mismatches=[v for v in r["comparisons"] if not v["matched"]],
                disk=r["disk"],
                pml=r["pml"],
            )
            for r in results
        ],
        pml=verdict,
        fields=sum(len(r["comparisons"]) for r in results),
    )


def audit_return(folder, evidence, source, role, runner, expected_hash, writer):
    """A match attests consistency of pinned evidence, not a new launch or a G1 verdict."""
    path = regular(folder / "return.json")
    require(SHA.fullmatch(expected_hash) and digest(path) == expected_hash.lower(), "return digest mismatch")
    require(SHA.fullmatch(runner) and role in RUNTIMES, "independent launcher review and environment required")
    runtime = RUNTIMES[role]
    data = load(path)
    requested = list(evidence)
    cases = data["cases"]
    require(
        isinstance(cases, list)
        and 0 < len(cases) <= len(requested)
        and cases == requested[: len(cases)]
        and data["requested"] == requested,
        "unexpected returned case order or scope",
    )
    # Only trusted case names may be used in file lookups.
    cases = requested[: len(cases)]
    manifest = receipt(folder, cases, role, runner, writer, requested)
    require(same(data, manifest), "return file, case, environment or version mismatch")
    first = evidence[cases[0]]
    require(
        runner.lower() not in (first["reader_sha256"], first["points_sha256"], writer),
        "reader or writer is not the guarded launcher",
    )
    pretoken, pins = frozen_preflight(
        folder / "preflight", runtime, runner, first["reader_sha256"], writer, source
    )
    tokens = {v["token"] for v in evidence.values()}
    require(pretoken not in tokens, "reused preflight token")
    tokens.add(pretoken)
    results = []
    for case in cases:
        ev = evidence[case]
        stage = folder / case
        require(
            ev["case"] == case
            and ev["reader_sha256"] == first["reader_sha256"]
            and ev["points_sha256"] == first["points_sha256"],
            "mismatched disk readers",
        )
        claimed = load(regular(stage / "result.json"))
        token = claimed["token"]
        require(re.fullmatch("[a-f0-9]{32}", token) and token not in tokens, "reused or invalid invocation")
        tokens.add(token)
        actual = checked_capture(stage, ev, token, runtime, runner, pins)
        require(same(claimed, actual), f"{case}: claimed fields differ from raw PML")
        require(not results or results[-1]["comparison"] == "MATCH", "capture continued after a difference")
        results.append(actual)
    require(
        len(results) == len(requested) or results[-1]["comparison"] == "DIFFERENT",
        "incomplete capture without a recorded difference",
    )
    require(same(load(regular(folder / "summary.json")), summarize(results)), "inconsistent returned summary")
    require(
        receipt(folder, cases, role, runner, writer, requested) == manifest
        and digest(path) == expected_hash.lower(),
        "return changed during inspection",
    )
    return results


def verify_log(evidence, raw, token):
    case = evidence["case"]
    expected = evidence["expected"]
    records = evidence["records"]
    details = evidence.get("session_details")
    require(isinstance(details, dict) and set(details) == set(DBS), "both committed sessions are required")
    observed = parse_log(raw, case, token, evidence["sessions"], details)
    checks = compare(expected, observed)
    for item in checks:
        field = item["field"]
        value = records[item["refno"]][field]
        item.update(disk=value, matched=item["matched"] and equal(value, item["actual"], field))
    return dict(
        format="equipment-pml/2",
        session_details=details,
        case=case,
        scope="LOCAL_ONLY",
        comparison="MATCH" if all(r["matched"] for r in checks) else "DIFFERENT",
        token=token,
        operation_id=evidence["operation_id"],
        sessions=evidence["sessions"],
        log_sha256=hashlib.sha256(raw).hexdigest(),
        disk=evidence.get("disk", "NOT_RUN"),
        comparisons=checks,
        pml="UNVERIFIED",
        provenance="supplied-log",
        production_accepted=False,
        replay_allowed=False,
    )


def check_states(evidence, after):
    require(set(after) == set(DBS), "incomplete post-read state")
    for k in DBS:
        a, b = evidence["state"][k], after[k]
        require(
            set(a) == set(b) == {"sha256_except_expng", "expng"}
            and SHA.fullmatch(a["sha256_except_expng"])
            and a["sha256_except_expng"] == b["sha256_except_expng"]
            and type(a["expng"]) is type(b["expng"]) is int
            and 0 <= a["expng"] <= b["expng"] < 2**32,
            f"PML changed database {k}",
        )
