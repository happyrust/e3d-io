"""The 1214 comparison must never silently claim the original SDK baseline."""
from pathlib import Path
import tempfile
import unittest

import prepare_write_1214 as local


class LocalHistory(unittest.TestCase):
    def test_unpinned_data_cannot_create_a_comparison(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            sample = home / "db" / "ams8000_0001"
            sample.parent.mkdir()
            sample.write_bytes(b"wrong sample")
            source = home / "original"
            source.mkdir()
            dest = home / "new"
            with self.assertRaises(ValueError):
                local.prepare(sample, source, dest)
            self.assertFalse(dest.exists())
            self.assertEqual(sample.read_bytes(), b"wrong sample")

    def test_existing_inputs_are_never_overwritten(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            existing = home / "original"
            existing.mkdir()
            sentinel = existing / "unchanged"
            sentinel.write_bytes(b"keep")
            for output in (existing, existing / "nested", home / "db" / "bad"):
                with self.assertRaises(ValueError):
                    local.prepare(home / "db" / "ams8000_0001", existing, output)
            self.assertEqual(sentinel.read_bytes(), b"keep")
            self.assertEqual(list(existing.iterdir()), [sentinel])

    def test_incomplete_original_scenarios_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp).resolve()
            (source / "scenarios.yaml").write_bytes(b"unrelated")
            with self.assertRaises(ValueError):
                local.pinned_scenarios(source)

    def test_missing_session_never_produces_a_report(self):
        raw = bytearray(2048)
        for i, value in [(2, 8000), (13, 512)]:
            raw[4*i:4*i+4] = value.to_bytes(4, "big")
        with self.assertRaisesRegex(ValueError, "session"):
            local.audit(raw)
