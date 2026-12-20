"""Repeat a paired pipe comparison with matching session author and comment.

Only the isolated trial gets writes. The previously captured native and default
writer databases are read-only. No exemptions or source databases are modified.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def checked(path):
    path = path.absolute()
    if os.name == "nt" and (len(path.drive) != 2 or path.drive.upper() == "C:"):
        raise ValueError(f"Use a non-system local drive for {path}")
    for p in (path, *path.parents):
        if p.is_symlink() or getattr(p, "is_junction", lambda: False)():
            raise ValueError(f"Linked path {p}")
    return path.resolve()


def sha(path):
    with checked(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def load(path):
    return json.loads(checked(path).read_bytes())


def require(ok, why):
    if not ok:
        raise ValueError(why)


def compare(options):
    repo = Path(__file__).resolve().parents[2]
    native = checked(options.trial / "native" / "AvevaMarineSample" / "ams000")
    source = checked(options.source)
    dest = checked(options.output)
    tools = checked(options.bin)
    schema = repo / "schema" / "e3d31"
    exemptions = repo / "tools" / "e3d" / "parity_exempt.tsv"
    writer = tools / "e3d-write.exe"
    desc = tools / "e3d-descriptor.exe"
    rotation = options.kind == "rotation"
    ops = Path(__file__).with_name("reconnect_rotate.json" if rotation else "pipe_equipment.json")
    target = "/IO-EQUIP-065/B1" if rotation else "/1RX03-MSUP"
    sessions = {"ams8000_0001": 1217 if rotation else 1215, "ams7997_0001": 526 if rotation else 524}
    trial = checked(options.trial)
    require(load(trial / "comparison.json")["result"] == "PASS", "missing original business comparison")
    require(not any(dest.is_relative_to(p) for p in (trial, source, repo)), "use an independent output directory")
    require(not dest.exists(), "output exists")
    inputs = [ops, exemptions, writer, desc, *(native / n for n in sessions)]
    files = ["amssys", "amscom", *(f"ams{n}_0001" for n in
             (1112, 5052, 5053, 5054, 6890, 7000, 7326, 7327, 7742, 7997, 7998, 7999, 8000))]
    inputs.extend(source / name for name in files)
    before = {p: sha(p) for p in inputs}
    require(shutil.disk_usage(dest.parent).free > sum((source / f).stat().st_size for f in files) + 256 * 1024**2,
            "insufficient space for isolated project")
    dest.mkdir()
    env = dict(os.environ, TMP=str(dest), TEMP=str(dest), TMPDIR=str(dest),
               PYTHONDONTWRITEBYTECODE="1")

    def execute(command, output=None, codes=(0,)):
        p = subprocess.run(command, cwd=dest, capture_output=True, env=env, timeout=300)
        if output is not None:
            (dest / output).write_bytes(p.stdout)
        require(p.returncode in codes, f"{command[0].name} exited {p.returncode}: {p.stderr[-300:]!r}")
        return p

    def session(path, expected):
        rows = json.loads(execute([desc, "sessions", "--db", path]).stdout)
        latest = rows["sessions"][0]
        require(rows["newest"] == latest["sesno"] == expected, "unexpected session")
        return latest["user"], latest["comment"]

    identities = {session(native / db, number) for db, number in sessions.items()}
    require(len(identities) == 1, "different native identities across databases")
    author, comment = identities.pop()
    spec = load(ops)
    spec.update(user=author, comment=comment)
    (dest / "ops.json").write_text(json.dumps(spec, ensure_ascii=False), encoding="utf-8")
    results = {}
    with tempfile.TemporaryDirectory(dir=dest) as folder:
        project = Path(folder)
        dbdir = project / "AvevaMarineSample" / "ams000"
        dbdir.mkdir(parents=True)
        for leaf in files:
            shutil.copyfile(source / leaf, dbdir / leaf)
            require(sha(dbdir / leaf) == before[source / leaf], "short copy")
        for db, number in sessions.items():
            session(dbdir / db, number - 1)
        cmd = [writer, "project-apply", "--root", project, "--project", "AMS", "--mdb", "/ALL",
               "--schema", schema, "--target", target, "--ops", dest / "ops.json"]
        execute([*cmd, "--dry-run", "--report", dest / "preview.json"])
        require(all(sha(dbdir / leaf) == before[source / leaf] for leaf in files), "preview changed database")
        receipt = dest / "commit.json"
        execute([*cmd, "--report", receipt])
        commit = load(receipt)
        for key, path in (("journal", commit["journal"]), ("report", receipt)):
            result = execute([desc, "verify-recovery", "--root", project, "--schema", schema,
                              "--" + key, path], key + ".json")
            verdict = json.loads(result.stdout)
            require(verdict["status"] == "verified", "unverified publication")
            if key == "journal":
                require(verdict["journal_format"] == "project/3" and verdict["replay_allowed"] is False,
                        "unexpected journal version or replay policy")
                if not rotation:
                    require(verdict["hierarchy"]["status"] == "matched", "incomplete hierarchy")
        for db, number in sessions.items():
            require(session(dbdir / db, number) == (author, comment), "writer ignored input identity")
            diff = execute([desc, "session-diff", "--input-a", native / db, "--input-b", dbdir / db,
                            "--session-a", str(number), "--session-b", str(number),
                            "--page0", "--content", "--exempt-file", exemptions], db + ".json", (0, 1))
            obj = json.loads(diff.stdout)
            scopes = obj["summary"]["scopes"]
            require(set(scopes) == {"session", "page0", "page1", "base", "elements", "record", "table"}
                    and obj["session_a"] == obj["session_b"] == number, "incomplete comparison")
            require(obj["summary"]["pass"] == (diff.returncode == 0) == all(
                v["unexempted"] == 0 for v in scopes.values()), "inconsistent result")
            results[db] = {"summary": obj["summary"], "exit": diff.returncode, "session": number}
    require(all(sha(p) == h for p, h in before.items()), "input changed")
    (dest / "summary.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    print(json.dumps(results))
    return int(any(row["exit"] for row in results.values()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("source", "trial", "bin", "output"):
        parser.add_argument("--" + field, type=Path, required=True)
    parser.add_argument("--kind", choices=("pipe", "rotation"), required=True)
    raise SystemExit(compare(parser.parse_args()))
