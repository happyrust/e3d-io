"""No database or native runtime needed to exercise the evidence transaction."""
from pathlib import Path
import tempfile
import unittest

from write_g1_capture import digest, publish, snapshot
from write_evidence import document_hash


class Capture(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name).resolve() / "candidate"
        self.folder.mkdir()
        self.source = self.folder.parent / "source"
        self.source.mkdir()
        self.file = self.source / "input"
        self.file.write_bytes(b"before")
        self.target = self.folder / "scenarios" / "test"

    def collect(self, check):
        def entries():
            return [("sub/input", self.file)]

        return publish(self.folder, self.target, (self.source,), entries, check, kind="test")

    def test_changed_source_does_not_publish_or_consume_slot(self):
        def change(stage, pin):
            self.assertEqual(pin, document_hash({"sub/input": digest(stage / "sub/input")}))
            self.file.write_bytes(b"after")

        with self.assertRaisesRegex(ValueError, "changed"):
            self.collect(change)
        self.assertFalse(list(self.folder.iterdir()))
        self.assertEqual(self.collect(lambda stage, _: (stage / "sub/input").read_bytes()), b"after")

    def test_never_overwrites_concurrent_destination(self):
        def compete(_stage, _pin):
            self.target.mkdir(parents=True)
            (self.target / "owned").write_bytes(b"other")

        with self.assertRaisesRegex(ValueError, "already present"):
            self.collect(compete)
        self.assertEqual((self.target / "owned").read_bytes(), b"other")
        self.assertFalse((self.target / "sub").exists())
        self.assertFalse(list(self.folder.glob(".collect-*")))

    def test_axis_bucket_and_wrapped_minimum_are_recomputed(self):
        from write_change_facts import _bucket
        for key, lo, hi, expected in (
            (1300000000, [0, 0, 0], [50, 50, 50], (2, 1)),
            (1399999999, [0, 0, -50000001], [600, 600, -49999401], (2, 2)),
            (600000000, [0, 0, 0], [300000, 250000, 200000], (0, 6)),
        ):
            entry = [key, 24381, 57801, 0, *[n % 2**32 for n in lo+hi], 0]
            self.assertEqual(_bucket(entry), expected)
            entry[0] += 1
            with self.assertRaises(ValueError):
                _bucket(entry)

    def test_duplicate_traversal_and_hard_link_are_refused(self):
        for name in ["../outside", "/root", "X:/abs", "a:b", "sub/./file", "sub/File"]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                snapshot([("sub/file", self.file), (name, self.file)])
        alias = self.source / "alias"
        alias.hardlink_to(self.file)
        with self.assertRaises(ValueError):
            self.collect(lambda *_: None)
        self.assertFalse(list(self.folder.iterdir()))
