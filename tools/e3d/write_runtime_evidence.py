"""Validate one guarded launch. Callers bind the files, scenario and replay policy."""
import json
import re

from write_evidence import require


def _fields(pairs):
    row = {}
    seen = set()
    for key, value in pairs:
        folded = key.lower()
        require(folded not in seen, f"duplicate JSON field {key}")
        seen.add(folded)
        row[key] = value
    return row


def _invalid_number(_):
    raise ValueError("invalid runtime JSON number")


def _integer(value):
    # JSON -0 becomes Python 0 otherwise, losing the launcher's literal exit code.
    return -0.0 if value == "-0" else int(value)


def _record(line, allowed):
    row = json.loads(line, object_pairs_hook=_fields, parse_constant=_invalid_number, parse_int=_integer)
    require(type(row) is dict, "invalid runtime record")
    for key in row:
        if key.lower() in ("pid", "macro", "module", "sha256", "exit"):
            require(key in allowed, f"unexpected runtime field {key}")
    return row


def check_launch(trace, pid_file, core, core3d, *, macro):
    """Check captured bytes without opening any path named inside the trace."""
    lines = re.split(r"\r\n?|\n", trace.decode("utf-8-sig"))
    if lines[-1] == "":
        lines.pop()
    require(len(lines) == 4, "expected four runtime records")
    try:
        start = _record(lines[0], ("pid", "macro"))
        modules = [_record(line, ("module", "sha256")) for line in lines[1:3]]
        end = _record(lines[3], ("exit",))
    except (json.JSONDecodeError, RecursionError) as exc:
        raise ValueError("invalid runtime JSON") from exc
    require(type(end.get("exit")) is int and end == {"exit": 0}, "missing or failed runtime exit")
    require(macro in ("read.mac", "run.mac", "e3d.mac") and start.get("macro") == macro,
            "wrong runtime macro")
    pid = start.get("pid")
    require(type(pid) is int and pid > 0 and pid_file.decode("utf-8-sig").strip() == str(pid),
            "wrong runtime process id")
    expected = {"core.dll": core, "core3d.dll": core3d}
    for record in modules:
        name, digest = record.get("module"), record.get("sha256")
        require(isinstance(name, str) and isinstance(digest, str), "invalid loaded module record")
        pin = expected.pop(name.lower(), None)
        require(isinstance(pin, str) and re.fullmatch("[0-9a-fA-F]{64}", digest)
                and digest.lower() == pin.lower(), "missing or mismatched loaded module")
    return pid, macro
