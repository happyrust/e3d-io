import hashlib
import json
from pathlib import Path
import struct
import tempfile
import zipfile
import unittest

import check_pml_readback as cli
from pml_session import committed_sessions, parse_stamp, session_page, verify_stamp
from test_write_pml_readback import HISTORY, TOKEN, evidence, sample_log


def page(number=1215):
    raw = bytearray(2048)
    struct.pack_into(">9I", raw, 0, 3, 19, 1, number, 0xFFFFFFFF, 23, 1, 21, 1)
    struct.pack_into(">5I", raw, 48, 4, 2026, 10, 5 * 24 + 21, 49 * 60 + 35)
    for pos, text in ((120, "e3dio"), (160, "e3d-io 写路径门：中文 NAME / DESC / 会话注释")):
        data = text.encode()
        struct.pack_into(">I", raw, pos, (len(data) + 3) // 4)
        raw[pos + 4:pos + 4 + len(data)] = data
    return raw


class SessionEvidence(unittest.TestCase):
    def test_archived_session_is_local_minute_not_second(self):
        lines = (HISTORY / "tty-logs/70_sessions.log").read_text(encoding="utf-8-sig").splitlines()
        stamp = parse_stamp(lines[-2])
        record = session_page(page(number=656), 656, 23, 19, 23)
        self.assertEqual(stamp["date"], "2026-10-05T21:49")
        self.assertEqual(record["date"], "2026-10-05T21:49:35")
        verify_stamp(lines[-2], record, "8000")
        for edit in ("21:49", "e3dio", "中文 NAME", "5 Oct 2026"):
            with self.subTest(edit=edit), self.assertRaises(ValueError):
                verify_stamp(lines[-2].replace(edit, "unrelated"), record, "8000")

    def test_session_number_collision_with_another_save_is_rejected(self):
        # Same 8000/656; the two sessions represent different operations.
        line = (HISTORY / "tty-logs/70_sessions.log").read_text(encoding="utf-8-sig").splitlines()[-2]
        unrelated = dict(date="2026-10-23T13:06:15", user="dpc",
                         comment="incr e2e 2026-10-23: EQUI 24384/24776 U 1400 -> 53400 (R224 -> R000)")
        with self.assertRaisesRegex(ValueError, "8000"):
            verify_stamp(line, unrelated, "8000")

    def test_match_only_with_correct_user_date_and_whole_comment(self):
        data = evidence("create")
        raw = sample_log("create")
        for before, after in ((b"14:30", b"14:31"), (b"1 Oct", b"2 Oct"), (b"2026", b"2025"),
                              (b"example", b"Example"), (b"parser input", b"parser"),
                              (b"synthetic parser", b"synthetic  parser")):
            for db in ("8000", "7997"):
                with self.subTest(db=db, before=before), self.assertRaisesRegex(ValueError, db):
                    a, b = raw.split(b"DATABASE 7997")
                    if db == "8000":
                        a = a.replace(before, after, 1)
                    else:
                        b = b.replace(before, after, 1)
                    cli.verify_log(data, a + b"DATABASE 7997" + b, TOKEN)

    def test_pml_timestamp_grammar_uses_no_machine_locale(self):
        line = " Date:  2:30  5 Oct 2026 User: dpc Description: 真实备注 / 3.6"
        self.assertEqual(parse_stamp(line), {"date":"2026-10-05T02:30", "user":"dpc",
                                             "comment":"真实备注 / 3.6"})
        for value in ("Date:", line.replace("Oct", "Okt"), line.replace("5 Oct", "31 Feb"),
                      line.replace("2:30", "24:00"), line.replace("2:30", "2:60"),
                      line.replace("User: dpc", "User:"), line.replace("Description:", "Comment:")):
            with self.subTest(value=value), self.assertRaises(ValueError):
                parse_stamp(value)

    def test_invalid_page_not_accepted(self):
        for offset, value in ((0, 2), (4, 18), (8, 2), (12, 1214), (20, 22), (24, 2),
                              (48, 3), (56, 13), (60, 0), (64, 3600), (120, 10), (160, 159)):
            raw = page()
            struct.pack_into(">I", raw, offset, value)
            with self.subTest(offset=offset), self.assertRaises(ValueError):
                session_page(raw, 1215, 23, 19, 23)
        raw = page()
        raw[126] = 0
        for data in (raw, raw[:170]):
            with self.assertRaises(ValueError):
                session_page(data, 1215, 23, 19, 23)

    def test_both_raw_and_snapshot_paths_verify_every_appended_byte(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            project = folder / "AvevaMarineSample"
            (project / "ams000").mkdir(parents=True)
            entries, hashes, data, chunks = [], {}, {}, {}
            for db, number in (("8000", 1215), ("7997", 532)):
                tail = bytes(2048) + page(number=number)
                raw = bytes(22 * 2048) + tail
                (project / cli.DESIGN[db]).write_bytes(raw)
                hashes[db] = hashlib.sha256(raw).hexdigest()
                expected = dict(session=number, page=23, end=23, bytes=len(raw), sha256=hashes[db],
                                appended_sha256=hashlib.sha256(tail).hexdigest())
                entries.append(dict(dbno=int(db), page=19, end=21, previous=number-1, expected=expected))
                data[db] = dict(length=len(raw), pages=[22, 23], after=hashes[db])
                chunks[db] = tail
            def archive():
                with zipfile.ZipFile(folder / "post-write.zip", "w") as bundle:
                    meta = dict(format="ams-readback-pages/1", operation_id="operation", databases=data)
                    bundle.writestr("snapshot.json", json.dumps(meta))
                    for key, value in chunks.items():
                        bundle.writestr(key + ".pages", value)

            archive()
            actual = committed_sessions(folder, entries, "operation", hashes, project)
            self.assertEqual(actual, committed_sessions(folder, entries, "operation", hashes))
            self.assertEqual(actual["7997"]["user"], "e3dio")
            with self.assertRaises(ValueError):
                committed_sessions(folder, entries, "another", hashes)
            # A modified page before the session head must also invalidate the read.
            chunks["7997"] = b"x" + chunks["7997"][1:]
            archive()
            with self.assertRaisesRegex(ValueError, "7997: changed"):
                committed_sessions(folder, entries, "operation", hashes)
            chunks["7997"] = chunks["7997"][2048:]
            data["7997"]["pages"] = [23]
            archive()
            with self.assertRaisesRegex(ValueError, "7997: missing"):
                committed_sessions(folder, entries, "operation", hashes)
            with (project / cli.DESIGN["8000"]).open("r+b") as dest:
                dest.seek(23 * 2048 + 125)
                dest.write(b"X")
            with self.assertRaisesRegex(ValueError, "8000: changed"):
                committed_sessions(folder, entries, "operation", hashes, project)

    def test_session_proof_may_not_be_omitted(self):
        for key in ("8000", "7997"):
            data = evidence("create")
            del data["session_details"][key]
            with self.assertRaisesRegex(ValueError, "both committed sessions"):
                cli.verify_log(data, sample_log("create"), TOKEN)
