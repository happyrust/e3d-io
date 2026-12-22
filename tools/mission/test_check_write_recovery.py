"""Self-contained controls for the publication log checker."""
import json
import unittest

import check_write_recovery as check


def exercise():
    lines = []
    for mode, (prefix, field, version, dbnos) in check.MODES.items():
        for phase, (status, a, b) in check.CUTS.items():
            key = mode + "/" + (prefix + "_" if phase in check.PREFIXED else "") + phase
            event = dict(status=status, replay_allowed=False)
            if a is None:
                event["reason"] = "incomplete journal tail"
            else:
                event[field] = version
                event["operation_id"] = key
                rows = event["databases"] = []
                for i, (dbno, flags) in enumerate(zip(dbnos, [a, b])):
                    published = phase in {"committed-peer", "published-peer", "verified",
                                          "cleared-primary", "cleared-peer"} or (
                        i == 0 and phase in {"committed-primary", "published-primary", "publishing-peer"})
                    changed = published or flags[1] == "1" or phase == "appended-peer" or (
                        i == 0 and phase == "appended-primary")
                    state = "original" if mode == "change" else "not_published"
                    if changed:
                        state = "published" if published else (
                            "staged" if flags[1] == "1" else "indeterminate")
                    rows.append(dict(dbno=dbno, state=state, old_head_visible=not published,
                                     session=dbno + int(published), bytes=8 if changed else 4,
                                     sha256=("b" if changed else "a") * 64, page1_changed=False,
                                     **{f: bit == "1" for f, bit in zip(check.FLAGS, flags)}))
            lines.append(f"cli {key}: {json.dumps(event)}")
            lines.append(f"cut {key}: {status}")
            if phase in check.RESTORED:
                lines.append(f"restored {key}: both old sessions verified")
        lines.append(f"recovery {mode}: verified original backup set, damaged and overlapping copies refused")
    lines.extend(["test write::project::interrupted_project_publication ... ok",
                  "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out"])
    return "\n".join(lines)


def full_proof(mode):
    _, _, _, dbnos = check.MODES[mode]
    rows = [dict(dbno=n, session=n, file=f"AMS/ams000/ams{n}_0001", bytes=4,
                 sha256="a"*64, page=5) for n in dbnos]
    return dict(format="project-restore/1", status="restored_project", source_status="partial",
                operation_id=f"{mode}/published-primary", files=2499, replay_allowed=False,
                plan_sha256=("1" if mode == "change" else "2")*64,
                journal_sha256=("3" if mode == "change" else "4")*64, databases=rows)


def proof_lines(mode, digest="f"*64, **changes):
    record = dict(full_proof(mode), **changes)
    key = f"{mode}/published-primary"
    victim = "SCB/scb000/scbcom" if mode == "change" else "restore.json"
    return (f"replacement {key}: {victim} unconfirmed, output retained\n"
            f"full-proof {key}: {json.dumps(dict(receipt=record, manifest_sha256=digest))}")


class PublicationLog(unittest.TestCase):
    def test_complete(self):
        result = check.verify(exercise())
        self.assertEqual(result["cuts"], 40)
        self.assertEqual(result["restored_pairs"], 16)
        self.assertEqual(result["outcomes"], {"not_committed": 16, "partial": 6,
                                               "indeterminate": 16, "verified": 2})

    def test_full_recovery_needs_both_operations(self):
        old = exercise()
        rows = [f"full-project {mode}/published-primary: 2499 files match, source unchanged"
                for mode in check.MODES]
        counts = old + "\n" + "\n".join(rows)
        with self.assertRaises(ValueError):
            check.verify(counts, project_files=2499)
        self.assertNotIn("full_projects", check.verify(counts))
        base = counts + "\n" + proof_lines("change") + "\n"
        complete = base + proof_lines("move")
        result = check.verify(complete, project_files=2499, manifest_sha256="f"*64)
        with self.assertRaises(ValueError):
            check.verify(complete, project_files=2499, manifest_sha256="0"*64)
        for change in ({"operation_id": "change/published-primary"}, {"replay_allowed": True},
                       {"source_status": "verified"}, {"files": True}, {"plan_sha256": "1"*64},
                       {"journal_sha256": "3"*64}, {"digest": "d"*64}, {"databases": []}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check.verify(base + proof_lines("move", **change), project_files=2499)
        for name, value in (("dbno", 8000), ("session", 999), ("sha256", "d"*64),
                            ("bytes", 99), ("page", False), ("file", "../ams7997_0001")):
            rows_bad = full_proof("move")["databases"]
            rows_bad[0][name] = value
            with self.subTest(field=name), self.assertRaises(ValueError):
                check.verify(base + proof_lines("move", databases=rows_bad), project_files=2499)
        self.assertEqual(result["full_projects"], {"change": 2499, "move": 2499})
        self.assertNotIn("full_projects", check.verify(old))
        with self.assertRaises(ValueError):
            check.verify(old, project_files=2499)
        for bad in (old + "\n" + rows[0], complete + "\n" + rows[0],
                    complete.replace("2499", "2498", 1),
                    complete.replace("source unchanged", "source changed"),
                    complete.replace("output retained", "output removed"),
                    complete.replace("full-project move/published-primary", "full-project move/marked"),
                    complete.replace("2499", "0")):
            with self.subTest(bad=bad[-148:]), self.assertRaises(ValueError):
                check.verify(bad)
        for wrong in (2498, 0, -1, True):
            with self.subTest(count=wrong), self.assertRaises(ValueError):
                check.verify(complete, project_files=wrong)

    def test_serial_libtest_preserves_first_cli_event(self):
        name = "test write::project::interrupted_project_publication ... "
        normal = exercise()
        serial = name + normal.replace(name + "ok\n", "ok\n")
        self.assertEqual(check.verify(serial), check.verify(normal))
        for invalid in (serial.replace("\nok\n", "\nFAILED\n"),
                        serial.replace("\nok\n", "\nok\nok\n"),
                        serial.replace("publication ... cli", "publication ... cut", 1),
                        name + serial, serial + "\n" + name + "ok"):
            with self.assertRaises(ValueError):
                check.verify(invalid)

    def test_duplicate_missing_malformed_or_mixed_logs(self):
        text = exercise()
        lines = text.splitlines()
        for sample in (text + "\n" + lines[0], text + "\n" + text, "\n".join(lines[1:]),
                       "\n".join(lines[:-1]), text.replace("restored move/marked:", "lost move/marked:"),
                       text.replace("incomplete journal tail", "missing file"),
                       text.replace("cut change/marked: not_committed", "cut change/marked: partial"),
                       text.replace('"replay_allowed": false', '"replay_allowed": false, "replay_allowed": false', 1),
                       text.replace("recovery change:", "ignored change:")):
            with self.assertRaises(ValueError):
                check.verify(sample)

    def test_bad_cli_participant_and_confirmation(self):
        text = exercise()
        key = "cli change/published-primary: "
        line = next(line for line in text.splitlines() if line.startswith(key))
        for path, value in [
            (["status"], "verified"), (["replay_allowed"], 0), (["replay_allowed"], True),
            (["operation_id"], "change/marked"), (["journal_format"], "project/3"),
            (["databases", 0, "dbno"], 7997), (["databases", 0, "session"], 8000),
            (["databases", 0, "old_head_visible"], True), (["databases", 0, "bytes"], 4),
            (["databases", 1, "pending_marker"], False), (["databases", 1, "state"], "published"),
            (["databases", 1, "publication_confirmed"], True), (["databases", 1, "append_verified"], False),
            (["databases", 1, "sha256"], "a" * 64), (["databases"], []),
        ]:
            with self.subTest(path=path), self.assertRaises(ValueError):
                data = part = json.loads(line[len(key):])
                for k in path[:-1]:
                    part = part[k]
                part[path[-1]] = value
                check.verify(text.replace(line, key + json.dumps(data)))


if __name__ == "__main__":
    unittest.main()
