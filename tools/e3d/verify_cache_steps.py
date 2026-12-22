"""Validate the captured X5 continuation, independently of final RVM agreement."""

from pathlib import PureWindowsPath
import re

from write_evidence import load, require, strict_result


def check_ce(root, side, step):
    path = root / side / str(step) / "attributes.log"
    lines = [" ".join(line.split()) for line in path.read_text(encoding="utf-8-sig").splitlines() if line.strip()]
    marker = f"{root.name} {side} {step}"
    begin, end = (f"X5-CE-{label} {marker}" for label in ("BEGIN", "END"))
    done = "PIPE-EXPORTED" if step == "export" else "CREATE-DONE"
    require([line for line in lines if line.startswith("X5-CE-")] == [begin, end]
            and lines[-1] == done and lines.count(done) == 1
            and not any(re.search(r"^\(\d+,\d+\)|PML-ERR", line) for line in lines),
            f"incomplete CHECK CE log {marker}")
    section = lines[lines.index(begin) + 1:lines.index(end)]
    expected = ["BRANCH /E3DIO-X5-V2-BRAN", "A 10 HEAD REFERENCE NOT SET", "B 10 TAIL REFERENCE NOT SET"]
    if step != 246:
        expected.append("C540 THIS BRANCH HAS NO COMPONENTS")
    expected.append("END")
    require(section and section[-1] == "END"
            and [line for line in section if line in expected] == expected, f"missing CHECK CE result {marker}")
    # Keep all unexpected diagnostics, including intermediate E710 on an elbow that is later deleted.
    return [line for line in section if line not in expected
            and not re.fullmatch(r"Date \d{1,2} [A-Za-z]{3} \d{4} Time \d\d:\d\d", line)]


def check_steps(root, native, writer):
    require(len(native) == len(writer) == 6 and all(type(i) is int and 0 <= i < 2**32 for i in native + writer),
            "invalid CACHID sequence")
    require(writer[1] == writer[2], "writer reset CACHID on tail move")
    rows = []
    last = {}
    source = None
    for step in range(243, 249):
        prev, pages, diagnostics = [], [], {}
        for side in ("native", "writer"):
            row = load(root / side / str(step) / "session.json")
            page, end, before = row["page"], row["end_page"], row["previous_page"]
            require(all(type(i) is int and 0 < i < 2**32
                        for i in (page, end, before, row["sesno"], row["tail"]["base_sesno"]))
                    and row["sesno"] == step and before < page <= end
                    and row["tail"]["base_sesno"] == step - 1
                    and type(row["tail"]["reason"]) is int and row["tail"]["reason"] != 15
                    and (side not in last or (before == last[side][0] and page > last[side][1])),
                    f"invalid session chain {root.name}/{side}/{step}")
            last[side] = page, end
            prev.append(before)
            pages.append(page)
            # Only the native side and the writer handoff at 248 perform a TTY save.
            if step > 243 and (side == "native" or step == 248):
                diagnostics[side] = check_ce(root, side, step)
            if step == 248:
                diagnostics[f"{side}/export"] = check_ce(root, side, "export")
        if step == 243:
            require(last["native"] == last["writer"] and prev[0] == prev[1] and native[0] == writer[0],
                    "mismatched X5 starting session")
            continue
        key = f"x5/{root.name}/{step}"
        diff = load(root / f"diff-{step}.json")
        base = diff["content"].get("base_session")
        require(type(base) is int and base == 243, f"wrong continuation base session {key}")
        strict = strict_result(diff, step, key)
        require(type(diff["content"]["record"]["compared"]) is int
                and diff["content"]["record"]["compared"] > 0, f"missing records {key}")
        for letter, side, page in zip("ab", ("native", "writer"), pages):
            path = PureWindowsPath(diff[f"input_{letter}"])
            require(path.is_absolute() and len(path.parents) >= 5 and ".." not in path.parts,
                    f"invalid input path {key}/{side}")
            if source is None:
                source = path.parents[4]
            require(path == source / root.name / side / "AvevaMarineSample/ams000/ams7999_0001"
                    and type(diff[f"session_page_{letter}"]) is int and diff[f"session_page_{letter}"] == page,
                    f"wrong input or session page {key}/{side}")
        changes = [w for w in diff["session"]["diffs"] if w["word"] == 1]
        require((not changes if prev[0] == prev[1] else
                 len(changes) == 1 and 1 in diff["session"]["unexempted"]
                 and all(type(changes[0][k]) is int for k in "ab")
                 and [changes[0]["a"], changes[0]["b"]] == prev), f"PREVSP mismatch {key}")
        cache = [native[step - 243], writer[step - 243]]
        changes = [d for d in diff["content"]["record"]["diffs"]
                   if d["key"] == "explicit:CACHID" and d["refno"] == "24383/101743"]
        require((not changes if cache[0] == cache[1] else
                 len(changes) == 1 and changes[0]["noun"] == "BRAN" and changes[0]["exempt"] is False
                 and all(changes[0][k] == [3072, value] and all(type(i) is int for i in changes[0][k])
                         for k, value in zip("ab", cache))), f"CACHID mismatch {key}")
        rows.append(dict(session=step, strict=strict, previous_pages=prev, cache=cache,
                         geometry=not any(diagnostics.values()), diagnostics=diagnostics))
    return rows
