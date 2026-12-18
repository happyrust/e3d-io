"""Malformed aggregate evidence must not yield a functional pass."""

import argparse
import json
import shutil
import tempfile
from pathlib import Path

from verify_pipe_evidence import value, verify


def test(demos, ext):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name, src in [
            ("Straight", demos / "Straight"),
            ("Valve", demos / "Valve"),
            ("Elbow", demos / "Elbow"),
            ("Nozzle", demos / "Nozzle"),
            ("extended", ext),
        ]:
            shutil.copytree(
                src,
                root / name,
                ignore=shutil.ignore_patterns(
                    "AvevaMarineSample", "create", "runner.txt", "scratchdb*", "*.bat", "*.exe"
                ),
            )
        checks = 0

        def reject(file, change):
            nonlocal checks
            p = root / file
            original = p.read_bytes()
            data = value(p)
            if change:
                change(data)
                p.write_text(json.dumps(data), encoding="utf8")
            else:
                p.unlink()
            try:
                verify(root, root / "extended")
            except (OSError, ValueError, KeyError, IndexError):
                checks += 1
            else:
                raise AssertionError("accepted broken evidence " + file)
            finally:
                p.write_bytes(original)

        verify(root, root / "extended")
        reject("Nozzle/writer/recovery.json", None)
        reject("Nozzle/writer/recovery.json", lambda r: r["peers"][0]["targets"].pop())
        reject("Nozzle/writer/recovery.json", lambda r: r["primary"].update(actual_sesno=1214))
        reject("Elbow/writer/preview.json", lambda r: r.update(dry_run=False))
        reject(
            "Valve/database-check.json", lambda r: r["writer"]["after"].update(sha256_except_expng="missing")
        )
        reject("Straight/pipe-session-diff.json", lambda r: r["summary"]["scopes"].pop("page1"))
        reject(
            "Straight/pipe-session-diff.json",
            lambda r: r["summary"].update({"pass": not r["summary"]["pass"]}),
        )
        reject("Valve/pipe-session-diff.json", lambda r: r.update(session_a=1214))
        reject("Nozzle/pipe-session-diff.json", lambda r: r["content"]["record"].update(compared=0))
        reject("Straight/tty-comparison.json", lambda r: r.update(result="partial"))
        reject("extended/writer/tee-commit.json", lambda r: r["branches"].pop())
        reject(
            "extended/writer/tee-recovery.json",
            lambda r: r["primary"]["local_targets"][0].update(actual_cref="24384/26735"),
        )
        reject("extended/writer/tee-24384-26737.json", lambda r: r["databases"][0].update(entries=0))
        reject(
            "extended/native/reducer-24384-26732.json", lambda r: r["databases"][0]["flags"].update(waiting=1)
        )
        reject("extended/comparison.json", lambda r: r.update(total_rows=0))
        reject("extended/session-1219.json", None)
        verify(root, root / "extended")
        print(f"PASS {checks} negative evidence checks")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("demos", type=Path)
    parser.add_argument("extended", type=Path)
    args = parser.parse_args()
    test(args.demos, args.extended)
