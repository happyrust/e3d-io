"""Synthetic files exercise evidence checks only. No native pass is inferred."""
import json
from pathlib import Path
import struct
import shutil
import hashlib
import tempfile
import unittest
from unittest.mock import patch

import move_first_save as first
from write_session_pages import PAGE, allocation, cache_in_session, descriptor, session


def sample(dbno, number):
    data = bytearray(PAGE * 11)
    struct.pack_into(">14I", data, 0, 0, 2, dbno, 1, 1, 0, 0, 0, 0, 0, 10, 1, 4, 512)
    for page, prior, end, ses in [(4, 2, 5, number-1), (10, 4, 10, number)]:
        struct.pack_into(">9I", data, page*PAGE, 3, prior, 1, ses, 0, end, 1, page-1, 1)
    for i, kind, key in [(5, 5, 7618377), (6, 5, 7618377), (7, 7, 0),
                         (8, 5, 230902453), (9, 5, 13387743)]:
        struct.pack_into(">II", data, i*PAGE, kind, key)
    if dbno in (7997, 8000):
        target = (24381, 57737) if dbno == 7997 else (24384, 26732)
        struct.pack_into(">2I", data, 10*PAGE + 36, 6, 1)
        struct.pack_into(">11I", data, 6*PAGE, 5, 7618377, 0, 2, 2, 0, 501, *target, 0, number)
    return data


class PhysicalEvidence(unittest.TestCase):
    def x5(self):
        data = sample(7999, 244)
        # A one-entry leaf points at the X5 branch on data page 7.
        struct.pack_into(">11I", data, 9*PAGE, 5, 13387743, 0, 2, 2, 0, 501,
                         24383, 101743, 7, 0x2001)
        struct.pack_into(">11I", data, 7*PAGE+4, 14, 24383, 101743, 808220,
                         24383, 66458, 7, 15 << 13 | 1, 0, 0, 3 << 14)
        struct.pack_into(">8I", data, 7*PAGE+60, 0x10008, 24383, 101743,
                         0, 0, 0x03BF50D7, 0x0C000001, 1)
        return data, session(data, 10, 244), session(data, 4, 243)

    def test_previous_tail_cannot_supply_cache_for_next_session(self):
        data, latest, prior = self.x5()
        cache_in_session(data, latest, prior, 1)
        for at in (5*PAGE+80, 7*PAGE+200, 8*PAGE+80, 10*PAGE+80):
            invalid = data.copy()
            invalid[at:at+12] = invalid[7*PAGE+80:7*PAGE+92]
            struct.pack_into(">I", invalid, 7*PAGE+80, 0x123456)
            with self.subTest(offset=at), self.assertRaisesRegex(ValueError, "raw cache"):
                cache_in_session(invalid, latest, prior, 1)
        self.assertEqual(allocation(data, 4, 10), dict(leading_claim_pages=2,
                         between_sessions=dict(CLAIM=2, DATA=1, INDEX=1, SPAMAP=1)))
        for key in latest:
            with self.subTest(key=key), self.assertRaises(ValueError):
                cache_in_session(data, dict(latest, **{key: latest[key]+1}), prior, 1)
        with self.assertRaises(ValueError):
            cache_in_session(data, latest, dict(prior, end_page=4), 1)

    def test_index_and_explicit_owner_must_match_the_branch(self):
        data, latest, prior = self.x5()
        for page, offset, value in [(9, 8, 101744), (9, 9, 5), (9, 10, 0x2002),
                                    (7, 3, 101744), (7, 4, 1), (7, 17, 101744),
                                    (7, 15, 0x1000c), (7, 21, 0x08000001)]:
            bad = data.copy()
            struct.pack_into(">I", bad, page*PAGE+offset*4, value)
            with self.subTest(page=page, offset=offset), self.assertRaises(ValueError):
                cache_in_session(bad, latest, prior, 1)
        with self.assertRaises(ValueError):
            cache_in_session(data, latest, prior, True)
        struct.pack_into(">I", data, 7*PAGE+11*4, 6 << 14)
        struct.pack_into(">I", data, 7*PAGE+15*4, 0x1000B)
        data[7*PAGE+92:7*PAGE+104] = data[7*PAGE+80:7*PAGE+92]
        with self.assertRaisesRegex(ValueError, "raw cache"):
            cache_in_session(data, latest, prior, 1)

    def test_continued_explicit_stream_and_cycle(self):
        data, latest, prior = self.x5()
        struct.pack_into(">I", data, 7*PAGE+8*4, 506 << 13 | 1)
        struct.pack_into(">6I", data, 7*PAGE+506*4, 0x10006, 24383, 101743,
                         8, 0x2001, 0x03BF50D7)
        struct.pack_into(">8I", data, 8*PAGE, 7, 0x10007, 24383, 101743, 0, 0, 0x0C000001, 1)
        cache_in_session(data, latest, prior, 1)
        struct.pack_into(">2I", data, 8*PAGE+4*4, 8, 0x2001)
        with self.assertRaises(ValueError):
            cache_in_session(data, latest, prior, 1)

    def test_record_too_short_or_last_word_outside_page(self):
        data, latest, prior = self.x5()
        for index, value in [(1, 10), (1, 9)]:
            bad = data.copy()
            struct.pack_into(">I", bad, 7 * PAGE + index * 4, value)
            with self.assertRaises(ValueError):
                cache_in_session(bad, latest, prior, 1)
        struct.pack_into(">I", data, 9*PAGE + 40, 502 << 13 | 1)
        struct.pack_into(">10I", data, 7*PAGE + 502*4, 10, 24383, 101743, 808220,
                         24383, 66458, 7, 15 << 13 | 1, 0, 0)
        with self.assertRaises(ValueError):
            cache_in_session(data, latest, prior, 1)

    def test_descriptor_refuses_wrong_file_and_extent(self):
        data = sample(7999, 244)
        for index, value in ((0, 3), (2, 8000), (3, 2), (10, 0), (10, 11), (11, 2), (13, 1024)):
            with self.subTest(index=index), self.assertRaises(ValueError):
                bad = data.copy()
                struct.pack_into(">I", bad, index*4, value)
                descriptor(bad, 7999)
        with self.assertRaises(ValueError):
            descriptor(data[:-1], 7999)


class FirstSave(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.archive = self.root / "first-save"
        for name in first.CONTEXT:
            p = self.root / name
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(name, encoding="utf8")
        self.write("pins.json", [{"Hash": "a"*64} for _ in range(8)])
        self.files = {}
        self.rows = []
        for n, role, number in first.PAIRS:
            path = self.root / "native" / first.relative(n)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(sample(n, number))
            self.files[n] = path
            self.rows.append(dict(round=0, lift=50, session=number, db=role,
                                  native=session(path.read_bytes(), 10, number)))
        run = self.root / "native/move-0"
        (run / "tty.pid").write_text("321", encoding="ascii")
        trace = [{"pid": 321, "macro": "run.mac"}, {"module": "core.dll", "sha256": "a" * 64},
                 {"module": "Core3D.dll", "sha256": "a" * 64}, {"exit": 0}]
        (run / "runtime.jsonl").write_text("\n".join(map(json.dumps, trace)), encoding="utf8")
        marker = "MOVE-" + "9" * 32
        branch = '/IO-EQUIP-065/B1'
        commands = ["=24381/57737", "POS E 596.16 S 9475.14 D 5061", branch,
                    "TPOS E 3114.392535356683 S 13150.270902140908 D 3916.8", branch + "/E4",
                    "POS E 7528.578337 S 12872.553871 D 3916.8", "SAVEWORK",
                    "=24381/57737", "Q POS", "Q DESC", branch, "Q TPOS", "Q DESC"]
        macro = ["ONERROR CONTINUE", 'ALPHA LOG "D:/example/native/move-0/attributes.log" OVER', "PREC 6 DP"]
        for command in commands:
            macro.extend([command, "handle any", "  $P PML-ERR $!!error.text", "endhandle"])
        macro.extend(["$P " + marker, "ALPHA LOG END", "FINISH"])
        (run / "run.mac").write_text("\n".join(macro), encoding="ascii")
        log = ["SIMULATED", "EQUIPMENT", "BRANCH", "EQUIPMENT",
               "Position E 596.16mm S 9475.14mm D 5061mm", "Description unset", "BRANCH",
               "Tposition E 3114.392535mm S 13150.270902mm D 3916.8mm", "Description unset", marker]
        (run / "attributes.log").write_text("\n".join(log), encoding="ascii")

    def write(self, name, data):
        (self.root / name).write_text(json.dumps(data), encoding="utf8")

    def freeze(self):
        identity = first.capture(self.root)
        for row in self.rows:
            row["first_save_sha256"] = identity
        self.write("events.json", self.rows)
        return identity

    def test_preserves_originals_after_export_and_continuation(self):
        identity = self.freeze()
        for n, path in self.files.items():
            self.assertNotEqual(path.stat().st_ino, (self.archive / first.relative(n)).stat().st_ino)
            path.write_bytes(sample(n, 9999))
        self.assertEqual(len(first.verify(self.archive, self.root, identity)), 2)
        with self.assertRaises(ValueError):
            self.freeze()
        self.assertEqual(first.digest(self.archive / "capture.json"), identity)

    def test_late_repeated_or_incomplete_pair_is_refused(self):
        for name in ("export-0", "move-1"):
            directory = self.root / "native" / name
            directory.mkdir()
            with self.assertRaises(ValueError):
                first.capture(self.root)
            directory.rmdir()
        p = self.files[8000]
        for data in (sample(7997, 1216), sample(8000, 1217), sample(8000, 1216)[:-1]):
            p.write_bytes(data)
            with self.assertRaises(ValueError):
                first.capture(self.root)
            self.assertFalse(self.archive.exists())
        p.unlink()
        with self.assertRaises((ValueError, OSError)):
            first.capture(self.root)
        self.assertFalse(self.archive.exists())

    def test_new_receipt_tracks_owner_and_splits_previous_tail(self):
        identity = self.freeze()
        rows = first.verify(self.archive, self.root, identity)
        self.assertEqual([row["claim"]["refno"] for row in rows], ["24381/57737", "24384/26732"])
        for row in rows:
            self.assertEqual(row["previous_tail"], {"CLAIM": 1})
            self.assertEqual(row["appended"]["CLAIM"], 1)
            self.assertEqual(row["claim"]["session"], row["head"]["sesno"])

    def test_stale_target_claim_never_publishes_a_new_receipt(self):
        for n, _, number in first.PAIRS:
            original = self.files[n].read_bytes()
            data = bytearray(original)
            struct.pack_into(">I", data, 6*PAGE+40, number - 1)
            self.files[n].write_bytes(data)
            with self.assertRaisesRegex(ValueError, "stale first-save"):
                first.capture(self.root)
            self.assertFalse(self.archive.exists())
            self.files[n].write_bytes(original)

    def test_old_receipt_retains_exact_hash_contract(self):
        self.freeze()
        p = self.archive / "capture.json"
        receipt = json.loads(p.read_bytes())
        receipt["format"] = "ams-first-save/1"
        for row in receipt["databases"]:
            for key in ("claim", "previous_tail", "previous_end_page", "appended",
                        "previous_leading_claim", "appended_leading_claim"):
                row.pop(key)
        p.write_text(json.dumps(receipt), encoding="utf8")
        digest = first.digest(p)
        for event in self.rows:
            event["first_save_sha256"] = digest
        self.write("events.json", self.rows)
        self.assertEqual(first.verify(self.archive, self.root, digest), receipt["databases"])

    def test_archive_verification_detects_mutations_and_cross_run_mix(self):
        identity = self.freeze()
        verify = lambda: first.verify(self.archive, self.root, identity)
        verify()
        for path in [self.archive / first.relative(7997), self.archive / first.relative(8000),
                     self.archive / "capture.json", *[self.root / name for name in first.CONTEXT]]:
            original = path.read_bytes()
            changed = bytearray(original)
            changed[-2] ^= 1
            path.write_bytes(changed)
            with self.subTest(name=path.name), self.assertRaises(ValueError):
                verify()
            path.write_bytes(original)
        self.write("events.json", self.rows[:1])
        with self.assertRaises(ValueError):
            verify()
        self.write("events.json", self.rows + self.rows[:1])
        with self.assertRaises(ValueError):
            verify()
        self.rows[0]["native"]["index_root"] -= 1
        self.write("events.json", self.rows)
        with self.assertRaises(ValueError):
            verify()

    def test_relocated_capture_and_external_digest(self):
        identity = self.freeze()
        self.write("first-save-pin.json", {"sha256": identity})
        with tempfile.TemporaryDirectory() as tmp:
            reference = Path(tmp).resolve() / "relocated"
            shutil.copytree(self.root, reference)
            shutil.rmtree(reference / "native/AvevaMarineSample")
            pair = reference / "first-save"
            self.assertEqual(first.verify(pair, reference, identity), first.verify(self.archive, self.root, identity))
            with self.assertRaises(ValueError):
                first.verify(pair, reference, "a" * 64)
            (reference / "first-save-pin.json").write_text('{"sha256":"other"}')
            with self.assertRaises(ValueError):
                first.verify(pair, reference, identity)

    def test_bad_runtime_does_not_publish_and_never_changes_inputs(self):
        run = self.root / "native/move-0"
        for name, old, new in [
            ("tty.pid", "321", "322"),
            ("runtime.jsonl", '"exit": 0', '"exit": false'),
            ("runtime.jsonl", '"pid": 321', '"pid": 0,"pid": 321'),
            ("runtime.jsonl", '"core.dll"', '"other.dll"'),
            ("run.mac", "SAVEWORK", "Q REFNO"),
            ("attributes.log", "Description unset", "Description wrong"),
        ]:
            path = run / name
            original = path.read_bytes()
            changed = original.replace(old.encode(), new.encode(), 1)
            self.assertNotEqual(changed, original)
            path.write_bytes(changed)
            with self.subTest(name=name), self.assertRaises(ValueError):
                first.capture(self.root)
            self.assertEqual(path.read_bytes(), changed)
            self.assertFalse(self.archive.exists())
            path.write_bytes(original)

    def test_recheck_rejects_unpinned_or_swapped_pair_before_opening_databases(self):
        from recheck_equipment_move import check_first_save_inputs

        identity = self.freeze()
        self.write("preview.json", {"dependencies": {"files": {"sample": {"sha256": "a"}}}})
        for event in self.rows:
            event["native"].update(user="sample", comment="test")
        self.write("events.json", self.rows)
        calls = [(0, {"newest": row["session"], "sessions": [row["native"]]}) for row in self.rows]
        with patch("recheck_equipment_move.run", side_effect=calls) as reader:
            with self.assertRaises(ValueError):
                check_first_save_inputs(None, {"sample": "a"}, self.archive, self.root)
            with self.assertRaises(ValueError):
                check_first_save_inputs(None, {"sample": "a"}, self.archive, self.root, first_save_sha256="0"*64)
            self.assertEqual(reader.call_count, 0)
            self.assertEqual(check_first_save_inputs(None, {"sample": "a"}, self.archive, self.root,
                             first_save_sha256=identity), self.rows[0]["native"])
            self.assertEqual(reader.call_count, 2)
            file = self.archive / first.relative(7997)
            file.write_bytes(self.files[8000].read_bytes())
            with self.assertRaises(ValueError):
                check_first_save_inputs(None, {"sample": "a"}, self.archive, self.root, first_save_sha256=identity)
            self.assertEqual(reader.call_count, 2)

    def test_pending_database_and_invalid_module_hash_never_publish(self):
        marker = self.files[8000].with_name(".ams8000_0001.e3dio-pending")
        marker.write_bytes(b"unresolved")
        with self.assertRaisesRegex(ValueError, "unresolved"):
            self.freeze()
        self.assertEqual(marker.read_bytes(), b"unresolved")
        marker.unlink()
        self.write("pins.json", [{"Hash": "bad"} for _ in range(8)])
        with self.assertRaisesRegex(ValueError, "runtime pins"):
            self.freeze()
        self.assertFalse(self.archive.exists())

    def test_detached_archive_with_independent_digest_and_no_local_copy(self):
        from verify_equipment_move_evidence import audit_first_save

        identity = self.freeze()
        self.write("first-save-pin.json", {"sha256": identity})
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp).resolve() / "detached"
            self.archive.rename(archive)
            expected = first.verify(archive, self.root, identity)
            self.assertEqual(audit_first_save(self.root, self.rows, identity, archive), expected)
            with self.assertRaisesRegex(ValueError, "independent"):
                audit_first_save(self.root, self.rows, None, archive)
            with self.assertRaises((ValueError, OSError)):
                audit_first_save(self.root, self.rows, identity, None)
            self.archive.mkdir()
            shutil.copyfile(archive / "capture.json", self.archive / "capture.json")
            self.assertIsNone(audit_first_save(self.root, self.rows, None, None))
            self.assertEqual(audit_first_save(self.root, self.rows, identity, archive), expected)
            (archive / first.relative(8000)).unlink()
            with self.assertRaises((ValueError, OSError)):
                audit_first_save(self.root, self.rows, identity, archive)

    def test_window_closing_during_capture_stops_publication(self):
        original_copy = shutil.copyfileobj
        for marker in (self.root / "native/export-0", self.root / "native/move-1",
                       self.files[7997].with_name(".ams7997_0001.e3dio-pending")):
            def copy_and_mark(src, dst, **kwargs):
                original_copy(src, dst, **kwargs)
                marker.touch()

            with self.subTest(marker=marker.name), patch("move_first_save.shutil.copyfileobj", copy_and_mark):
                with self.assertRaises(ValueError):
                    first.capture(self.root)
                self.assertFalse(self.archive.exists())
                marker.unlink()

    def test_capture_and_verification_cli(self):
        import subprocess
        import sys

        def run(*args, expected=0):
            result = subprocess.run([sys.executable, "-s", "-B", first.__file__, *map(str, args)],
                                    timeout=30, capture_output=True, text=True)
            self.assertEqual(result.returncode, expected, result.stderr)
            if expected:
                self.assertIn("UNJUDGED", result.stderr)
            return result.stdout.strip()

        identity = run("capture", self.root)
        self.assertEqual(identity, first.digest(self.archive / "capture.json"))
        self.write("first-save-pin.json", {"sha256": identity})
        for row in self.rows:
            row["first_save_sha256"] = identity
        self.write("events.json", self.rows)
        args = ("verify", self.root, "--sha256", identity)
        result = json.loads(run(*args, "--before-export"))
        self.assertEqual([row["head"]["sesno"] for row in result], [525, 1216])
        self.files[7997].write_bytes(sample(7997, 526))
        run(*args, "--before-export", expected=2)
        self.assertEqual(json.loads(run(*args)), result)
        run("verify", self.root, "--sha256", "f" * 64, expected=2)
        with tempfile.TemporaryDirectory() as tmp:
            detached = Path(tmp).resolve() / "first"
            self.archive.rename(detached)
            run(*args, expected=2)
            self.assertEqual(json.loads(run(*args, "--archive", detached)), result)
            run(*args, "--archive", detached, "--before-export", expected=2)
            (detached / first.relative(7997)).write_bytes(sample(7997, 525)[:-1])
            run(*args, "--archive", detached, expected=2)

    def test_copy_failure_never_publishes_a_partial_pair(self):
        original = {n: first.digest(p) for n, p in self.files.items()}
        with patch("move_first_save.shutil.copyfileobj", side_effect=OSError("short copy")):
            with self.assertRaises(OSError):
                first.capture(self.root)
        self.assertFalse(self.archive.exists())
        self.assertFalse(list(self.root.glob(".first-save-*")))
        self.assertEqual(original, {n: first.digest(p) for n, p in self.files.items()})


class TraceEvidence(unittest.TestCase):
    def test_runtime_requires_pid_and_exact_module_trace(self):
        from verify_x5_sessions import check_runtime

        pins = {"core.dll": "a"*64, "core3d.dll": "b"*64}
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve()
            pid = folder / "runner.pid"
            trace = folder / "runtime.jsonl"
            pid.write_text("456\n", encoding="ascii")
            lines = [{"pid": 456, "macro": "run.mac"}, {"module": "core.dll", "sha256": pins["core.dll"]},
                     {"module": "Core3D.dll", "sha256": pins["core3d.dll"]}, {"exit": 0}]
            def write(records):
                trace.write_text("\n".join(map(json.dumps, records)), encoding="utf8")
                return {"runtime_sha256": hashlib.sha256(trace.read_bytes()).hexdigest().upper(),
                        "pid_sha256": hashlib.sha256(pid.read_bytes()).hexdigest().upper()}

            row = write(lines)
            self.assertEqual(check_runtime(folder, row, pins), 456)
            for index, fields in [(0, {"pid": 455}), (0, {"macro": "read.mac"}), (3, {"exit": False}),
                                  (1, {"sha256": pins["core3d.dll"]}), (2, {"module": "core.dll"})]:
                changed = list(lines)
                changed[index] = dict(lines[index], **fields)
                altered = write(changed)
                with self.subTest(fields=fields), self.assertRaises(ValueError):
                    check_runtime(folder, altered, pins)
            write(lines)
            pid.write_text("457", encoding="ascii")
            with self.assertRaises(ValueError):
                check_runtime(folder, row, pins)
