"""Check one complete --nocapture publication test and its independent CLI results.

Use E3DIO_TEST_RECOVERY_CLI to capture each verify-recovery reply in the
same test process. This validates the software exercise only. A checked log
does not prove a physical power loss or an E3D handoff.
"""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path, PureWindowsPath
import re
import sys


# In order: marker, verified append, publication attempted, confirmed.
# The status, phase and both sets of flags are independent of the CLI output.
CUTS = {
    "prepared": ("not_committed", "0000", "0000"),
    "copying": ("not_committed", "0000", "0000"),
    "backup-primary": ("not_committed", "0000", "0000"),
    "backup-peer": ("not_committed", "0000", "0000"),
    "backed_up": ("not_committed", "0000", "0000"),
    "marked": ("not_committed", "1000", "1000"),
    "appended-primary": ("indeterminate", "1000", "1000"),
    "appended-peer": ("indeterminate", "1000", "1000"),
    "staged": ("not_committed", "1100", "1100"),
    "journal_tail-primary": ("indeterminate", None, None),
    "publishing-primary": ("not_committed", "1110", "1100"),
    "committed-primary": ("partial", "1110", "1100"),
    "published-primary": ("partial", "1111", "1100"),
    "journal_tail-peer": ("indeterminate", None, None),
    "publishing-peer": ("partial", "1111", "1110"),
    "committed-peer": ("indeterminate", "1111", "1110"),
    "published-peer": ("indeterminate", "1111", "1111"),
    "verified": ("indeterminate", "1111", "1111"),
    "cleared-primary": ("indeterminate", "0111", "1111"),
    "cleared-peer": ("verified", "0111", "0111"),
}
PREFIXED = {"prepared", "backed_up", "staged", "verified"}
RESTORED = {"backed_up", "marked", "staged", "publishing-primary", "committed-primary",
            "published-primary", "publishing-peer", "cleared-peer"}
FLAGS = ("pending_marker", "append_verified", "publication_attempted", "publication_confirmed")
MODES = {
    "change": ("project", "journal_format", "project/4", (8000, 7997)),
    "move": ("move", "format", "move-equipment/1", (7997, 8000)),
}


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def distinct(pairs):
    obj = {}
    for key, value in pairs:
        require(key not in obj, f"duplicate field {key}")
        obj[key] = value
    return obj


def normalize_completion(text, name, first):
    # In a single-threaded run libtest may write the test name before the
    # first event and the final "ok" on a separate line.
    prefix = rf"^test [\w:]+::{name} \.\.\. "
    starts = re.findall(prefix, text, re.MULTILINE)
    require(len(starts) == 1, "missing or mixed publication test")
    if re.search(prefix + rf"(?={first} )", text, re.MULTILINE):
        require(len(re.findall(r"(?m)^ok\r?$", text)) == 1, "missing or mixed serial completion")
        text = re.sub(prefix, "", text, count=1, flags=re.MULTILINE)
        text = re.sub(r"(?m)^ok(?=\r?$)", starts[0] + "ok", text, count=1)
    require(len(re.findall(r"(?m)^test result:", text)) == 1 and
            re.search(r"(?m)^test result: ok\. 1 passed; 0 failed; 0 ignored;", text) and
            re.search(prefix + r"ok\r?$", text, re.MULTILINE),
            "missing or mixed test completion")
    return text


def read_events(text):
    events = {name: {} for name in ("cli", "cut", "restored", "recovery", "full-project",
                                    "full-proof", "replacement")}
    text = normalize_completion(text, "interrupted_project_publication", "cli")
    for line in text.splitlines():
        kind = line.partition(" ")[0]
        if kind not in events:
            continue
        match = re.fullmatch(r"\S+ ([a-z0-9_/-]+): (.+)", line)
        require(match, f"malformed {kind} line")
        key, data = match.groups()
        require(key not in events[kind], f"duplicate {kind} {key}")
        events[kind][key] = json.loads(data, object_pairs_hook=distinct) if kind in ("cli", "full-proof") else data
    require(set(events["recovery"]) == MODES.keys() and
            all(v == "verified original backup set, damaged and overlapping copies refused"
                for v in events["recovery"].values()), "missing refusal evidence")
    return events


def check_row(row, dbno, flags, phase, mode, first, origins):
    require(type(row) is dict and type(row.get("dbno")) is int and row["dbno"] == dbno,
            f"participant {dbno} missing or out of order")
    require(all(row.get(k) is (flag == "1") for k, flag in zip(FLAGS, flags)),
            f"{dbno} publication or marker evidence differs")
    published = flags[2] == "1" and (flags[3] == "1" or
                phase == ("committed-primary" if first else "committed-peer"))
    state = "original" if mode == "change" else "not_published"
    if published:
        state = "published"
    elif phase == "bucket_synced" and first:
        require(row.get("page1_changed") is True, "bucket was not synchronized")
        state = "bucket_synced"
    elif flags[1] == "1":
        state = "staged"
    elif phase == "appended-peer" or (first and phase == "appended-primary"):
        state = "indeterminate"
    require(row.get("state") == state and row.get("old_head_visible") is (not published),
            f"{dbno} wrong state or visible head")
    require(type(row.get("session")) is int and row["session"] > 0 and
            type(row.get("bytes")) is int and row["bytes"] > 0 and
            type(row.get("page1_changed")) is bool and
            re.fullmatch("[0-9a-f]{64}", str(row.get("sha256", ""))), f"{dbno} missing file evidence")
    if phase == "prepared":
        origins.setdefault(dbno, (row["session"], row["bytes"], row["sha256"]))
    session, size, digest = origins[dbno]
    require(row["session"] == session + int(published), f"{dbno} wrong session")
    if state in ("original", "not_published"):
        require((row["bytes"], row["sha256"]) == (size, digest) and not row["page1_changed"],
                f"{dbno} original changed")
    else:
        require(row["bytes"] > size and row["sha256"] != digest, f"{dbno} missing append")


def is_digest(value):
    return type(value) is str and re.fullmatch("[0-9a-f]{64}", value)


def check_restorations(events, origins, counts, manifest_sha256):
    keys = {f"{mode}/published-primary" for mode in MODES}
    require(events["full-proof"].keys() == events["replacement"].keys() == keys,
            "missing or unexpected restore receipts or replacement tests")
    seen = set()
    for mode, (_, _, _, dbnos) in MODES.items():
        key = f"{mode}/published-primary"
        victim = "SCB/scb000/scbcom" if mode == "change" else "restore.json"
        require(events["replacement"][key] == f"{victim} unconfirmed, output retained",
                f"{key} missing post-publication refusal")
        proof = events["full-proof"][key]
        require(type(proof) is dict and is_digest(proof.get("manifest_sha256")),
                f"{key} missing recovered manifest")
        if manifest_sha256 is None:
            manifest_sha256 = proof["manifest_sha256"]
        require(proof["manifest_sha256"] == manifest_sha256, f"{key} different project manifest")
        rec = proof.get("receipt")
        require(type(rec) is dict and rec.get("format") == "project-restore/1"
                and rec.get("status") == "restored_project" and rec.get("source_status") == "partial"
                and rec.get("operation_id") == events["cli"][key]["operation_id"]
                and type(rec.get("files")) is int and rec["files"] == counts[mode]
                and rec.get("replay_allowed") is False, f"{key} wrong restore receipt")
        for name in ("plan_sha256", "journal_sha256"):
            value = rec.get(name)
            require(is_digest(value) and value not in seen, f"{key} missing or reused {name}")
            seen.add(value)
        rows = rec.get("databases")
        require(type(rows) is list and len(rows) == len(dbnos), f"{key} missing restored databases")
        for row, dbno in zip(rows, dbnos):
            require(type(row) is dict and all(type(row.get(k)) is int and row[k] > 0
                    for k in ("session", "dbno", "bytes", "page")) and row["dbno"] == dbno
                    and (row["session"], row["bytes"], row.get("sha256")) == origins[dbno],
                    f"{key} wrong preimage for {dbno}")
            path = PureWindowsPath(row.get("file", ""))
            require(not path.anchor and ".." not in path.parts and path.name.lower() == f"ams{dbno}_0001",
                    f"{key} invalid participant path")
    return manifest_sha256



def verify_storage(text, origins, operations):
    """Check returned IO failures separately from process exits on the same files."""
    name = "publication_storage_faults"
    text = normalize_completion(text, name, "storage-fault")
    events = {}
    for line in text.splitlines():
        if not line.startswith("storage-fault"):
            continue
        match = re.fullmatch(r"storage-fault ([a-z/-]+): (.+)", line)
        require(match, "malformed storage fault")
        key, record = match.groups()
        require(key not in events, f"duplicate storage fault {key}")
        events[key] = json.loads(record, object_pairs_hook=distinct)
    outcomes = Counter()
    restored = 0
    journals = set()
    for mode, (_, field, version, dbnos) in MODES.items():
        for event in ("append-sync", "descriptor-short", "descriptor-sync"):
            for slot, role in enumerate(("primary", "peer")):
                cut = f"io-{event}-{role}"
                key = f"{mode}/{cut}"
                obj = events.pop(key, None)
                require(type(obj) is dict, f"missing storage fault {key}")
                fault, report = obj.get("fault"), obj.get("readback")
                require(type(fault) is dict and fault.get("fault") == cut
                        and type(fault.get("dbno")) is int and fault["dbno"] == dbnos[slot]
                        and fault.get("status") == "indeterminate", f"wrong failure {key}")
                reason, journal = fault.get("reason"), fault.get("journal_sha256")
                require(type(reason) is str and is_digest(journal) and journal not in journals,
                        f"missing or repeated journal {key}")
                journals.add(journal)
                if event == "descriptor-short":
                    require("write zero" in reason or "failed to write whole buffer" in reason,
                            f"missing short write {key}")
                else:
                    require("injected sync failure" in reason, f"missing sync error {key}")
                # The two pinned operations update the session pointer in the
                # first half of page zero. A half write can expose the new head.
                published = 0 if event == "append-sync" else slot + 1
                status = ("not_committed", "partial", "indeterminate")[published]
                require(type(report) is dict and report.get(field) == version
                        and report.get("status") == status and report.get("finalised") is False
                        and report.get("replay_allowed") is False and obj.get("restored") is (published != 2),
                        f"wrong recovery decision {key}")
                operation = report.get("operation_id")
                require(type(operation) is str and operation.strip() and operation not in operations,
                        f"missing or reused operation {key}")
                operations.add(operation)
                rows, prior = report.get("databases"), obj.get("originals")
                require(type(rows) is list and type(prior) is list and len(rows) == len(prior) == 2,
                        f"wrong storage participants {key}")
                for i, dbno in enumerate(dbnos):
                    session, _, digest = origins[dbno]
                    require(prior[i] == dict(dbno=dbno, session=session, sha256=digest)
                            and type(prior[i]["dbno"]) is int and type(prior[i]["session"]) is int,
                            f"wrong storage preimage {key}")
                    flags = "1111" if i + 1 < published else "1110" if i < published else "1000"
                    check_row(rows[i], dbno, flags, f"committed-{role}", mode, i == 0, origins)
                    require(rows[i]["page1_changed"] is False, f"unexpected bucket update {key}")
                outcomes[status] += 1
                restored += int(obj["restored"])
    require(not events, "unexpected storage fault")
    return {"cases": sum(outcomes.values()), "outcomes": dict(outcomes), "restored_pairs": restored}


# Each project/5 cut is run in a fresh project with the same two preimages
# as the change suite. Do not derive expected publication state from the log.
MANAGED = {
    "pipe/backup-primary": "backup-primary",
    "reconnect/marker-primary": "marker-primary",
    "branch/appended-primary": "appended-primary",
    "pipe/project_staged": "staged",
    "pipe/bucket_synced": "bucket_synced",
    "reconnect/journal_tail-peer": "journal_tail-peer",
    "branch/committed-primary": "committed-primary",
    "pipe/published-primary": "published-primary",
    "reconnect/publishing-peer": "publishing-peer",
    "reconnect/committed-peer": "committed-peer",
    "branch/published-peer": "published-peer",
    "pipe/project_verified": "verified",
    "reconnect/cleared-primary": "cleared-primary",
    "branch/cleared-peer": "cleared-peer",
    "branch/io-append-sync-peer": "append-rollback",
    "reconnect/io-descriptor-short-peer": "committed-peer",
    "reconnect/io-descriptor-sync-primary": "primary-only",
    "reconnect/io-descriptor-sync-peer": "committed-peer",
    "copy/exit": "unconfirmed-copy",
    "copy/replacement": "unconfirmed-copy",
}
MANAGED_CUTS = {
    **CUTS,
    "marker-primary": ("not_committed", "1000", "0000"),
    "bucket_synced": ("not_committed", "1110", "1100"),
    "append-rollback": ("not_committed", "1000", "1000"),
    "primary-only": ("partial", "1110", "1000"),
    "unconfirmed-copy": ("indeterminate", "0111", "0111"),
}


def verify_managed(text, origins, operations):
    """Validate the complete managed run, not a hand-picked subset of successful saves."""
    text = normalize_completion(text, "interrupted_managed_connections", "managed-cut")
    cases, journals = {}, set()
    for line in text.splitlines():
        if not line.startswith("managed-cut"):
            continue
        match = re.fullmatch(r"managed-cut ([a-z_/-]+): (.+)", line)
        require(match, "malformed managed cut")
        key, data = match.groups()
        require(key in MANAGED and key not in cases, f"unknown or repeated managed cut {key}")
        phase = MANAGED[key]
        status, primary, peer = MANAGED_CUTS[phase]
        event = json.loads(data, object_pairs_hook=distinct)
        restored = status != "indeterminate" and phase != "backup-primary"
        require(type(event) is dict and event.get("status") == status
                and event.get("replay_allowed") is False and event.get("restored") is restored
                and event.get("full_project") is (phase == "published-primary"),
                f"unexpected recovery decision for {key}")
        op, journal = event.get("operation_id"), event.get("journal_sha256")
        require(type(op) is str and op.strip() and op not in operations
                and is_digest(journal) and journal not in journals, f"invalid or reused receipt {key}")
        journals.add(journal)
        operations.add(op)
        rows = event.get("databases")
        if primary is None:
            require("databases" in event and rows is None, f"untrusted truncated journal {key}")
        else:
            require(type(rows) is list and len(rows) == 2, f"missing managed participants {key}")
            for i, (dbno, flags) in enumerate(zip((8000, 7997), (primary, peer))):
                actual = "committed-primary" if phase == "primary-only" else phase
                check_row(rows[i], dbno, flags, actual, "change", i == 0, origins)
        cases[key] = event
    require(cases.keys() == MANAGED.keys(), "missing managed cut")
    return {"cuts": len(cases), "outcomes": dict(Counter(r["status"] for r in cases.values())),
            "restored_pairs": sum(r["restored"] for r in cases.values()), "cases": cases}


def verify(text, *, project_files=None, manifest_sha256=None, storage_log=None, managed_log=None):
    events = read_events(text)
    expected = {}
    for mode, (prefix, _, _, _) in MODES.items():
        for phase in CUTS:
            stop = f"{prefix}_{phase}" if phase in PREFIXED else phase
            expected[f"{mode}/{stop}"] = (mode, phase)
    for name in ("cut", "cli"):
        require(events[name].keys() == expected.keys(), f"incomplete or extra {name} events")
    require(events["restored"] == {k: "both old sessions verified" for k, (_, phase)
                                   in expected.items() if phase in RESTORED},
            "unexpected or missing recovery")
    operations = set()
    origins = {}
    cases = {}
    for key, (mode, phase) in expected.items():
        _, field, version, dbnos = MODES[mode]
        status, primary, peer = CUTS[phase]
        obj = events["cli"][key]
        require(type(obj) is dict and obj.get("status") == events["cut"][key] == status
                and obj.get("replay_allowed") is False, f"{key} outcome or replay differs")
        if primary is None:
            require("incomplete journal tail" in obj.get("reason", "") and "databases" not in obj,
                    f"{key} invalid short journal diagnosis")
        else:
            op = obj.get("operation_id")
            require(obj.get(field) == version and type(op) is str and op and op not in operations,
                    f"{key} wrong journal or reused operation")
            operations.add(op)
            rows = obj.get("databases")
            require(type(rows) is list and len(rows) == 2, f"{key} participants missing")
            for i, flags in enumerate((primary, peer)):
                check_row(rows[i], dbnos[i], flags, phase, mode, i == 0, origins)
        cases[key] = {"status": status, "restored": key in events["restored"]}
    report = {"format": "e3d-write-interruption/1", "status": "PASS", "cuts": len(cases),
              "outcomes": dict(Counter(r["status"] for r in cases.values())),
              "restored_pairs": len(events["restored"]), "replay_allowed": False, "cases": cases}
    if storage_log is not None:
        report["storage_faults"] = verify_storage(storage_log, origins, operations)
    if managed_log is not None:
        report["managed"] = verify_managed(managed_log, origins, operations)
    full = events["full-project"]
    strict = (project_files is not None or manifest_sha256 is not None
              or events["full-proof"] or events["replacement"])
    if full or strict:
        require(full.keys() == {f"{mode}/published-primary" for mode in MODES},
                "missing or unexpected full project restoration")
        counts = {}
        for mode in MODES:
            detail = full[f"{mode}/published-primary"]
            match = re.fullmatch(r"([1-9][0-9]*) files match, source unchanged", detail)
            require(match, "unverified full project restoration")
            counts[mode] = int(match[1])
        require(len(set(counts.values())) == 1, "different restored project sizes")
        if project_files is not None:
            require(type(project_files) is int and project_files in counts.values(),
                    "restored project differs from the pinned file count")
        if strict:
            report["manifest_sha256"] = check_restorations(events, origins, counts, manifest_sha256)
            report["full_projects"] = counts
        else:
            report["legacy_file_counts"] = counts
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--project-files", type=int,
                        help="require full recovery for both operations with this file count")
    parser.add_argument("--project-manifest", type=Path,
                        help="pin the pre-operation map of relative paths to file SHA-256 digests")
    parser.add_argument("--storage-log", type=Path,
                        help="require the separate 12-case returned IO failure test on the same preimages")
    parser.add_argument("--managed-log", type=Path,
                        help="also require all project/5 interruption and copy publication cases")
    args = parser.parse_args()
    try:
        data = args.log.read_bytes()
        digest = None
        count = args.project_files
        if args.project_manifest:
            pins = json.loads(args.project_manifest.read_text(encoding="utf-8-sig"), object_pairs_hook=distinct)
            require(type(pins) is dict and pins and all(is_digest(h) for h in pins.values()),
                    "invalid pre-operation file manifest")
            require(count is None or count == len(pins), "manifest count differs")
            count = len(pins)
            canonical = json.dumps(pins, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
            digest = hashlib.sha256(canonical.encode()).hexdigest()
        faults = args.storage_log.read_bytes() if args.storage_log else None
        managed = args.managed_log.read_bytes() if args.managed_log else None
        report = verify(data.decode("utf-8-sig"), project_files=count, manifest_sha256=digest,
                        storage_log=faults.decode("utf-8-sig") if faults is not None else None,
                        managed_log=managed.decode("utf-8-sig") if managed is not None else None)
        if managed is not None:
            report["managed"]["log_sha256"] = hashlib.sha256(managed).hexdigest()
        if faults is not None:
            report["storage_faults"]["log_sha256"] = hashlib.sha256(faults).hexdigest()
        report["log_sha256"] = hashlib.sha256(data).hexdigest()
        print(json.dumps(report, indent=2))
    except (OSError, TypeError, ValueError) as exc:
        print(f"recovery check failed: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
