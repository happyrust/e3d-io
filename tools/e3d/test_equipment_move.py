# coding: utf-8
"""Run the guarded equipment move matrix on a private, non-system AMS project."""

import argparse
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
from contextlib import contextmanager

from copy_project_compressed import check_path, copy_project
from write_evidence import load as load_evidence
from write_move_space import _check_entries, _check_catalogues, check_moving_port, check_selection

MIB = 1024**2
TARGET = "24381/57737"
ZONE = "24381/57645"
DESIGN = Path("AvevaMarineSample/ams000")
AXIS = (0.9980267284282716, 0.0627905195293134, 0.0)
SCHEMA = Path(__file__).resolve().parents[2] / "schema/e3d31"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(root):
    check_path(root)
    result = {}
    for item in sorted(root.rglob("*")):
        require(
            not item.is_symlink() and not item.is_junction() and item.resolve() == item,
            str(item),
        )
        if item.is_file():
            require(item.stat().st_nlink == 1, "hard link")
            result[str(item.relative_to(root))] = sha(item)
    return result


def save(path, value):
    check_path(path)
    with path.open("x", encoding="utf-8") as f:
        json.dump(value, f, indent=2, ensure_ascii=False)
        f.write("\n")


def space(root, needed=0):
    require(
        shutil.disk_usage(root).free >= 5120 * MIB + needed,
        f"insufficient space at {root}",
    )


def safe_env():
    paths = [
        Path(os.environ[k])
        for k in ("TMP", "TEMP", "TMPDIR", "USERPROFILE", "APPDATA", "LOCALAPPDATA")
    ]
    for p in paths:
        check_path(p)
        require(p.is_dir(), str(p))
    require(paths[0] == paths[1] == paths[2], "temp mismatch")
    buf = ctypes.create_unicode_buffer(32768)
    require(
        0 < ctypes.windll.kernel32.GetTempPathW(len(buf), buf) < len(buf)
        and Path(buf.value) == paths[0],
        "unexpected Windows temp",
    )


def db(root, n):
    return root / DESIGN / f"ams{n}_0001"


def ordinary(path):
    return Path(str(path).removeprefix("\\\\?\\"))


def wrong_head(staged):
    """The expected heads follow publication order, primary first."""
    rows = staged["data"]["expected"]
    require(staged["phase"] == "move_staged" and len(rows) == 2, "unexpected staged databases")
    head, peer = (row["session"] for row in rows)
    require(type(head) is int and type(peer) is int and head > 0 and head != peer,
            "ambiguous staged primary session")
    return f'"session":{head}'.encode(), f'"session":{head + 1}'.encode()


def check_local_base(session, pins, prepared, raw):
    """Keep the historical gate unless an explicit local fixture was pinned."""
    if pins is None:
        require(type(session) is int and session == 523, "wrong initial fixture")
        return
    check_path(pins)
    data = load_evidence(pins)
    require(type(session) is int and session > 0 and type(data) is dict
            and type(data.get("initial_session")) is int
            and data == {"format": "e3d-local-move/1", "initial_session": session,
                         "prepared": prepared, "raw": raw}, "wrong local move inputs")


class Matrix:
    def __init__(self, binary, source, out):
        safe_env()
        for path in (source, out, binary, SCHEMA):
            check_path(path)
        require(not out.exists() and out.parent.is_dir(), "choose a new scratch folder")
        for path in (source, binary, SCHEMA, Path(__file__).resolve().parents[2]):
            require(
                not out.is_relative_to(path) and not path.is_relative_to(out),
                "overlapping folders",
            )
        self.source = source
        self.out = out
        self.cli = binary / "e3d-write.exe"
        self.desc = binary / "e3d-descriptor.exe"
        self.inputs = manifest(source)
        require(
            set(p.name for p in source.iterdir())
            == {"AvevaMarineSample", "AvevaCatalogue", "SCB"},
            "expected isolated AMS + ACP + SCB source",
        )
        size = sum((source / key).stat().st_size for key in self.inputs)
        space(out.parent, size + 1200 * MIB)
        out.mkdir()
        self.state = out / "state"
        self.state.mkdir()
        self.results = []
        self.path = out / "workspace"
        save(self.out / "inputs.json", self.inputs)

    def run(self, args, code=0):
        space(self.out)
        process = subprocess.run(
            [str(i) for i in args], cwd=self.out, capture_output=True, timeout=900
        )
        require(
            process.returncode == code,
            (
                str(args[1]),
                process.returncode,
                process.stdout[-400:],
                process.stderr[-400:],
            ),
        )
        return process

    def record(self, name, ok, detail):
        require(ok, f"{name} failed: {detail}")
        self.results.append({"case": name, "result": detail})
        print("PASS", name, flush=True)

    def request(self, name, args, status, code):
        res = self.run(args, code)
        value = json.loads(res.stdout)
        require(
            value["status"] == status and value.get("replay_allowed", False) is False,
            name,
        )
        if status == "previewed":
            require(
                len(list(ordinary(value["plan"]).parent.iterdir())) == 1,
                "leaked preview",
            )
        save(self.out / (name + ".json"), value)
        self.record(name, True, status)
        return value

    def preview(self, label, root, delta, target=TARGET, fail=None):
        val = self.request(
            label,
            [
                self.cli,
                "project-move-preview",
                "--root",
                root,
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--target",
                target,
                "--delta-mm",
                " ".join(map(str, delta)),
                "--schema",
                SCHEMA,
                "--state-dir",
                self.state,
            ],
            "refused" if fail else "previewed",
            int(bool(fail)),
        )
        if fail and fail != "*":
            require(
                fail.lower() in val.get("reason", "").lower(), val.get("reason", "")
            )
        return val

    def verify(self, name, root, journal, status="verified"):
        return self.request(
            name,
            [
                self.desc,
                "verify-recovery",
                "--root",
                root,
                "--journal",
                journal,
                "--schema",
                SCHEMA,
            ],
            status,
            0 if status == "verified" else 2,
        )

    def commit(self, label, root, plan, code=0):
        return self.request(
            label,
            [self.cli, "project-move-commit", "--root", root, "--plan", plan],
            ("verified", "refused", "indeterminate")[code],
            code,
        )

    def cross(self):
        origin, dst = self.source, self.path
        self.preview("wrong-object", origin, (0, 0, 1), "24381/57801", "must be EQUI")
        self.preview("zero", origin, (0, 0, 0), fail="nonzero")
        self.preview("nonfinite", origin, (0, 0, "NaN"), fail="finite")
        self.preview("reversed-span", origin, (0, 0, 1630), fail="*")
        for i, length in enumerate([99.99, 100, 100.0000005, 100.01]):
            self.preview(
                "boundary-" + str(i),
                origin,
                (0, 0, 1576.8 - length),
                fail="requires > 100 mm" if length < 100.001 else None,
            )
        for name, target, delta, count, end in [
            ("axial", TARGET, [v * 100 for v in AXIS], 0, "tail"),
            ("head", "24381/57646", [0, 0, 50], 1, "head"),
            ("two-elbows", TARGET, [0, 20, 50], 2, "tail"),
            ("lift", TARGET, [0, 0, 50], 1, "tail"),
        ]:
            plan = self.preview(name, origin, delta, target)
            eq, route = plan["databases"]
            (branch,) = route["branches"]
            require(
                [eq["dbno"], route["dbno"]] == [7997, 8000]
                and not plan["in_place"]
                and len(eq["equipment"]["nozzles"]) == 8
                and branch["end"] == end
                and len(branch["elbows"]) == count
                and len(branch["selection"]) == 5,
                name,
            )
        path = ordinary(plan["plan"])
        self.commit("cross-in-place", origin, path, 1)
        require(
            not (path.parent / "journal.jsonl").exists(), "refusal created a journal"
        )
        create = [
            self.cli,
            "project-move-copy",
            "--root",
            origin,
            "--plan",
            path,
            "--output",
        ]
        self.request("output-exists", create + [self.state], "refused", 1)
        self.request(
            "inside-source", create + [origin / "must-not-exist"], "refused", 1
        )
        result = self.request("export", create + [dst], "verified", 0)
        journal = ordinary(result["journal"])
        self.verify("verify", dst, journal)
        self.verify("wrong-root", origin, journal, "indeterminate")
        self.request(
            "duplicate-export", create + [self.out / "second"], "indeterminate", 2
        )
        require(not (self.out / "second").exists(), "duplicate export")
        copied = manifest(dst)
        self.record(
            "source-immutable", self.inputs == manifest(origin), len(self.inputs)
        )
        changed = {k for k in self.inputs if self.inputs[k] != copied.get(k)}
        self.record(
            "copy-inventory",
            set(copied) == set(self.inputs)
            and changed == {str(db(dst, n).relative_to(dst)) for n in (7997, 8000)},
            sorted(changed),
        )
        self.faults(journal)
        self.broken_connections()
        self.record("restored-after-faults", manifest(dst) == copied, len(copied))
        self.verify("verify-again", dst, journal)
        return copied

    def broken_connections(self):
        # Public commands must refuse even on a disposable copy with
        # --spatial off. The older test injected these faults using apply.
        root = self.path
        peer = db(root, 8000)
        for label, rid, key, value in [
            ("one-way", "24384/26732", "HREF", "=24381/57802"),
            ("orphan", "24384/26732", "TREF", "UNSET"),
            ("direction", "24384/26732", "TDIR", "0 0 1"),
            ("bore", "24384/26732", "TBOR", "80"),
            ("connection", "24384/26732", "TCON", "BWD"),
            ("spec", "24384/26736", "LSTU", "=13245/838941"),
            ("location", "24384/26732", "TPOS", "0 0 0"),
        ]:
            inp = self.out / (label + "-ops.json")
            save(inp, {"ops": [{"op": "set", "refno": rid, "attrs": {key: value}}]})
            report = self.out / (label + "-refused.json")
            pins = [sha(peer), sha(db(root, 7997))]
            require(not report.exists(), "refusal report already exists")
            attempt = subprocess.run(
                [self.cli, "apply", "--db", peer, "--ops", inp, "--schema", SCHEMA,
                 "--spatial", "off", "--report", report],
                capture_output=True, timeout=180,
            )
            detail = json.loads(report.read_text(encoding="utf-8-sig"))
            reason = detail["error"]["message"]
            self.record("invalid-" + label,
                        attempt.returncode == 1 and "connected" in reason
                        and pins == [sha(peer), sha(db(root, 7997))], reason)
        missing = root / "SCB/scb000/scb6003_0001"
        check_path(missing)
        parked = self.out / "parked-scb6003"
        require(
            not parked.exists() and missing.is_relative_to(root), "unsafe test path"
        )
        missing.rename(parked)
        try:
            self.preview("missing-design", root, (0, 0, 1), fail="missing DESI 6003")
        finally:
            require(not missing.exists(), "unexpected replacement")
            parked.rename(missing)

    def faults(self, journal):
        # Exercise recovery only on this test's independent output. Preserve
        # file identity while simulating a prefix of the publication sequence.
        root = self.path
        require(
            root.parent == self.out and journal.is_relative_to(self.state),
            "outside scratch",
        )
        rows = journal.read_bytes().splitlines(keepends=True)
        require(len(rows) == 9, "expected complete two-DB journal")
        backups = [journal.parent / f"backup-{n}.db" for n in (7997, 8000)]
        for n, backup in zip((7997, 8000), backups):
            require(sha(backup) == sha(db(self.source, n)), "bad preimage")

        def prefix(count):
            part = journal.parent / f"prefix-{count}.jsonl"
            if not part.exists():
                with part.open("xb") as stream:
                    stream.writelines(rows[:count])
            return part

        for count in (7, 8):
            self.verify(f"unconfirmed-{count}", root, prefix(count), "indeterminate")
        with self.preimage(db(root, 8000), backups[1]):
            self.verify("primary-only", root, prefix(5), "partial")
            self.verify("impossible-confirmation", root, journal, "indeterminate")
            with self.preimage(db(root, 7997), backups[0]):
                for count in (1, 2, 3):
                    self.verify(
                        f"unpublished-{count}", root, prefix(count), "not_committed"
                    )
        with self.changed_byte(backups[0]):
            self.verify("damaged-backup", root, journal, "indeterminate")
        with self.changed_byte(db(root, 8000)):
            self.verify("damaged-output", root, journal, "indeterminate")
        with self.changed_byte(root / "SCB/scb000/scbcom"):
            self.verify("damaged-dependency", root, journal, "indeterminate")
        bad = journal.parent / "truncated.jsonl"
        with bad.open("xb") as stream:
            stream.write(b"".join(rows)[:-1])
        self.verify("truncated", root, bad, "indeterminate")
        bad = journal.parent / "bad-chain.jsonl"
        with bad.open("xb") as stream:
            stream.write(b"".join(rows).replace(b"move_prepared", b"move_modified", 1))
        self.verify("corrupt-chain", root, bad, "indeterminate")
        self.mutate_journals(journal)

    @contextmanager
    def preimage(self, destination, backup, *, replace=True):
        check_path(destination)
        require(
            destination.is_relative_to(self.path) and destination.stat().st_nlink == 1,
            "unsafe test DB",
        )
        saved = self.out / (destination.name + ".saved")
        require(not saved.exists(), "saved copy exists")
        digest = sha(destination)
        shutil.copyfile(destination, saved)
        require(sha(saved) == digest, "failed test backup")
        try:
            if replace:
                shutil.copyfile(backup, destination)
            yield
        finally:
            shutil.copyfile(saved, destination)
            require(sha(destination) == digest, "failed to restore isolated output")
            saved.unlink()

    @contextmanager
    def changed_byte(self, path):
        check_path(path)
        require(
            path.is_relative_to(self.out) and path.stat().st_nlink == 1,
            "unsafe mutation",
        )
        digest = sha(path)
        with path.open("r+b") as f:
            f.seek(-1, 2)
            b = f.read(1)
            f.seek(-1, 2)
            f.write(bytes([b[0] ^ 1]))
        try:
            yield
        finally:
            with path.open("r+b") as f:
                f.seek(-1, 2)
                f.write(b)
            require(sha(path) == digest, "restore failed")

    def mutate_journals(self, journal):
        # Preserve the exact floating-point spelling emitted by Rust and
        # rebuild the hash chain over each altered raw JSON item.
        lines = journal.read_bytes().splitlines()

        def item(line):
            require(
                line.startswith(b'{"digest":"') and b'","item":' in line,
                "unexpected envelope",
            )
            return line.split(b'","item":', 1)[1][:-1]

        head, changed = wrong_head(json.loads(item(lines[2])))
        require(item(lines[2]).count(head) == 1, "ambiguous primary head in journal")
        for label, index, before, after in [
            (
                "wrong-delta",
                0,
                b'"delta_mm":[0.0,0.0,50.0]',
                b'"delta_mm":[0.0,0.0,51.0]',
            ),
            ("wrong-nozzle", 0, b'"nozzle":"24381/57801"', b'"nozzle":"24381/57802"'),
            (
                "wrong-equipment",
                0,
                b'"equipment":"24381/57737"',
                b'"equipment":"24381/57738"',
            ),
            ("wrong-db", 0, b'"relative":"AvevaMarineSample', b'"relative":"Other'),
            ("published-out-of-order", 3, b'"dbno":7997', b'"dbno":8000'),
            ("wrong-status", 8, b'"copy_published"', b'"move_verified"'),
            ("wrong-head", 2, head, changed),
            ("wrong-elbow", 0, b'"refno":"24384/26736"', b'"refno":"24384/26737"'),
        ]:
            name = journal.parent / (label + ".jsonl")
            previous = b""
            with name.open("xb") as file:
                for i, line in enumerate(lines):
                    raw = item(line)
                    if i == index:
                        require(before in raw, label)
                        raw = raw.replace(before, after, 1)
                    old = json.loads(raw)["previous"].encode()
                    raw = raw.replace(
                        b'"previous":"' + old + b'"',
                        b'"previous":"' + previous + b'"',
                        1,
                    )
                    previous = hashlib.sha256(raw).hexdigest().encode()
                    file.write(b'{"digest":"' + previous + b'","item":' + raw + b"}\n")
            v = self.verify(label, self.path, name, "indeterminate")
            require(
                "broken journal record" not in v.get("reason", ""),
                "mutation was not re-chained",
            )

    def perform(self, tag, data, target=ZONE, direct=False, refuse=False, dry=False):
        path = self.out / (tag + "-input.json")
        save(path, data)
        command = (
            [self.cli, "apply", "--db", db(self.path, 7997)]
            if direct
            else [
                self.cli,
                "project-apply",
                "--root",
                self.path,
                "--project",
                "AMS",
                "--mdb",
                "/ALL",
                "--target",
                target,
            ]
        )
        command += [
            "--schema",
            SCHEMA,
            "--ops",
            path,
            "--report",
            self.out / (tag + "-report.json"),
        ]
        if dry:
            command.append("--dry-run")
        result = self.run(command, int(refuse))
        self.record(
            tag,
            not refuse or b"connected nozzle" in result.stderr,
            "refused" if refuse else "ok",
        )

    def route_readback(self, plan, row, route, *, same_database):
        """Inspect both physical sessions and the route rebuilt from the catalogue."""
        number = row["dbno"]
        database = db(self.path, number)
        ref = route["branch"]
        nozzle = route["nozzle"]
        moving, other = ("H", "T") if route["end"] == "head" else ("T", "H")
        prior = row["previous"]
        current = row["written"]
        require(current == prior + 1, "unexpected branch session")
        names = [ref, route["pipe"], *route["members"]]
        if same_database:
            names.append(nozzle)
        raw = json.loads(self.run([self.desc, "change-facts", "--db", database, "--schema", SCHEMA,
                                   "--base-session", prior, "--refnos", ",".join(names)]).stdout)
        require(raw["session"] == current and raw["base_session"] == prior
                and raw["dbno"] == number and raw["sha256"] == sha(database), "wrong branch snapshot")
        for phase, sesno in (("before", prior), ("after", current)):
            records = raw[phase]
            branch = records[ref]["record"]
            parent = records[route["pipe"]]["record"]
            attrs = branch["attrs"]
            require(branch["type"] == "BRAN" and parent["type"] == "PIPE"
                    and branch["owner"] == route["pipe"] and parent["members"].count(ref) == 1
                    and branch["members"] == route["members"], "incorrect branch hierarchy")
            require(attrs[moving+"REF"] == nozzle and attrs[other+"REF"] == route["opposite"]
                    and math.dist(attrs[moving+"POS"],route[phase+"_mm"]) < 1e-6
                    and math.dist(attrs[other+"POS"],route["fixed"]["pos_mm"]) < 1e-6,
                    "unexpected endpoint")
            if same_database:
                require(records[nozzle]["record"]["attrs"]["CREF"] == ref, "missing reciprocal CREF")
            args = [self.desc,"move-space","--db",database,"--schema",SCHEMA,"--refno",ref,"--session",sesno]
            for cat in ("ams7000_0001", "ams6890_0001", "ams5052_0001", "ams5053_0001", "ams5054_0001"):
                args.extend(["--catalogue",self.path / DESIGN / cat])
            shape = json.loads(self.run(args).stdout)
            require(shape["session"] == sesno and shape["sha256"] == raw["sha256"]
                    and shape["branch"] == ref and shape["pipe"] == route["pipe"], "unrelated spatial read")
            _check_catalogues(plan, shape["catalogues"], strict=True)
            check_moving_port(route, shape, attrs)
            check_selection(route, shape, records, phase=phase)
            _check_entries(shape, records, [ref, *route["members"]], route["spans_"+phase+"_mm"])
        a, b = (raw[key][ref]["record"]["attrs"] for key in ("before", "after"))
        require(all(a[key] == b[key] for key in (moving+"DIR", other+"DIR", moving+"CON", other+"CON",
                                                "HREF","TREF","HBOR","TBOR","HSTU")), "changed ports or tube")
        return ref

    def multi(self, frozen, local_baseline=None):
        # Reuse one private tree for all eight nozzles. Only the initially
        # frozen 7997 and 8000 differ from the prepared cross-DB fixture.
        check_path(frozen)
        require(not frozen.is_relative_to(self.out), "unexpected input")
        before = manifest(frozen)
        copy_project(self.source, self.path)
        for n in (7997, 8000):
            p = frozen / "ams000" / f"ams{n}_0001"
            require(p.is_file() and p.stat().st_nlink == 1, "missing input")
            shutil.copyfile(p, db(self.path, n))
            require(sha(db(self.path, n)) == sha(p), "wrong DB")
        peer = db(self.path, 7997)

        def value(ref, key, session=None):
            args = [
                self.desc,
                "extract",
                "--db",
                peer,
                "--refno",
                ref,
                "--schema",
                SCHEMA,
            ]
            if session:
                args += ["--session", session]
            data = json.loads(self.run(args).stdout)
            if session:
                require(
                    data["selected_session_number"] == session,
                    "wrong historical session",
                )
            return next(a["value"] for a in data["attributes"] if a["name"] == key)

        def latest():
            return json.loads(self.run([self.desc, "sessions", "--db", peer]).stdout)[
                "newest"
            ]

        start = latest()
        check_local_base(start, local_baseline, self.inputs, before)
        if local_baseline is not None:
            save(self.out / "local-baseline.json", {
                "format": "e3d-local-move/1", "initial_session": start,
                "pins_sha256": sha(local_baseline), "native_acceptance": "NOT_RUN",
            })
        initial = value(TARGET, "POS")
        first = 1
        for count, sign in [(2, 1), (4, -1), (8, 1), (8, -1)]:
            label = f"n{count}" if count != 8 or sign == 1 else "return"
            if first <= count:
                branches = []
                for i in range(first, count + 1):
                    port = list(POINTS[i - 1])
                    # Upstream nozzles are in their original positions before
                    # groups 2 and 8. Group 4 is added after a 100 mm shift.
                    dist = 3100 if count == 4 else 3000
                    branches.append(
                        dict(
                            name=f"/M{count}/B{i}",
                            head=dict(
                                mode="connect_to",
                                target=f"24381/{57800 + i}",
                                ppoint=1,
                                write_peer_cref=True,
                            ),
                            tail=dict(
                                mode="explicit",
                                pos=[x + dist * d for x, d in zip(port, AXIS)],
                                dir=[-v for v in AXIS],
                                bore=65,
                                con="FBD",
                            ),
                        )
                    )
                self.perform(
                    label + "-create",
                    dict(
                        kind="create_pipe",
                        name=f"/M{count}",
                        pspe="/UAC1",
                        branches=branches,
                    ),
                )
                first = count + 1
            prehash, old, pos = sha(peer), latest(), value(TARGET, "POS")
            self.preview(
                label + "-lateral", self.path, [0, 0, 100], fail="no terminal elbow"
            )
            plan = self.preview(
                label + "-plan", self.path, [sign * v * 100 for v in AXIS]
            )
            path, row = ordinary(plan["plan"]), plan["databases"][0]
            require(
                plan["in_place"]
                and len(plan["databases"]) == 1
                and len(row["branches"]) == count
                and not any(b["elbows"] for b in row["branches"]),
                "incorrect multi-branch edit",
            )
            require(sha(peer) == prehash, "preview mutated DB")
            if count == 2:
                self.protections(path)
            commit = self.commit(label + "-publish", self.path, path)
            require(
                len(commit["databases"]) == 1
                and latest() == old + 1
                and row["previous"] == old
                and row["written"] == old + 1,
                "expected one session",
            )
            self.verify(label + "-recovered", self.path, ordinary(commit["journal"]))
            require(
                sha(path.parent / "backup-7997.db") == prehash
                and value(TARGET, "POS", old) == pos,
                "backup or history mismatch",
            )
            checked = [self.route_readback(plan, row, route, same_database=True) for route in row["branches"]]
            require(len(set(checked)) == count and len({item["nozzle"] for item in row["branches"]}) == count,
                    "duplicate nozzle or branch")
            self.record(label+"-history-spatial", True, checked)
            self.commit(label + "-repeat", self.path, path, 2)
            self.record(
                label + "-branches",
                True,
                {"count": count, "start": old, "end": old + 1},
            )
        self.record(
            "equipment-return", math.dist(initial, value(TARGET, "POS")) < 1e-6, initial
        )
        self.record("unchanged-frozen", before == manifest(frozen), len(before))
        return manifest(self.path)

    def protections(self, path):
        peer = db(self.path, 7997)
        before = manifest(self.path)
        for direct in (True, False):
            prefix = "direct" if direct else "project"
            for key, op in [
                (
                    "position",
                    dict(op="set", refno=TARGET, attrs=dict(POS="100 200 300")),
                ),
                (
                    "orientation",
                    dict(op="set", refno="24381/57798", attrs=dict(ORI="0 0 0")),
                ),
                (
                    "move",
                    dict(
                        op="move", refno="24381/57798", owner="24381/57646", at="last"
                    ),
                ),
                ("delete", dict(op="delete", refno=TARGET)),
                (
                    "nozzle",
                    dict(op="set", refno="24381/57801", attrs=dict(POS="20 0 0")),
                ),
                (
                    "description",
                    dict(op="set", refno=TARGET, attrs=dict(DESC="checked")),
                ),
            ]:
                self.perform(
                    prefix + "-" + key,
                    {"ops": [op]},
                    TARGET,
                    direct,
                    key != "description",
                    True,
                )
        with self.changed_byte(path):
            self.commit("changed-plan", self.path, path, 1)
        with self.changed_byte(self.path / "SCB/scb000/scbcom"):
            self.commit("changed-source", self.path, path, 1)
        with peer.open("r+b"):
            self.commit("second-writer", self.path, path, 1)
        for name, file in [
            ("pending", peer.with_name("." + peer.name + ".e3dio-pending")),
            ("second-extent", peer.with_name("ams7997_0002")),
            ("foreign-project", self.path / "foreign.file"),
        ]:
            with file.open("xb") as f:
                f.write(b"marker")
            try:
                self.commit(name, self.path, path, 1)
            finally:
                require(file.read_bytes() == b"marker", "unexpected change")
                file.unlink()
        require(
            not (path.parent / "journal.jsonl").exists(),
            "failed checks started publication",
        )
        self.record(
            "guards-preserve-source", before == manifest(self.path), len(before)
        )

    def finish(self, database_files, clean):
        self.record(
            "input-final", self.inputs == manifest(self.source), len(self.inputs)
        )
        save(self.out / "summary.json", self.results)
        save(self.out / "outputs.json", database_files)
        if clean:
            # A failed or uncertain run never reaches this block.
            root = self.path
            check_path(root)
            require(
                root.parent == self.out
                and root.name == "workspace"
                and manifest(root) == database_files,
                "unexpected cleanup target",
            )
            for key, digest in database_files.items():
                file = root / key
                check_path(file)
                require(
                    file.is_relative_to(root)
                    and file.stat().st_nlink == 1
                    and sha(file) == digest,
                    "changed output",
                )
                file.unlink()
            for folder in sorted(
                root.rglob("*"), key=lambda p: len(p.parts), reverse=True
            ):
                check_path(folder)
                require(
                    folder.is_relative_to(root) and folder.is_dir(), "unexpected file"
                )
                folder.rmdir()
            root.rmdir()
        print("PASS", len(self.results), "cases", flush=True)


# Independent AMS 3.1 P1 measurements, in nozzle order.
POINTS = [
    (3114.392535356683, -13150.270902140908, -3966.8),
    (3087.4554024786075, -12722.117435645181, -5246.8),
    (3114.392535356683, -13150.270902140908, -5246.8),
    (3087.4554024786075, -12722.117435645181, -3966.8),
    (3078.350777146857, -12577.40356002308, -6265.8),
    (3105.2879100249324, -13005.557026518809, -6265.8),
    (3105.2879100249324, -13005.557026518809, -4880.8),
    (3078.350777146857, -12577.40356002308, -4880.8),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--multi-from-frozen", type=Path)
    parser.add_argument("--local-baseline", type=Path,
                        help="pinned local software fixture for --multi-from-frozen only")
    parser.add_argument(
        "--clean",
        action="store_true",
        help="discard only this run's verified private workspace",
    )
    args = parser.parse_args()
    if args.local_baseline and not args.multi_from_frozen:
        parser.error("--local-baseline requires --multi-from-frozen")
    matrix = Matrix(args.bin, args.source, args.out)
    files = (
        matrix.multi(args.multi_from_frozen, args.local_baseline)
        if args.multi_from_frozen
        else matrix.cross()
    )
    matrix.finish(files, args.clean)


if __name__ == "__main__":
    main()
