"""Read session-pinned CLAIM and SPAMAP evidence for the fixed AMS move and X5 cases."""
import hashlib
from pathlib import Path
import struct

from write_evidence import document_hash, require
from write_session_pages import (
    PAGE, cache_in_session, check_row, descriptor, indexed_cache, session, split_allocation, word,
)


TARGETS = {7997: (24381, 57737), 8000: (24384, 26732), 7999: (24383, 101743)}
CLAIM = 7618377
SPAMAP = 230902453
ELBOW = (24383, 101744)
START = 0x80000001


def _node(data, number, table, upper, parent_level=None):
    require(word(number) and 1 < number < upper <= len(data) // PAGE, "invalid table page address")
    words = struct.unpack_from(">512I", data, number * PAGE)
    level = words[2]
    key_size, value_size = (2, 2) if table == CLAIM else (4, 7)
    require(words[:2] == (5, table) and words[3:5] == (key_size, value_size)
            and (parent_level is None or level + 1 == parent_level), "wrong table or level")
    stride = key_size + (2 if level else value_size)
    used = 512 - words[6]
    require(7 <= used <= 512 and (used - 7) % stride == 0
            and (not level or used > 7), "bad table entry count")
    entries = [words[i:i + stride] for i in range(7, used, stride)]
    if table == SPAMAP:
        keys = [tuple(v if v < 2**31 else v - 2**32 for v in e[:4]) for e in entries]
        require(all(a < b for a, b in zip(keys, keys[1:])), "unordered SPAMAP keys")
    if level:
        require(len({row[-2] for row in entries}) == len(entries)
                and all(row[-1] == 1 and 1 < row[-2] < upper for row in entries),
                "bad table child or extent")
    return level, entries


def claim_path(data, row, dbno):
    """Follow the session's CLAIM root. Separate target ownership from page counts."""
    target = TARGETS[dbno]
    header = struct.unpack_from(">11I", data, row["page"] * PAGE)
    require(header[10] == 1, "invalid CLAIM root extent")
    number, level = header[9], None
    path = []
    lower, higher = None, None
    while True:
        require(number not in path, "cyclic CLAIM path")
        level, slots = _node(data, number, CLAIM, row["end_page"] + 1, level)
        path.append(number)
        require(slots, "missing target CLAIM")
        keys = [s[:2] for s in slots]
        if level and keys[0] == (START, START):
            keys[0] = (-1, -1)
        require(all(a < b for a, b in zip(keys, keys[1:])), "unordered or duplicate CLAIM key")
        require((lower is None or keys[0] >= lower) and (higher is None or keys[-1] < higher),
                "CLAIM child outside parent range")
        if not level:
            require(target in keys, "missing target CLAIM")
            owner, changed = slots[keys.index(target)][2:]
            require(word(changed) and changed <= row["sesno"], "invalid target CLAIM session")
            return dict(refno="/".join(map(str, target)), pages=path, owner=owner, session=changed)
        selected = [i for i, key in enumerate(keys) if key <= target]
        require(selected, "CLAIM branch not covered")
        i = selected[-1]
        lower = keys[i]
        if i + 1 < len(keys):
            higher = keys[i + 1]
        number = slots[i][-2]


def spatial_entries(data, row, target=ELBOW):
    """Walk the reachable spatial leaves, including unchanged pages shared with older sessions."""
    header = struct.unpack_from(">512I", data, row["page"] * PAGE)
    count = header[199]
    require(0 < count <= (508 - 200) // 3, "bad session table count")
    roots = [header[i + 1:i + 3] for i in range(200, 200 + 3 * count, 3) if header[i] == SPAMAP]
    require(len(roots) == 1 and roots[0][1] == 1, "missing or ambiguous SPAMAP root")
    stack = [(roots[0][0], None)]
    seen, rows = set(), []
    while stack:
        number, parent = stack.pop()
        require(number not in seen, "repeated SPAMAP page")
        seen.add(number)
        level, slots = _node(data, number, SPAMAP, row["page"], parent)
        if level:
            stack.extend((slot[-2], level) for slot in slots)
        else:
            rows.extend(list(v) for v in slots if v[1:3] == target)
    require(len(rows) == len({v[3] for v in rows}), "duplicate X5 spatial key")
    return dict(root_page=roots[0][0], pages=len(seen), entries=sorted(rows, key=lambda v: v[3]))


def transition(data, dbno, current, previous):
    check_row(current, session(data, current["page"], current["sesno"]))
    check_row(previous, session(data, current["previous_page"], current["sesno"] - 1))
    layout = split_allocation(data, previous["page"], previous["end_page"], current["page"])
    claim = claim_path(data, current, dbno)
    return dict(**layout, claim=claim)


def window(data, dbno, first, last):
    """Require an exact latest session and traverse only its own predecessor chain."""
    require(type(dbno) is int and dbno in TARGETS and word(first) and word(last) and 2 <= first <= last
            and last - first < 64, "unsupported session range")
    page = descriptor(data, dbno)
    rows = []
    for n in range(last, first - 1, -1):
        current = session(data, page, n)
        prior = session(data, current["previous_page"], n - 1)
        base, reason = struct.unpack_from(">2I", data, page * PAGE + 0x7F0)
        require(base == n - 1 and reason != 15, "unexpected BASESN or exit session")
        details = transition(data, dbno, current, prior)
        rows.append(dict(**current, base_session=base, reason=reason, **details))
        page = prior["page"]
    return list(reversed(rows))


def read_database(path, expected):
    file = Path(path).absolute()
    require(file.drive.upper() != "C:" and type(expected) is str and len(expected) == 64
            and set(expected.lower()) <= set("0123456789abcdef"),
            "non-system database and digest required")
    require(file.resolve(strict=True) == file and file.is_file() and file.stat().st_nlink == 1
            and all(not x.is_symlink() and not x.is_junction() for x in (file, *file.parents)),
            "linked database")
    data = file.read_bytes()
    require(hashlib.sha256(data).hexdigest() == expected.lower(), "wrong independent database digest")
    return data


def inspect_history(path, expected, dbno, first, last):
    data = read_database(path, expected)
    rows = window(data, dbno, first, last)
    if dbno == 7999:
        for row in rows:
            prior = session(data, row["previous_page"], row["sesno"] - 1)
            row["cachid"] = indexed_cache(data, row, prior)
            row["elbow"] = spatial_entries(data, row)
    return dict(format="ams-history/1", dbno=dbno, sha256=expected.lower(), sessions=rows)


def check_geometry_history(data, history, steps, spatial, heads):
    """Reopen the final X5 copy and bind all observations to the same physical chain."""
    require([s["session"] for s in steps] == list(range(243, 249))
            and len(history) >= 7 and set(spatial) == set(range(245, 249))
            and set(heads) == set(range(243, 249)),
            "missing X5 geometry sessions")
    rows = window(data, 7999, 243, 248)
    for index, (row, step) in enumerate(zip(rows, steps, strict=True)):
        n = row["sesno"]
        prior = history[6-index]
        check_row(history[5-index], {k: row[k] for k in ("sesno", "page", "end_page", "previous_page", "index_root")})
        require(type(step["session"]) is int and type(step["page"]) is int
                and type(step["previous_page"]) is int and step["page"] == row["page"]
                and step["previous_page"] == row["previous_page"], "X5 physical history differs")
        saved_tail = history[5-index]["tail"]
        require(type(saved_tail["base_sesno"]) is int and saved_tail["base_sesno"] == row["base_session"]
                and type(saved_tail["reason"]) is int and saved_tail["reason"] == row["reason"],
                "X5 raw session tail differs")
        cache_in_session(data, row, prior, step["cache"])
        require(row["claim"]["session"] == n, "stale X5 CLAIM")
        reports = [(TARGETS[7999], heads[n])]
        if n >= 245:
            reports.append((ELBOW, spatial[n]))
        for target, report in reports:
            actual = spatial_entries(data, row, target)
            require(type(report["sesno"]) is int and report["sesno"] == n
                    and report["refno"] == f"{target[0]}/{target[1]}"
                    and all(type(report[k]) is int and report[k] == actual[k] for k in ("root_page", "pages"))
                    and document_hash(report["entries"]) == document_hash(actual["entries"]),
                    f"X5 stored spatial history differs for {target} at {n}")
            if target == ELBOW:
                require([entry[3] for entry in actual["entries"]] == step["elbow_spamap_keys"],
                        "X5 stored elbow keys differ")
    return rows


def main():
    import argparse
    import json

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", type=Path, required=True, help="read-only AMS primary extent")
    parser.add_argument("--sha256", required=True, help="independently retained file digest")
    parser.add_argument("--dbno", type=int, choices=sorted(TARGETS), required=True)
    parser.add_argument("--first", type=int, required=True)
    parser.add_argument("--last", type=int, required=True, help="must be the actual latest session")
    args = parser.parse_args()
    try:
        result = inspect_history(args.db, args.sha256, args.dbno, args.first, args.last)
    except (OSError, ValueError, TypeError, IndexError, KeyError, struct.error, OverflowError) as error:
        parser.exit(2, f"UNJUDGED: {error}\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
