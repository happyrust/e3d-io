"""Summarize the write evidence without treating old captures as new native runs.

All input files must be explicitly listed in the run manifest.  A missing
case, mismatched digest or incomplete comparison blocks publication.
"""
from __future__ import annotations

import argparse
import hashlib
import html
from itertools import zip_longest
import json
import ntpath
import posixpath
from pathlib import Path
import re
import sys
import os

SCOPES = ("session", "page0", "base", "elements", "record", "table", "page1")
STATES = ("PASS", "FAIL", "BLOCKED", "NOT_RUN", "NOT_APPLICABLE")
PINS = ("writer", "reader", "schema", "inputs", "core", "core3d", "exemptions")
SHA = re.compile("[0-9a-fA-F]{64}")
RULES = Path(__file__).with_name("parity_exempt.tsv")
RULES_SHA256 = "aac8486a376eb5e716969314df6f3c59768eda7752417e299a2b0507ea11ef2f"


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def reference_dbno(value):
    require(isinstance(value, str) and re.fullmatch(r"[1-9]\d{0,9}/(?:0|[1-9]\d{0,9})", value, re.ASCII),
            f"invalid change reference {value!r}")
    a, b = map(int, value.split("/"))
    db = (a & 0x1fff) | ((a >> 13) & 0x3e000)
    require(0 < a <= 0xffffffff and b < 0x80000000 and db > 0, "bad change reference words")
    return db


def obj(pairs):
    out = {}
    for key, value in pairs:
        require(key not in out, f"duplicate JSON field {key}")
        out[key] = value
    return out


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=obj)


def pinned_file(root, meta):
    path = Path(meta["file"])
    require(not path.is_absolute() and not path.drive and ".." not in path.parts, "unsafe evidence path")
    raw = root / path
    resolved = raw.resolve(strict=True)
    require(resolved == raw and resolved.is_relative_to(root) and resolved.is_file(), "invalid evidence file")
    require(SHA.fullmatch(meta["sha256"]), "invalid evidence digest")
    with resolved.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    require(digest == meta["sha256"].lower(), f"digest mismatch {path}")
    return resolved


def baseline(directory):
    """Recount the frozen 93-case matrix. Never classify this as a fresh run."""
    rows = []
    for path in sorted(directory.glob("*.json")):
        family = load(path)
        require(family["schema"] == "e3dio-parity-matrix/v1" and family["mode"] == "live", "bad matrix header")
        require(family["source_sha256_before"] == family["source_sha256_after"], "input changed")
        for case in family["cases"]:
            name = path.stem + "/" + case["case"]
            result = case["result"]
            require(result in ("PASS", "REFUSED", "FAIL"), f"unjudged {name}")
            if result == "PASS":
                check_scopes(case["scopes"], name)
                require(not any(s["unexempted"] for s in case["scopes"].values()), f"unreported diff {name}")
            rows.append((name, result))
    expected = {"attrs": 17, "branch": 6, "create": 24, "references": 19, "smoke": 5,
                "structure": 9, "text-format0": 5, "text": 8}
    require(len(rows) == len({k for k, _ in rows}) == sum(expected.values()), "duplicate or missing baseline cases")
    for key, count in expected.items():
        require(sum(k.startswith(key + "/") for k, _ in rows) == count, f"wrong case count {key}")
    return {"origin": "historical", "results": dict(rows)}


def check_scopes(scopes, name):
    require(set(scopes) == set(SCOPES), f"missing or unknown comparison domain {name}")
    for scope in scopes.values():
        n, bad = scope["diffs"], scope["unexempted"]
        require(type(n) is int and type(bad) is int and 0 <= bad <= n, f"inconsistent counts {name}")


def input_pair(evidence, key):
    """Compare recorded paths lexically. Never open paths from a captured report."""
    pair = []
    for field in ("input_a", "input_b"):
        path = evidence.get(field)
        require(isinstance(path, str) and path.strip(), f"missing input {key}")
        # Accept captures transported between Windows and Unix hosts.
        if "\\" in path or ntpath.splitdrive(path)[0]:
            path = ntpath.normcase(ntpath.normpath(path)).removeprefix("\\\\?\\")
        else:
            path = posixpath.normpath(path)
        pair.append(path)
    require(pair[0] != pair[1], f"identical comparison inputs {key}")
    return tuple(sorted(pair))


def frozen_exemptions():
    raw = RULES.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == RULES_SHA256, "changed release exemptions")
    rules = {scope: set() for scope in SCOPES}
    for line in raw.decode("utf-8-sig").splitlines():
        if line and not line.startswith("#"):
            name, word, _ = line.split("\t", 2)
            rules[name].add(word)
    return rules


def check_word_exemptions(evidence, name, detail, scope, rules, key):
    words = [d["word"] for d in detail["diffs"]]
    bad = detail["unexempted"]
    require(isinstance(bad, list) and len(bad) == scope["unexempted"]
            and all(type(i) is int and 0 <= i < 512 for i in words + bad)
            and len(words) == len(set(words)) and len(bad) == len(set(bad))
            and set(bad) <= set(words), f"invalid {name} word list {key}")
    roots = detail.get("table_root_page", [])
    require(isinstance(roots, list) and len(roots) == scope.get("table_root_page", 0)
            and (name == "session" or not roots), f"invalid {name} root count {key}")
    implicit = set()
    for row in roots:
        word, table = row["word"], row["table"]
        require(type(word) is int and word in words and word not in implicit,
                f"invalid session root {key}")
        if table == "INDEX":
            require(word == 7 and evidence["content"]["elements"]["diff_count"] == 0,
                    f"invalid index root {key}")
        else:
            # Session table directory at byte 0x320 contains three-word entries.
            require(word >= 201 and (word - 201) % 3 == 0 and any(
                t["table"] == table and t["diffs"] == 0
                and type(t["entries_a"]) is int and t["entries_a"] == t["entries_b"]
                for t in evidence["content"]["table"]["compared"]
            ), f"unverified table root {key}")
        implicit.add(word)
    # Reporting additional unexempted differences is conservative. Removing
    # a difference requires a frozen rule or a verified table relocation.
    require(not implicit.intersection(bad)
            and all(str(i) in rules[name] or i in implicit or i in bad for i in words),
            f"unapproved {name} exemption {key}")


def check_key_exemptions(name, detail, rules, key):
    bad = 0
    for row in detail["diffs"]:
        require(type(row.get("exempt")) is bool, f"missing {name} exemption flag {key}")
        if not row["exempt"]:
            bad += 1
            continue
        if name == "record":
            attr = row["key"]
            allowed = attr in rules or f"{row['noun']}/{attr}" in rules
        else:
            a, b, table = row.get("a"), row.get("b"), row["table"]
            require(row.get("kind") == "value" and isinstance(a, list) and isinstance(b, list),
                    f"invalid table exemption {key}")
            changed = [f"{table}:value:{i}" for i, (x, y) in enumerate(zip_longest(a, b)) if x != y]
            allowed = changed and all(
                part in rules or f"{part}@{row.get('element_noun')}" in rules for part in changed
            )
        require(allowed, f"unapproved {name} exemption {key}")
    require(bad == detail["unexempted_count"], f"contradictory {name} exemption count {key}")


def check_table_totals(detail, key, required=()):
    """Reconcile each walked table with the multiset diff produced by compare_entries."""
    rows = detail["compared"]
    untouched = detail.get("untouched", 0)
    require(isinstance(rows, list) and type(untouched) is int and untouched >= 0,
            f"missing table counts {key}")
    by_table = {}
    for row in rows:
        name = row["table"]
        n, bad = row["diffs"], row["unexempted"]
        require(isinstance(name, str) and name and name not in by_table
                and type(n) is int and type(bad) is int and 0 <= bad <= n,
                f"invalid table counts {key}")
        by_table[name] = []
    for diff in detail["diffs"]:
        require(diff["table"] in by_table, f"unlisted table difference {key}")
        by_table[diff["table"]].append(diff)
    for row in rows:
        name = row["table"]
        diffs = by_table[name]
        require(len(diffs) == row["diffs"]
                and sum(not d["exempt"] for d in diffs) == row["unexempted"],
                f"contradictory table totals {key}")
        a, b = row["entries_a"], row["entries_b"]
        require(all(x is None or (type(x) is int and x >= 0) for x in (a, b))
                and (a is not None or b is not None), f"invalid cardinality {name} {key}")
        if a is None or b is None:
            kind = "table_only_a" if b is None else "table_only_b"
            require(len(diffs) == 1 and diffs[0]["kind"] == kind
                    and diffs[0].get("a") is None and diffs[0].get("b") is None,
                    f"invalid table presence {name} {key}")
            continue
        kinds = [d["kind"] for d in diffs]
        if "shape" in kinds:
            require(kinds == ["shape"] and a > 0 and b > 0,
                    f"unexpected shape comparison {name} {key}")
            continue
        for d in diffs:
            kind = d["kind"]
            require(kind in ("only_a", "only_b", "value")
                    and all(isinstance(d.get(side), list) if kind in ("value", "only_" + side)
                            else d.get(side) is None for side in ("a", "b")),
                    f"invalid entry difference {name} {key}")
        # A value replacement consumes one entry on each side. Duplicates
        # are counted individually, including repeated reference-array keys.
        common = a - kinds.count("only_a")
        require(common == b - kinds.count("only_b") and common >= kinds.count("value"),
                f"contradictory table cardinality {name} {key}")

    mandatory = set(required)
    if key.lower().split("/")[0] in ("move", "equipment-move", "project-move"):
        mandatory.update(("CLAIM", "SPAMAP"))
    for table in sorted(mandatory):
        require(table in by_table, f"missing required table {table} {key}")


def check_base_detail(detail, scope, key):
    claims = detail["base_writer_claim"]
    claimed = detail["writer_claims"]
    remaining = detail["first_unexempted_pages"]
    require(type(claims) is int and type(scope["base_writer_claim"]) is int
            and isinstance(claimed, list) and isinstance(remaining, list)
            and claims == scope["base_writer_claim"] == len(claimed)
            and detail["diff_count"] == detail["unexempted_count"] + claims
            and len(remaining) == min(32, detail["unexempted_count"]),
            f"invalid base comparison {key}")
    pages = list(remaining)
    for change in claimed:
        require(change["kind"] in ("claim_owner", "claim_link", "last_page")
                and isinstance(change["words"], list) and change["words"],
                f"missing base claim evidence {key}")
        pages.append(change["page"])
    require(all(type(p) is int and p >= 2 for p in pages)
            and len(pages) == len(set(pages)), f"invalid base pages {key}")


def strict_result(evidence, session, key, required=()):
    """Check every reported domain, including raw totals and the pinned business session."""
    require(type(session) is int and session > 0, f"missing session {key}")
    require(all(type(evidence[k]) is int and evidence[k] == session for k in ("session_a", "session_b")),
            f"session drift {key}")
    input_pair(evidence, key)
    rules = frozen_exemptions()
    summary = evidence["summary"]
    scopes = summary["scopes"]
    check_scopes(scopes, key)
    for name in SCOPES:
        detail = evidence[name] if name in ("session", "page0") else evidence["content"][name]
        if name in ("session", "page0"):
            for field in ("diffs", "unexempted"):
                require(isinstance(detail[field], list) and len(detail[field]) == scopes[name][field],
                        f"inconsistent header comparison detail {name} {key}")
            check_word_exemptions(evidence, name, detail, scopes[name], rules, key)
            continue
        for count, expected in (("diff_count", "diffs"), ("unexempted_count", "unexempted")):
            require(type(detail[count]) is int and detail[count] == scopes[name][expected],
                    f"missing or contradictory {name} detail for {key}")
        if name != "base":
            require(isinstance(detail["diffs"], list) and len(detail["diffs"]) == detail["diff_count"],
                    f"truncated {name} comparison for {key}")
        if name in ("record", "table"):
            check_key_exemptions(name, detail, rules[name], key)
            if name == "table":
                # A moved CLAIM root (session word 9) cannot have been
                # skipped as an untouched shared tree, even for legacy cases.
                mandatory = set(required)
                if any(d["word"] == 9 for d in evidence["session"]["diffs"]):
                    mandatory.add("CLAIM")
                check_table_totals(detail, key, mandatory)
        elif name == "elements":
            require(detail["unexempted_count"] == detail["diff_count"],
                    f"element changes cannot be exempted {key}")
        elif name == "base":
            check_base_detail(detail, scopes[name], key)
        elif name == "page1":
            check_word_exemptions(evidence, name, detail, scopes[name], rules, key)
    passed = not any(s["unexempted"] for s in scopes.values())
    require(summary["pass"] is passed, f"contradictory verdict {key}")
    return passed


def document_hash(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False,
                                     separators=(",", ":")).encode()).hexdigest()


def identity(doc):
    # Preserve the identity of pre-policy bundles while binding every declared exception.
    fixed = {key: doc[key] for key in ("format", "commit", "source_sha256", "pins", "expected")}
    for field in ("required_tables", "not_applicable", "g1_environment"):
        if field in doc:
            fixed[field] = doc[field]
    return document_hash(fixed)


def has_comparison(row, doc):
    if row.get("status") == "PASS":
        return True
    if row.get("status") != "FAIL" or "g1_environment" not in doc:
        return False
    if row["case"].startswith(("change/", "reconnect/", "reorient/")):
        return True
    # Legacy bare failures never pass. Any cited capture still requires a full audit.
    return bool({"comparison", "runtime_log", "pid_file", "x5_sha256", "x5_create_sha256",
                 "move_sha256", "first_save_sha256", "change_sha256", "route_sha256"} & row.keys())


def check_native(row, doc):
    if has_comparison(row, doc):
        require(row.get("origin") == "current" and row.get("runtime") == {
            n: doc["pins"][n]["sha256"] for n in ("core", "core3d")
        }, "loaded runtime does not match the candidate")
        require(row.get("candidate") == doc["candidate"], "missing candidate on native evidence")
        require(row.get("commit") == doc["commit"] and row.get("pins") == {
            n: p["sha256"] for n, p in doc["pins"].items()
        }, "native evidence must supply the original commit and pins")


def case_policy(doc):
    """Validate case requirements before materializing or reading a candidate."""
    expected = doc["expected"]
    require(isinstance(expected, list) and expected and all(isinstance(x, str) and x.strip() for x in expected), "empty case set")
    require(len(set(expected)) == len(expected), "duplicate expected case")
    exclusions = doc.get("not_applicable", {})
    required = doc.get("required_tables", {})
    require(isinstance(exclusions, dict) and set(exclusions) <= set(expected)
            and all(isinstance(b, str) and b.strip() for b in exclusions.values()),
            "invalid frozen exclusions")
    require(isinstance(required, dict) and set(required) <= set(expected)
            and all(isinstance(names, list) and names
                    and all(isinstance(n, str) and n.strip() == n and n for n in names)
                    and len(set(names)) == len(names) for names in required.values()),
            "invalid required tables")
    require(not set(required).intersection(exclusions), "conflicting case policy")
    return expected, exclusions, required


def report(manifest, *, require_candidate=False):
    return audit_manifest(manifest, require_candidate=require_candidate)[0]


def audit_manifest(manifest, *, require_candidate=False, paired=None):
    """Use the same verified rows for the generic report and the scenario checks."""
    root = manifest.resolve(strict=True).parent
    doc = load(manifest)
    require(isinstance(doc, dict) and isinstance(doc.get("results"), list), "invalid manifest")
    require(doc["format"] == "e3d-write-evidence/1", "unsupported manifest")
    candidate = require_candidate or "candidate" in doc or "source_sha256" in doc
    if candidate:
        require(isinstance(doc.get("source_sha256"), str) and SHA.fullmatch(doc["source_sha256"])
                and doc.get("candidate") == identity(doc), "candidate identity mismatch")
        require(doc["pins"]["exemptions"]["sha256"] == RULES_SHA256, "unexpected comparison rules")
    require(re.fullmatch("[0-9a-f]{40}", doc["commit"]), "invalid commit")
    require(set(doc["pins"]) == set(PINS), "missing build or input identity")
    for item in doc["pins"].values():
        pinned_file(root, item)
    expected, exclusions, required = case_policy(doc)
    cases = {}
    comparison_paths = set()
    captures = set()
    seen = set()
    claims = []
    for spec in doc["results"]:
        path = pinned_file(root, spec)
        require(path not in seen, "repeated result file")
        seen.add(path)
        record = load(path)
        if candidate:
            require(record.get("candidate") == doc["candidate"], "foreign candidate")
            check_native(record, doc)
        else:
            require("candidate" not in record and "runtime" not in record, "missing candidate identity")
        key = record["case"]
        require(key in expected and key not in cases, f"duplicate or unexpected result {key}")
        require(record["commit"] == doc["commit"], f"wrong revision {key}")
        require(record["pins"] == {n: p["sha256"] for n, p in doc["pins"].items()}, f"wrong build {key}")
        status = record["status"]
        require(status in STATES, f"invalid status {key}")
        require(record["origin"] in ("current", "historical"), f"unknown provenance {key}")
        if status == "NOT_APPLICABLE":
            require(record["origin"] == "current" and key in exclusions
                    and record.get("basis") == exclusions[key],
                    f"missing or unapproved inapplicability justification {key}")
        if has_comparison(record, doc):
            require(record["origin"] == "current", f"historical result cannot pass {key}")
            require(type(record["session"]) is int and record["session"] > 0, f"missing session {key}")
            if status == "PASS":
                require(all(record[k] is True for k in ("rust", "native_read", "native_resume", "engineering")),
                        f"incomplete acceptance {key}")
            comparison = pinned_file(root, record["comparison"])
            require(comparison not in comparison_paths, f"comparison reused by {key}")
            comparison_paths.add(comparison)
            require(doc["pins"]["exemptions"]["sha256"].lower() == RULES_SHA256,
                    f"wrong exemption table {key}")
            evidence = load(comparison)
            if "g1_environment" in doc:
                claims.append((record, evidence))
            capture = (record["session"], input_pair(evidence, key))
            # The G1 verifier separately checks the complete batch, including
            # the token, input inventory and both original extracts per round.
            if "x5_create_sha256" in record and "g1_environment" in doc:
                require(key.startswith(f"x5/{doc['g1_environment']}/create/"), "unexpected X5 round")
            else:
                require(capture not in captures, f"comparison reused by {key}")
                captures.add(capture)
            if not strict_result(evidence, record["session"], key, required.get(key, ())):
                status = "FAIL"
        cases[key] = status
    # A G1 result must be admissible before the append-only recorder can
    # consume its slot. The paired audit adds checks across environments.
    checked = None
    if "g1_environment" in doc:
        require(candidate, "G1 requires a frozen candidate")
        from write_g1_policy import check_manifest
        checked = check_manifest(root, doc, claims, paired=paired)
        for key in checked.diagnostics:
            cases[key] = "FAIL"
    elif any(status == "PASS" and re.match(
            r"^(?:x5|move|reconnect|reorient|change)/(?:primary|secondary)/", key)
            for key, status in cases.items()):
        # Old unlabelled manifests can describe missing runs, but their
        # comparisons cannot qualify as new G1 evidence.
        raise ValueError("missing G1 environment on a native comparison")
    for key in expected:
        cases.setdefault(key, "NOT_RUN")
    status = "FAIL" if "FAIL" in cases.values() else (
        "BLOCKED" if "PASS" not in cases.values() or set(cases.values()) - {"PASS", "NOT_APPLICABLE"} else "PASS")
    result = {"commit": doc["commit"], "status": status, "cases": cases}
    if checked and checked.diagnostics:
        result["diagnostics"] = checked.diagnostics
    if candidate:
        result.update(candidate=doc["candidate"], source_sha256=doc["source_sha256"])
    return result, checked


def render(doc, out):
    if os.name == "nt":
        parent = out.parent.resolve(strict=True)
        require(parent.drive.upper() not in ("", "C:") and not parent.drive.startswith("\\\\"),
                "a non-system local output drive is required")
    out.mkdir(exist_ok=False, parents=False)
    lines = ["# E3D 3.1 写出验收", "", doc["commit"], "", "**" + doc["status"] + "**", ""]
    cells = []
    for key, status in doc["cases"].items():
        label = key.replace("\n", " ").replace("\r", " ")
        lines.append("- " + status + " " + html.escape(label))
        details = []
        for side, messages in doc.get("diagnostics", {}).get(key, {}).items():
            for message in messages:
                note = html.escape(f"{side} · {message}")
                lines.append("  - " + note)
                details.append("<br>" + note)
        cells.append("<tr><th>" + html.escape(label) + "</th><td>" + status + "".join(details) + "</td></tr>")
    (out / "results.json").write_text(json.dumps(doc, ensure_ascii=False, indent=2), encoding="utf-8")
    (out / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (out / "summary.html").write_text(
        '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>写出验收</title>'
        '<style>body{max-width:62rem;margin:4rem auto;font:16px/1.6 system-ui}th,td{padding:.6rem;text-align:left;border-bottom:1px solid silver}</style>'
        '<h1>写出验收 · ' + doc["status"] + '</h1><p>' + doc["commit"] + '</p><table>'
        + "".join(cells) + '</table></html>', encoding="utf-8")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument("--manifest", type=Path)
    g.add_argument("--historical", type=Path)
    p.add_argument("--output", type=Path)
    args = p.parse_args()
    try:
        if args.historical:
            require(not args.output, "historical baseline is read-only")
            print(json.dumps(baseline(args.historical), ensure_ascii=False))
            return 0
        result = report(args.manifest)
        if args.output:
            render(result, args.output)
        print(json.dumps(result, ensure_ascii=False))
        return {"PASS": 0, "FAIL": 1, "BLOCKED": 2}[result["status"]]
    except (OSError, KeyError, ValueError, TypeError, AttributeError, RuntimeError, ImportError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
