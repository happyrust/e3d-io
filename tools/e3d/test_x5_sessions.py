"""Offline corruption tests for a retained 17-session X5 evidence directory."""
import argparse
import copy
import json
from pathlib import Path
from unittest.mock import patch

import verify_x5_sessions as checker


def run(root):
    control = checker.audit(root)
    original = checker.read
    trial = root / "trial-1"
    count = 0

    def reject(name, filename, edit):
        nonlocal count
        source = original(filename)
        changed = copy.deepcopy(source)
        edit(changed)
        if json.dumps(changed, sort_keys=True) == json.dumps(source, sort_keys=True):
            raise AssertionError(f"ineffective mutation {name}")

        def read(p):
            return changed if p == filename else original(p)

        with patch.object(checker, "read", read):
            try:
                checker.audit(root)
            except (KeyError, ValueError, TypeError, IndexError, OverflowError):
                count += 1
                return
            raise AssertionError(f"accepted {name}")

    reject("runtime hash", root / "inputs.json", lambda v: next(x for x in v if x["Path"].lower().endswith("core.dll")).update(Hash="bad"))
    reject("missing trial", root / "summary.json", lambda v: v.pop())
    reject("bad trial identity", trial / "result.json", lambda v: v.update(trial=2))
    reject("wrong final session", trial / "sessions.json", lambda v: v.update(newest=260))
    reject("broken history", trial / "sessions.json", lambda v: v["sessions"][3].update(previous_page=0))
    reject("exit session", trial / "sessions.json", lambda v: v["sessions"][2]["tail"].update(reason=15))
    reject("wrong index root", trial / "sessions.json", lambda v: v["sessions"][2].update(index_root=1))
    reject("changed last page", trial / "sessions.json", lambda v: v["sessions"][2].update(end_page=123))
    reject("unreported save reason", trial / "sessions.json",
           lambda v: v["sessions"][2]["tail"].update(reason=v["sessions"][2]["tail"]["reason"] ^ 1))
    reject("numeric session string", trial / "sessions.json", lambda v: v["sessions"][1].update(sesno="258"))
    branch = trial / "branch-245.json"
    reject("wrong extract", branch, lambda v: v.update(selected_session_number=243))
    reject("floating-point session", branch, lambda v: v.update(selected_session_number=245.0))
    reject("wrong refno", branch, lambda v: v["refno"].update(display="24383/1"))
    reject("duplicate cache", branch, lambda v: v["attributes"].append(next(a for a in v["attributes"] if a["name"] == "CACHID")))
    reject("wrong cache", branch, lambda v: next(a for a in v["attributes"] if a["name"] == "CACHID").update(value=0))
    reject("wrong geometry", branch, lambda v: next(a for a in v["attributes"] if a["name"] == "TPOS").update(value=[0,0,0]))
    reject("wrong description", branch, lambda v: next(a for a in v["attributes"] if a["name"] == "DESC").update(value="stale"))
    reject("wrong storage", branch, lambda v: next(a for a in v["attributes"] if a["name"] == "CACHID")["storage"].update(storage_words=2))
    reject("boolean storage length", branch, lambda v: next(a for a in v["attributes"] if a["name"] == "CACHID")["storage"].update(storage_words=True))
    reject("floating type", branch, lambda v: next(a for a in v["attributes"] if a["name"] == "CACHID").update(storage_type_code=3.0))
    original_text = Path.read_text
    for name, filename, old, replacement in [
        ("macro output", "run.mac", "read.log", "different.log"),
        ("macro save", "run.mac", "SAVEWORK", "Q REFNO"),
        ("wrong native id", "read.log", "Ref =24383/101743", "Ref =24383/2"),
        ("wrong native coordinates", "read.log", "N 9341mm", "N 9351mm"),
        ("missing save marker", "read.log", "Description CACHE-STEP-244", "Description stale"),
    ]:
        def read_text(path, *args, **kwargs):
            value = original_text(path, *args, **kwargs)
            if path == trial / filename:
                if old not in value:
                    raise AssertionError(f"ineffective mutation {name}")
                return value.replace(old, replacement, 1)
            return value

        with patch.object(Path, "read_text", read_text):
            try:
                checker.audit(root)
            except ValueError:
                count += 1
            else:
                raise AssertionError(f"accepted {name}")
    if checker.audit(root) != control:
        raise AssertionError("input evidence changed")
    print(json.dumps({"control":control,"rejected":count},indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    run(parser.parse_args().root)
