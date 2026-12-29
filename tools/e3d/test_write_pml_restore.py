"""Evidence regressions for published/partial writes and restored connections."""

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest

import check_pml_readback as cli
import check_pml_recovery as recovery
import pml_managed as managed
from test_write_pml_readback import sample_log, evidence, TOKEN


class RestoredEvidence(unittest.TestCase):
    def test_incomplete_or_unsuccessful_harness_cannot_count_as_twenty(self):
        label = f"test {recovery.TEST} ... ok"
        tail = "test result: ok. 1 passed; 0 failed; 0 ignored;"
        for text in (label, tail, label + "\\n" + tail, "managed-cut pipe/backup-primary: {}"):
            with self.assertRaises(ValueError):
                recovery.parse_cuts(text, {})

    def test_zone_presence_and_both_unused_nozzles_are_required(self):
        zone = ["RESTORED-ZONE", "ZONE /1RX03-MSUP", "Ref =24384/47", "Members", " 1 PIPE 1 /IO-EQUIP-065"]
        zone.extend(f"{i:2} STRU {i - 1} /S{i}" for i in range(2, 126))
        zone.extend(
            [
                "",
                "END-MEMBERS",
                "NOZZLE 2 of SUBEQUIPMENT /-RX-CCV-002RF",
                "Ref =24381/57802",
                "Cref Nulref",
                "NOZZLE 3 of SUBEQUIPMENT /-RX-CCV-002RF",
                "Ref =24381/57803",
                "Cref Nulref",
                "RESTORED-END",
                "CHECK-BEGIN",
            ]
        )
        body = sample_log("create").replace(b"CHECK-BEGIN", "\r\n".join(zone).encode())
        ev = evidence("create")
        self.assertEqual(len(recovery.check_restored_log(body, TOKEN, ev, 125)), 107)
        for old, new in [
            (b" /S6\r", b" /INTERRUPTED-TEST\r"),
            (b" 3 STRU 2 /S3", b" 3 PIPE 2 /BAD"),
            (b"Ref =24381/57803", b"Ref =24381/57802"),
            (b"END-MEMBERS", b"truncated"),
            (b"NO DATA INCONSISTENCIES", b"D400"),
            (b"57802\r\nCref Nulref", b"57802\r\nCref /OTHER"),
        ]:
            with self.subTest(old=old):
                self.assertIn(old, body)
                with self.assertRaises(ValueError):
                    recovery.check_restored_log(body.replace(old, new, 1), TOKEN, ev, 125)

    def test_no_success_from_only_a_verified_label(self):
        base = dict(
            state="published",
            append_verified=True,
            old_head_visible=False,
            pending_marker=False,
            publication_confirmed=True,
            publication_attempted=True,
        )
        proof = {
            "status": "verified",
            "journal_format": "project/5",
            "replay_allowed": False,
            "finalised": True,
            "impact": dict(
                kind="create_pipe",
                parent_pipe=cli.PIPE_ID,
                branches=[dict(branch=cli.BRANCH_ID, head=None, tail={"target": "24381/1"})],
            ),
            "databases": [dict(base, dbno=n) for n in (8000, 7997)],
        }
        self.assertEqual(len(managed.participants(proof)), 2)
        for key, value in [
            ("status", "partial"),
            ("finalised", False),
            ("replay_allowed", True),
            ("databases", proof["databases"][::-1]),
            ("journal_format", "project/3"),
        ]:
            with self.assertRaises(ValueError):
                managed.participants({**proof, key: value})
        for index in (0, 1):
            for k, v in base.items():
                bad = deepcopy(proof)
                bad["databases"][index][k] = not v
                with self.subTest(index=index, key=k), self.assertRaises(ValueError):
                    managed.participants(bad)

    def test_serialized_request_is_independent_from_the_preview(self):
        for case in cli.ORDER:
            expected = cli.scenario(case)[3] or cli.load(cli.FIXTURE)
            action = managed.action_for(expected)
            wanted = cli.expectations(case, expected)
            branch = wanted[cli.BRANCH_ID]
            impact = dict(
                kind=expected["kind"],
                parent_pipe=cli.PIPE_ID,
                branches=[
                    dict(
                        branch=cli.BRANCH_ID,
                        members=cli.BENDS,
                        head=dict(target=branch["HREF"]),
                        tail=dict(target=branch["TREF"]),
                    )
                ],
            )
            if case != "create":
                head = expected["end"] == "head"
                impact.update(
                    head=head,
                    new_nozzle=expected["new"],
                    old_nozzle=expected["expected_old"],
                    fixed=branch["TREF" if head else "HREF"],
                )
            plan = dict(
                format="project/5",
                project="AMS",
                mdb="/ALL",
                action=action,
                target=cli.ZONE if case == "create" else cli.BRANCH_ID,
                impact=impact,
            )
            managed.check_intent(plan, case, expected)
            wrong = deepcopy(plan)
            wrong["impact"]["branches"][0]["tail"]["target"] = "24381/0"
            with self.assertRaises(ValueError):
                managed.check_intent(wrong, case, expected)
            action["spec"]["rogue"] = True
            with self.assertRaises(ValueError):
                managed.check_intent(plan, case, expected)

    def test_jsonl_needs_a_terminated_tail(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "journal.jsonl"
            for data in (b"{}", b"", b'{"item":{},"item":{}}\n'):
                path.write_bytes(data)
                with self.assertRaises(ValueError):
                    managed.journal(path)
