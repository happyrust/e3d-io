"""Check the routine map against the pinned build and its full release log."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import struct
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/e3d"))
from core_write_inventory import inventory
from write_candidate import digest, source_state
from write_evidence import load, require


def rows(text):
    for line in text.splitlines():
        if line.startswith("| ") and line.endswith(" |"):
            yield [v.strip().strip(chr(96)) for v in line[1:-1].split("|")]


def matrix_index(text):
    indexed = {}
    for fields in rows(text):
        key = fields[0]
        if not re.fullmatch(r"[A-Z]+-\d+[A-Z]?", key):
            continue
        require(len(fields) == 7 and key not in indexed, f"duplicate or malformed capability {key}")
        indexed[key] = fields[1:6]
    codes = {f"ST-{i:02}" for i in range(1, 24)} | {"ST-14U"}
    require({k for k in indexed if k.startswith("ST-")} == codes, "missing or unknown storage type")
    return indexed


SKIP = re.compile(r"^(?:test [\w:]+ \.\.\. )?\s*(skip(?:ped)?:.*)", re.IGNORECASE)


def release_counts(text):
    """Group all missing-input diagnostics for one serial test into one skip."""
    counts = dict(groups=0, passed=0, failed=0, ignored=0)
    skips = []
    pending = []
    group_skips = 0
    for line in text.splitlines():
        if line.startswith("test result:"):
            match = re.match(r"test result: ok\. (\d+) passed; 0 failed; (\d+) ignored\b", line)
            require(match, "failed or malformed release group")
            require(not pending and group_skips <= int(match[1]), "unmatched release skip")
            counts["groups"] += 1
            counts["passed"] += int(match[1])
            counts["ignored"] += int(match[2])
            group_skips = 0
        elif match := SKIP.match(line):
            pending.append(match[1])
        elif pending and re.fullmatch(r"(?:test [\w:]+ \.\.\. )?ok", line):
            # With --nocapture, stderr can precede the test name or fall
            # between the name and libtest's final line.
            skips.append("\n".join(pending))
            pending.clear()
            group_skips += 1
    require(counts["groups"] and not pending and not group_skips, "inconsistent release counts")
    return dict(counts, actual_passes=counts["passed"] - len(skips), skips=skips)


def test_results(text):
    """Attribute a serial test's diagnostics and final status to that test only."""
    suite = pending = queued = None
    running = False
    seen = {}
    skipped = False
    for line in text.splitlines():
        if line.lstrip().startswith("Running "):
            match = re.match(r"\s*Running tests[\\/]([\w-]+\.rs)\s+\(", line)
            if suite is not None:
                # Cargo's next stderr header can arrive before the current
                # libtest process finishes flushing stdout.
                require(running and queued is None and match, "missing release group completion")
                queued = match[1]
            else:
                suite = match[1] if match else None
                skipped = running = False
        elif suite and re.fullmatch(r"running \d+ tests?", line):
            require(not running, "overlapping test runs")
            running = True
        elif line.startswith("test result:"):
            require(pending is None and "test result: ok." in line and "; 0 failed;" in line,
                    "failed or incomplete release group")
            suite, queued = queued, None
            skipped = running = False
        elif suite:
            skipped |= bool(SKIP.match(line))
            match = re.fullmatch(r"test ([\w:]+) \.\.\. (.*)", line)
            if match:
                require(pending is None, "unfinished serial test")
                pending = f"tests/{suite}::{match[1]}"
                require(pending not in seen, f"repeated test {pending}")
                line = match[2]
            if pending and (line in ("ok", "FAILED", "ignored") or line.startswith("ignored,")):
                require(line != "FAILED", f"failed test {pending}")
                seen[pending] = line == "ok" and not skipped
                pending = None
                skipped = False
    require(suite is None, "incomplete release log")
    return seen


def catalogue(text, native, capabilities, observed, repo):
    pairs = {r["index"]: (r["fortran"], r["routine"]) for r in native["rows"]}
    require(len(pairs) == len(native["rows"]) == 70, "unexpected native inventory")
    require(native["core_sha256"] in text, "different core.dll in routine map")
    coverage = []
    for columns in rows(text):
        if columns[0] == "序号":
            continue
        require(len(columns) == 9, "bad routine column count")
        idx, name, routine, task, scope, source, check, key, gap = columns
        require(re.fullmatch(r"[1-9]\d*", idx) and pairs.pop(int(idx), None) == (name, routine),
                f"missing, repeated or mismatched routine {idx}")
        require(re.fullmatch(r"P(?:0\d|1[0-5]|13[AB])", task) and gap and gap != "-",
                f"missing plan or boundary {idx}")
        require(key == "-" or key in capabilities, f"unknown capability {key}")
        require(scope in ("局部", "关联", "待实现"), f"unknown scope {idx}")
        if scope == "待实现":
            require(source == check == "-", f"unclear missing implementation {idx}")
        else:
            require(re.fullmatch(r"src/(?:\w+/)*\w+\.rs", source) and (repo / source).is_file(),
                    f"unknown Rust source {source}")
            match = re.fullmatch(r"(tests/\w+\.rs)::(\w+)", check)
            require(match is not None and (repo / match[1]).is_file(), f"unknown test {check}")
            code = (repo / match[1]).read_text("utf-8-sig")
            require(re.search(r"(?m)^\s*fn\s+" + re.escape(match[2]) + r"\s*\(", code),
                    f"missing test function {check}")
            require(observed.get(check) is True, f"test not verified {check}")
        coverage.append(dict(index=int(idx), fortran=name, routine=routine, task=task,
                             scope=scope, source=source, test=check, matrix=key, boundary=gap))
    require(not pairs, f"missing routines {sorted(pairs)}")
    return coverage


def audit(dll, results, log):
    native = inventory(dll)
    saved = load(results)
    require(saved["format"] == "e3d-local-write-verification/1"
            and native["core_sha256"] == saved["pins"]["core"], "wrong inventory build")
    require(source_state(ROOT) == (saved["commit"], saved["source_sha256"]), "different checkout")
    expected = saved["software"]["core"]
    require(expected["failed"] == 0 and digest(log) == expected["log_sha256"], "wrong release log")
    raw = log.read_text("utf-8-sig")
    counts = release_counts(raw)
    require(all(type(expected.get(key)) is type(value) and expected[key] == value
                for key, value in counts.items()), "wrong release counts or missing inputs")
    observed = test_results(raw)
    require(digest(log) == expected["log_sha256"], "release log changed")
    doc = ROOT / "docs/write-routine-coverage.md"
    status = ROOT / "docs/write-status-matrix.md"
    matrix = matrix_index(status.read_text("utf-8-sig"))
    coverage = catalogue(doc.read_text("utf-8-sig"), native, matrix, observed, ROOT)
    tests = {r["test"] for r in coverage} - {"-"}
    return dict(format="e3d-write-inventory-check/1", check="PASS", candidate=saved["candidate"],
                commit=saved["commit"], source_sha256=saved["source_sha256"], core=native["core_sha256"],
                log=expected["log_sha256"], map_sha256=digest(doc), matrix_sha256=digest(status),
                scopes=dict(Counter(r["scope"] for r in coverage)), distinct_tests=len(tests),
                native_acceptance="NOT_RUN", rows=coverage,
                historical_storage={k: v for k, v in matrix.items() if k.startswith("ST-")})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("dll", "results", "log"):
        parser.add_argument("--" + key, required=True, type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(audit(**vars(args)), ensure_ascii=False, indent=2))
        return 0
    except (OSError, KeyError, ValueError, TypeError, AttributeError, RuntimeError,
            struct.error, subprocess.CalledProcessError) as exc:
        print(f"BLOCKED {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
