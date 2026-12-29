"""Managed DN65: journal phase boundaries and refusal before a native read."""

import unittest

import check_pml_readback as check
import pml_managed as managed


class ManagedTests(unittest.TestCase):
    def test_success_requires_both_publications_and_final_confirmation(self):
        phases = [
            (
                "project_prepared",
                dict(
                    copy=False,
                    destination=None,
                    databases=[dict(dbno=n) for n in (8000, 7997)],
                    impact=dict(
                        kind="create_pipe",
                        parent_pipe=check.PIPE_ID,
                        branches=[dict(branch=check.BRANCH_ID, head=None, tail={"target": "24381/1"})],
                    ),
                ),
            ),
            ("project_backed_up", {"count": 2}),
            ("project_staged", {}),
            ("publishing", {"dbno": 8000}),
            ("published", {"dbno": 8000}),
            ("publishing", {"dbno": 7997}),
            ("published", {"dbno": 7997}),
            ("project_verified", {"count": 2}),
        ]
        rows = [dict(phase=k, data=v) for k, v in phases]
        managed.complete(rows)
        for i in range(len(rows)):
            with self.subTest(i=i), self.assertRaises(ValueError):
                managed.complete(rows[:i] + rows[i + 1 :])
        for bad in (rows + [rows[-1]], [*rows[:3], *rows[5:7], *rows[3:5], rows[-1]]):
            with self.assertRaises(ValueError):
                managed.complete(bad)
        rows[0]["data"].update(copy=True, destination="D:/published")
        with self.assertRaises(ValueError):
            managed.complete(rows)
        rows.append(dict(phase="copy_published", data={"output": "D:/published"}))
        managed.complete(rows)
        rows[-1]["data"]["output"] = "D:/elsewhere"
        with self.assertRaises(ValueError):
            managed.complete(rows)

    def test_unknown_protocol_never_uses_legacy_recovery(self):
        with self.assertRaises(ValueError):
            managed.participants({"journal_format": "project/6"})

    def test_wrong_operation_is_not_an_expected_value(self):
        for name in check.ORDER:
            if name == "create":
                continue
            op = check.scenario(name)[3]
            wanted = check.expectations(name, op)
            with self.assertRaises(ValueError):
                check.expectations(name, {**op, "new": op["expected_old"]})
            self.assertTrue(wanted)

    def test_primary_then_distinct_changed_peers_never_stationary_only(self):
        for before, after, expected in (
            (8000, 8000, [8000]),
            (8000, 7999, [8000, 7999]),
            (7997, 8000, [8000, 7997]),
            (7997, 7997, [8000, 7997]),
            (7999, 7997, [8000, 7997, 7999]),
        ):
            for head in (False, True):
                new = f"{after + 16384}/2"
                fixed = "22387/1"
                ports = [dict(target=new), dict(target=fixed)]
                branch = dict(branch=check.BRANCH_ID, head=ports[not head], tail=ports[head])
                impact = dict(
                    kind="reconnect_nozzle",
                    parent_pipe=check.PIPE_ID,
                    old_nozzle=f"{before + 16384}/1",
                    new_nozzle=new,
                    head=head,
                    fixed=fixed,
                    branches=[branch],
                )
                self.assertEqual(managed.publication_order(impact), expected)
                begin = dict(
                    copy=False, destination=None, databases=[dict(dbno=n) for n in expected], impact=impact
                )
                phases = [
                    ("project_prepared", begin),
                    ("project_backed_up", {"count": len(expected)}),
                    ("project_staged", {}),
                    *((phase, {"dbno": db}) for db in expected for phase in ("publishing", "published")),
                    ("project_verified", {"count": len(expected)}),
                ]
                items = [dict(phase=phase, data=data) for phase, data in phases]
                managed.complete(items)
                with self.assertRaises(ValueError):
                    managed.complete(items[:-1] + [dict(phase="project_verified", data={"count": True})])
                begin["databases"].append({"dbno": 6003})
                with self.assertRaises(ValueError):
                    managed.complete(items)
