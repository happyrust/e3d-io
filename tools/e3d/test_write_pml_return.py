"""Synthetic TTY input for exercising offline evidence checks, never a native run."""

import json
from pathlib import Path
import tempfile
import unittest
import zipfile

import check_pml_readback as cli
import pml_return as capture
from test_write_pml_readback import evidence, sample_log, SESSIONS, TOKEN
from write_evidence import load

RUNNER = "9" * 64
WRITER = "8" * 64
READER = "7" * 64
PREFLIGHT_TOKEN = "c" * 32
SOURCE = {k: str(i + 1) * 64 for i, k in enumerate(capture.SAMPLE_FILES)}


def put(path, value):
    path.write_text(json.dumps(value, allow_nan=False), encoding="utf8")


def trace(path, pid, name, runtime):
    events = [
        {"pid": pid, "macro": name},
        {"module": "core.dll", "sha256": runtime["core.dll"]},
        {"module": "Core3D.dll", "sha256": runtime["Core3D.dll"]},
        {"exit": 0},
    ]
    (path / "runtime.jsonl").write_text("\n".join(map(json.dumps, events)), encoding="utf8")
    (path / ("tty.pid" if name == "run.mac" else "runner.pid")).write_text(str(pid), encoding="ascii")


def make_preflight(folder, role, source, runner, reader, writer):
    runtime = cli.RUNTIMES[role]
    folder.mkdir()
    install = "E:/TestOnly"
    files = [(install + "/" + key, runtime[key]) for key in ("des.exe", "core.dll", "Core3D.dll")]
    files.extend(
        [
            ("D:/TestOnly/reviewed.exe", runner),
            ("D:/Bin/e3d-descriptor.exe", reader),
            ("D:/Bin/e3d-write.exe", writer),
        ]
    )
    files.extend(("D:/TestOnly/AvevaMarineSample/" + k, source[k]) for k in capture.SAMPLE_FILES)
    put(folder / "inputs.json", [dict(Path=p, Hash=h.upper()) for p, h in files])
    put(
        folder / "preflight.json",
        dict(
            ready=True,
            runner_exit=0,
            session=242,
            token=PREFLIGHT_TOKEN,
            install=install,
            runner_sha256=runner.upper(),
            core_sha256=runtime["core.dll"].upper(),
            core3d_sha256=runtime["Core3D.dll"].upper(),
        ),
    )
    (folder / "read.log").write_text(
        f"PARITY-BEGIN {PREFLIGHT_TOKEN}\nRef =24383/66458\nType PIPE\nPARITY-END {PREFLIGHT_TOKEN}\n",
        encoding="ascii",
    )
    trace(folder, 11, "read.mac", runtime)


def synthetic_stage(folder, role, ev, runner, i, token, preflight, *, mismatch=False):
    runtime = cli.RUNTIMES[role]
    folder.mkdir()
    put(
        folder / "launch.json",
        dict(
            format="e3d-g1-launch-check/1",
            status="INSPECTED",
            native_started=False,
            native_preflight="NOT_RUN",
            licence_checked=False,
            production_accepted=False,
            isolation_verified=False,
            runner_sha256=runner,
            runtime_files=runtime,
            report_archive="D:/Mock/Reports",
            des_dump_folder="E:/Mock/Dumps",
            active_design_processes=0,
        ),
    )
    path = "D:/test/e3dio-pml-synthetic/read-" + token
    program = cli.macro(ev["case"], token).replace("@DIR@", path)
    (folder / "run.mac").write_bytes(program.replace("\n", "\r\n").encode("ascii"))
    trace(folder, i + 111, "run.mac", runtime)
    put(folder / "preflight-sha256.json", preflight)
    put(folder / "states.json", dict(before=ev["state"], after=ev["state"]))
    raw = sample_log(ev["case"]).replace(TOKEN.encode(), token.encode())
    for key, value in SESSIONS.items():
        for prefix in ("Last saved session number ", "Session "):
            raw = raw.replace((prefix + str(value)).encode(), (prefix + str(ev["sessions"][key])).encode())
    if mismatch:
        raw = raw.replace(b"Hbore 65mm", b"Hbore 60mm", 1)
    (folder / "attributes.log").write_bytes(raw)
    result = capture.checked_capture(folder, ev, token, runtime, runner, preflight)
    put(folder / "result.json", result)
    return result


def simulated(folder, cases, role="primary", source=SOURCE, writer=WRITER, runner=RUNNER, fail_at=None):
    make_preflight(
        folder / "preflight", role, source, runner, next(iter(cases.values()))["reader_sha256"], writer
    )
    hashes = capture.file_map(folder / "preflight", capture.PREFLIGHT)
    rows = []
    for i, (name, ev) in enumerate(cases.items()):
        rows.append(
            synthetic_stage(
                folder / name, role, ev, runner, i, f"{i + 1:032x}", hashes, mismatch=name == fail_at
            )
        )
        if name == fail_at:
            break
    cli.record_batch(folder, rows)
    put(folder / "return.json", capture.receipt(folder, [r["case"] for r in rows], role, runner, writer, cases))
    return cli.digest(folder / "return.json")


class ReturnedReadback(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.cases = {}
        for i, case in enumerate(cli.ORDER):
            ev = evidence(case)
            ev.update(
                disk="PASS",
                state={k: dict(expng=1, sha256_except_expng="4" * 64) for k in cli.DBS},
                reader_sha256=READER,
                points_sha256="5" * 64,
                token=f"{i + 40:032x}",
                operation_id="test-" + case,
                sessions={k: v + i for k, v in SESSIONS.items()},
            )
            self.cases[case] = ev

    def inspect(self, pin, role="primary", runner=RUNNER):
        return capture.audit_return(self.path, self.cases, SOURCE, role, runner, pin, WRITER)

    def repin(self):
        put(
            self.path / "return.json",
            capture.receipt(self.path, self.cases, "primary", RUNNER, WRITER, self.cases),
        )
        return cli.digest(self.path / "return.json")

    def test_repacked_log_and_matching_claim_still_need_the_committed_session(self):
        self.cases = {"create": self.cases["create"]}
        simulated(self.path, self.cases)
        stage = self.path / "create"
        log = stage / "attributes.log"
        raw = log.read_bytes()
        prefix, peer = raw.split(b"DATABASE 7997")
        self.assertIn(b"User: example ", peer)
        log.write_bytes(prefix + b"DATABASE 7997" + peer.replace(b"User: example ", b"User: other ", 1))

        # Recompute even the inner hashes: rejection must come from the independently held page.
        result = load(stage / "result.json")
        result["session_details"]["7997"]["user"] = "other"
        result["log_sha256"] = result["inputs_sha256"]["attributes.log"] = cli.digest(log)
        put(stage / "result.json", result)
        with self.assertRaisesRegex(ValueError, "7997: Q SESSION user"):
            self.inspect(self.repin())

    def test_all_nine_recomputed(self):
        pin = simulated(self.path, self.cases)
        rows = self.inspect(pin)
        self.assertEqual(sum(len(r["comparisons"]) for r in rows), 987)
        self.assertTrue(all(r["comparison"] == "MATCH" and not r["production_accepted"] for r in rows))

    def test_environment_and_independent_pins(self):
        self.cases = {"create": self.cases["create"]}
        pin = simulated(self.path, self.cases, "secondary")
        self.assertEqual(len(self.inspect(pin, "secondary")), 1)
        for bad, role, runner in [
            (pin, "primary", RUNNER),
            ("1" * 64, "secondary", RUNNER),
            (pin, "secondary", "b" * 64),
        ]:
            with self.assertRaises(ValueError):
                self.inspect(bad, role, runner)

    def test_fail_fast_prefix_is_auditable_but_never_complete(self):
        pin = simulated(self.path, self.cases, fail_at="tail")
        rows = self.inspect(pin)
        self.assertEqual([r["comparison"] for r in rows], ["MATCH", "DIFFERENT"])
        self.assertFalse(cli.summarize(rows)["complete_sequence"])
        self.assertEqual(cli.summarize(rows)["cases"][1]["mismatches"][0]["field"], "HBOR")

    def test_truncated_success_rejected_even_after_repacking(self):
        simulated(self.path, {"create": self.cases["create"]})
        put(
            self.path / "return.json",
            capture.receipt(self.path, ["create"], "primary", RUNNER, WRITER, self.cases),
        )
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.inspect(cli.digest(self.path / "return.json"))

    def test_reject_wrong_stages_before_opening_manifest_paths(self):
        simulated(self.path, {"create": self.cases["create"]})
        p = self.path / "return.json"
        data = load(p)
        for names in [["../project"], ["head", "tail"], [], ["create", "create"], ["create"]]:
            data["cases"] = names
            put(p, data)
            with self.assertRaisesRegex(ValueError, "scope"):
                self.inspect(cli.digest(p))

    def test_edited_results_or_raw_inputs_never_accepted(self):
        self.cases = {"create": self.cases["create"]}
        pin = simulated(self.path, self.cases)
        for name, old, new in (
            ("create/run.mac", b"Q ATT", b"SAVEWORK"),
            ("create/tty.pid", b"111", b"112"),
            ("create/runtime.jsonl", b"core.dll", b"xore.dll"),
            ("create/attributes.log", b"Session 532:", b"Session 531:"),
            ("create/launch.json", b"D:/Mock", b"C:/Mock"),
            ("create/launch.json", b"INSPECTED", b"APPROVED"),
            ("create/states.json", b'"expng": 1', b'"expng": 2'),
            ("create/result.json", b'"matched": true', b'"matched": false'),
            ("create/preflight-sha256.json", b"runner.pid", b"other.pid"),
            ("preflight/read.log", b"Type PIPE", b"Type BRAN"),
            ("preflight/inputs.json", b"amssys", b"amsxxx"),
            ("preflight/runner.pid", b"11", b"12"),
            ("summary.json", b'"fields": 107', b'"fields": 1'),
        ):
            with self.subTest(name=name, old=old):
                path = self.path / name
                orig = path.read_bytes()
                self.assertIn(old, orig)
                try:
                    path.write_bytes(orig.replace(old, new, 1))
                    with self.assertRaises(ValueError):
                        self.inspect(pin)
                    with self.assertRaises(ValueError):
                        self.inspect(self.repin())
                finally:
                    path.write_bytes(orig)
                    self.repin()
        self.assertEqual(len(self.inspect(pin)), 1)

    def test_cannot_reuse_tty_nonce_even_with_new_file_hashes(self):
        self.cases = {k: self.cases[k] for k in ("create", "tail")}
        simulated(self.path, self.cases)
        path = self.path / "tail/result.json"
        data = load(path)
        for token in [
            PREFLIGHT_TOKEN,
            self.cases["create"]["token"],
            load(self.path / "create/result.json")["token"],
        ]:
            data["token"] = token
            put(path, data)
            with self.assertRaisesRegex(ValueError, "reused"):
                self.inspect(self.repin())

    def test_missing_log_and_manifest_refused(self):
        self.cases = {"create": self.cases["create"]}
        pin = simulated(self.path, self.cases)
        (self.path / "create/attributes.log").unlink()
        with self.assertRaises(OSError):
            self.inspect(pin)
        (self.path / "return.json").unlink()
        with self.assertRaises(OSError):
            self.inspect(pin)

    def test_return_zip_contains_only_the_proof_and_audits_without_project(self):
        pin = simulated(self.path, self.cases)
        (self.path / "create" / "runner.txt").write_text("not for shipment", encoding="ascii")
        (self.path / "other.exe").write_text("not an executable", encoding="ascii")
        self.assertEqual(capture.pack_return(self.path, load(self.path / "return.json")), pin)
        archive = self.path / "return.zip"
        with zipfile.ZipFile(archive) as z:
            self.assertEqual(len(z.namelist()), 79)
            self.assertNotIn("create/runner.txt", z.namelist())
            self.assertNotIn("other.exe", z.namelist())
        with capture.returned_files(archive, self.cases, pin) as path:
            rows = capture.audit_return(path, self.cases, SOURCE, "primary", RUNNER, pin, WRITER)
        self.assertEqual(len(rows), 9)
        self.assertFalse(path.exists())
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            with capture.returned_files(archive, self.cases, "0" * 64):
                self.fail("wrong digest admitted")

    def test_archive_rejects_name_traversal_and_excess_before_writing(self):
        for name in (
            "../other.txt",
            "create/../../other.txt",
            "D:/other.txt",
            "runner.exe",
            "create/runner.txt",
        ):
            archive = self.path / "bad.zip"
            with zipfile.ZipFile(archive, "w") as z:
                z.writestr("return.json", b"{}")
                z.writestr(name, b"unexpected")
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "invalid files"):
                with capture.returned_files(archive, self.cases, "0" * 64):
                    self.fail("unsafe input was opened")

    def test_reject_capture_after_first_difference(self):
        pin = simulated(self.path, self.cases, fail_at="tail")
        stage = self.path / "tail-return"
        late = synthetic_stage(
            stage,
            "primary",
            self.cases["tail-return"],
            RUNNER,
            2,
            "d" * 32,
            capture.file_map(self.path / "preflight", capture.PREFLIGHT),
        )
        rows = [load(self.path / k / "result.json") for k in ("create", "tail")] + [late]
        put(self.path / "summary.json", cli.summarize(rows))
        put(
            self.path / "return.json",
            capture.receipt(self.path, [r["case"] for r in rows], "primary", RUNNER, WRITER, self.cases),
        )
        self.assertNotEqual(pin, cli.digest(self.path / "return.json"))
        with self.assertRaisesRegex(ValueError, "continued after"):
            self.inspect(cli.digest(self.path / "return.json"))

    def test_static_report_escapes_and_distinguishes_unrun_cases(self):
        simulated(self.path, self.cases, fail_at="tail")
        rows = self.inspect(cli.digest(self.path / "return.json"))
        report = cli.summarize(rows)
        report.update(
            environment="primary",
            not_run=list(self.cases)[2:],
            requested=list(self.cases),
            receipt_sha256="a" * 64,
        )
        rows[0]["comparisons"][0]["actual"] = "<script>not code</script>"
        page = cli.audit_html(report, rows)
        self.assertNotIn("<script>", page)
        self.assertIn("&lt;script&gt;", page)
        self.assertIn("差异 1 项", page)
        self.assertIn("提前停止", page)
        self.assertIn("HBOR", page)
        self.assertIn("head-offset-return", page)

    def test_keep_preflight_copies_only_five_reviewed_files(self):
        role = "primary"
        source = self.path / "original"
        make_preflight(source, role, SOURCE, RUNNER, READER, WRITER)
        (source / "db").write_bytes(b"not proof")
        dest = self.path / "proof"
        token, pins = capture.keep_preflight(source, dest, cli.RUNTIMES[role], RUNNER, READER, WRITER, SOURCE)
        self.assertEqual(token, PREFLIGHT_TOKEN)
        self.assertEqual(set(p.name for p in dest.iterdir()), set(capture.PREFLIGHT))
        self.assertEqual(pins, capture.file_map(source, capture.PREFLIGHT))
        with self.assertRaises(ValueError):
            capture.keep_preflight(
                source,
                self.path / "wrong",
                cli.RUNTIMES[role],
                RUNNER,
                READER,
                WRITER,
                {**SOURCE, "ams000/amssys": "a" * 64},
            )
        self.assertFalse((self.path / "wrong").exists())
