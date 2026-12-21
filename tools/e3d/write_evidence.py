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


def check_table_totals(detail, key):
    """Match each table's own verdict to its listed differences."""
    rows = detail["compared"]
    require(isinstance(rows, list), f"missing table counts {key}")
    counts = {}
    for row in rows:
        name = row["table"]
        n, bad = row["diffs"], row["unexempted"]
        require(isinstance(name, str) and name and name not in counts
                and type(n) is int and type(bad) is int and 0 <= bad <= n,
                f"invalid table counts {key}")
        counts[name] = [n, bad]
    for diff in detail["diffs"]:
        name = diff["table"]
        require(name in counts, f"unlisted table difference {key}")
        counts[name][0] -= 1
        counts[name][1] -= int(not diff["exempt"])
    require(all(row == [0, 0] for row in counts.values()), f"contradictory table totals {key}")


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


def strict_result(evidence, session, key):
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
                check_table_totals(detail, key)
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


def report(manifest):
    root = manifest.resolve(strict=True).parent
    doc = load(manifest)
    require(doc["format"] == "e3d-write-evidence/1", "unsupported manifest")
    require(re.fullmatch("[0-9a-f]{40}", doc["commit"]), "invalid commit")
    require(set(doc["pins"]) == set(PINS), "missing build or input identity")
    for item in doc["pins"].values():
        pinned_file(root, item)
    expected = doc["expected"]
    require(isinstance(expected, list) and expected and all(isinstance(x, str) and x.strip() for x in expected), "empty case set")
    require(len(set(expected)) == len(expected), "duplicate expected case")
    cases = {}
    comparison_paths = set()
    captures = set()
    seen = set()
    for spec in doc["results"]:
        path = pinned_file(root, spec)
        require(path not in seen, "repeated result file")
        seen.add(path)
        record = load(path)
        key = record["case"]
        require(key in expected and key not in cases, f"duplicate or unexpected result {key}")
        require(record["commit"] == doc["commit"], f"wrong revision {key}")
        require(record["pins"] == {n: p["sha256"] for n, p in doc["pins"].items()}, f"wrong build {key}")
        status = record["status"]
        require(status in STATES, f"invalid status {key}")
        require(record["origin"] in ("current", "historical"), f"unknown provenance {key}")
        if status == "NOT_APPLICABLE":
            require(record.get("basis", "").strip(), f"missing inapplicability justification {key}")
        if status == "PASS":
            require(record["origin"] == "current", f"historical result cannot pass {key}")
            require(type(record["session"]) is int and record["session"] > 0, f"missing session {key}")
            require(all(record[k] is True for k in ("rust", "native_read", "native_resume", "engineering")), f"incomplete acceptance {key}")
            comparison = pinned_file(root, record["comparison"])
            require(comparison not in comparison_paths, f"comparison reused by {key}")
            comparison_paths.add(comparison)
            require(doc["pins"]["exemptions"]["sha256"].lower() == RULES_SHA256,
                    f"wrong exemption table {key}")
            evidence = load(comparison)
            capture = (record["session"], input_pair(evidence, key))
            require(capture not in captures, f"comparison reused by {key}")
            captures.add(capture)
            if not strict_result(evidence, record["session"], key):
                status = "FAIL"
        cases[key] = status
    for key in expected:
        cases.setdefault(key, "NOT_RUN")
    status = "FAIL" if "FAIL" in cases.values() else (
        "BLOCKED" if "PASS" not in cases.values() or set(cases.values()) - {"PASS", "NOT_APPLICABLE"} else "PASS")
    return {"commit": doc["commit"], "status": status, "cases": cases}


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
        cells.append("<tr><th>" + html.escape(label) + "</th><td>" + status + "</td></tr>")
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
    except (OSError, KeyError, ValueError, TypeError, AttributeError, RuntimeError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
