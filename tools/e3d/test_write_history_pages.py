"""Physical AMS page checks. These short files are synthetic and never native captures."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

import write_history_pages as audit
from write_session_pages import PAGE, session


def put(data, page, off, *values):
    struct.pack_into(f">{len(values)}I", data, PAGE * page + 4 * off, *values)


def move():
    data = bytearray(11 * PAGE)
    put(data, 0, 0, 0, 2, 7997, 1, 1, 0, 0, 0, 0, 0, 10, 1, 4, 512)
    put(data, 4, 0, 3, 2, 1, 524, 0, 5, 1, 3, 1)
    put(data, 5, 0, 5, audit.CLAIM)
    put(data, 6, 0, 7)
    put(data, 7, 0, 5, 13387743)
    put(data, 8, 0, 5, audit.CLAIM, 0, 2, 2, 0, 497, 24381, 57737, 4, 525, 24381, 57738, 0, 65)
    put(data, 9, 0, 5, audit.CLAIM, 1, 2, 2, 0, 501, audit.START, audit.START, 8, 1)
    put(data, 10, 0, 3, 4, 1, 525, 0, 10, 1, 7, 1, 9, 1)
    put(data, 10, 508, 524, 0)
    return data


class PhysicalHistory(unittest.TestCase):
    def test_distinguish_previous_tail_from_current_claim(self):
        data = move()
        row, = audit.window(data, 7997, 525, 525)
        self.assertEqual(row["previous_tail"], {"CLAIM": 1})
        self.assertEqual(row["appended"], {"DATA": 1, "INDEX": 1, "CLAIM": 2})
        self.assertEqual(row["previous_leading_claim"], 1)
        self.assertEqual(row["appended_leading_claim"], 0)
        self.assertEqual(row["claim"], dict(refno="24381/57737", pages=[9, 8], owner=4, session=525))
        partial = audit.split_allocation(data[4*PAGE:], 4, 5, 10, origin=4)
        self.assertEqual(partial, {k: row[k] for k in partial})
        for end in (3, 10, True):
            with self.assertRaises(ValueError):
                audit.split_allocation(data, 4, end, 10)

    def test_wrong_root_level_extent_count_key_or_target_is_rejected(self):
        for page, off, value in ((10, 9, 1), (10, 10, 2), (9, 2, 2), (9, 10, 2),
                                 (9, 9, 9), (9, 9, 10), (8, 1, 13387743), (8, 3, 1),
                                 (8, 6, 496), (8, 6, 513), (8, 8, 57736), (8, 12, 57737),
                                 (8, 10, 526), (8, 10, 0), (10, 508, 523), (10, 509, 15)):
            data = move()
            put(data, page, off, value)
            # A real-looking entry in unallocated space must never rescue an invalid lookup.
            put(data, 8, 200, 24381, 57737, 4, 525)
            with self.subTest(cell=(page, off, value)), self.assertRaises(ValueError):
                audit.window(data, 7997, 525, 525)

    def test_child_and_key_must_belong_to_selected_range(self):
        data = move()
        put(data, 9, 6, 497, audit.START, audit.START, 8, 1, 24381, 57738, 6, 1)
        with self.assertRaisesRegex(ValueError, "range"):
            audit.window(data, 7997, 525, 525)
        put(data, 9, 12, 57739)
        self.assertEqual(audit.window(data, 7997, 525, 525)[0]["claim"]["session"], 525)
        put(data, 9, 13, 8)
        with self.assertRaises(ValueError):
            audit.window(data, 7997, 525, 525)

    def test_stored_spatial_keys_come_from_reachable_pages(self):
        data = move()
        head = session(data, 10, 525)
        put(data, 10, 199, 1, audit.SPAMAP, 9, 1)
        put(data, 9, 0, 5, audit.SPAMAP, 1, 4, 7, 1, 499, *([audit.START] * 4), 8, 1)
        entry = [99, 24383, 101744, 0, 1, 2, 3, 4, 5, 6, 2]
        put(data, 8, 0, 5, audit.SPAMAP, 0, 4, 7, 1, 494, *entry)
        other = entry.copy()
        other[3] = 1
        put(data, 8, 18, *other)
        put(data, 5, 0, 5, audit.SPAMAP, 0, 4, 7, 1, 494, *other)
        self.assertEqual(audit.spatial_entries(data, head), dict(root_page=9, pages=2, entries=[entry]))
        branch = [entry[0], 24383, 101743, 1, *entry[4:]]
        self.assertEqual(audit.spatial_entries(data, head, (24383, 101743))["entries"], [])
        mixed = bytearray(data)
        put(mixed, 8, 6, 512 - 7 - 22, *branch, *entry)
        self.assertEqual(audit.spatial_entries(mixed, head, (24383, 101743))["entries"], [branch])
        self.assertEqual(audit.spatial_entries(mixed, head)["entries"], [entry])
        put(data, 8, 6, 483)
        self.assertEqual(audit.spatial_entries(data, head)["entries"], [entry, other])
        for p, k, value in ((10, 199, 0), (10, 199, 200), (10, 202, 3), (9, 11, 9),
                            (8, 21, 0), (8, 6, 482), (8, 2, 1)):
            bad = data.copy()
            put(bad, p, k, value)
            with self.subTest(cell=(p, k)), self.assertRaises(ValueError):
                audit.spatial_entries(bad, head)
        put(data, 10, 199, 2, audit.SPAMAP, 9, 1, audit.SPAMAP, 8, 1)
        with self.assertRaises(ValueError):
            audit.spatial_entries(data, head)

    def test_bad_window_or_wrong_file_cannot_be_scored(self):
        for args in [(8000, 525, 525), (7997, 524, 524), (7997, 526, 525), (7997, 0, 525),
                     (7997, 400, 525), (7997, True, 525), (7997, 525, 525.0)]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                audit.window(move(), *args)

    def test_digest_and_pinned_cli_skip_no_data(self):
        with tempfile.TemporaryDirectory() as temp:
            db = Path(temp).resolve() / "ams7997_0001"
            data = move()
            db.write_bytes(data)
            sha = hashlib.sha256(data).hexdigest()
            argv = [sys.executable, "-s", "-B", audit.__file__, "--db", str(db),
                    "--first", "525", "--last", "525", "--dbno", "7997", "--sha256", sha]
            result = subprocess.run(argv, capture_output=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout)["sessions"][0]["claim"]["owner"], 4)
            put(data, 8, 9, 0)
            db.write_bytes(data)
            result = subprocess.run(argv, capture_output=True, timeout=30)
            self.assertEqual(result.returncode, 2)
            self.assertIn(b"digest", result.stderr)
            self.assertEqual(db.read_bytes(), data)

    def test_hard_link_refused(self):
        with tempfile.TemporaryDirectory() as temp:
            db = Path(temp).resolve() / "original"
            db.write_bytes(move())
            link = db.with_name("alias")
            link.hardlink_to(db)
            with self.assertRaises(ValueError):
                audit.read_database(link, hashlib.sha256(move()).hexdigest())

    def test_cached_branch_attribute_cannot_be_replaced_by_a_neighbour(self):
        from test_write_first_save import PhysicalEvidence
        data, current, prior = PhysicalEvidence().x5()
        self.assertEqual(audit.indexed_cache(data, current, prior), 1)
        put(data, 7, 3, 101742)
        with self.assertRaises(ValueError):
            audit.indexed_cache(data, current, prior)
