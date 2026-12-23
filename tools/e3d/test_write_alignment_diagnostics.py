"""Deterministic controls for history attribution, with no vendor executable."""
from copy import deepcopy
import unittest
from write_alignment_diagnostics import compare


def history(n, offset):
    rows=[]
    for i in range(3):
        page = 22+10*i+offset
        rows.append(dict(sesno=525+i, base_session=524+i, page=page, end_page=page+2,
                         previous_page=12 if not i else page-10, previous_end_page=14 if not i else page-8,
                         previous_tail={"CLAIM":2}, appended={"CLAIM":3+(0 if i else offset),"DATA":4},
                         claim={"root":page-1}, cachid=1 if not i else 2))
    return dict(format="ams-history/1", dbno=n, sha256=str(offset)*64, sessions=rows)


class HistoryDelta(unittest.TestCase):
    def test_previous_tail_and_new_claim_path_stay_distinct(self):
        report=compare(history(7997,3),history(7997,0))
        self.assertEqual([r["prevsp_delta"] for r in report["rows"]],[0,3,3])
        self.assertEqual([r["appended_delta"]["CLAIM"] for r in report["rows"]],[3,0,0])
        self.assertEqual(report["scope"],"DIAGNOSTIC_ONLY")
        self.assertFalse(report["production_accepted"])

    def test_late_cache_difference_keeps_every_round(self):
        a=history(7999,0)
        b=deepcopy(a)
        b["sessions"][1]["cachid"]=6085561
        result=compare(a,b)
        self.assertEqual([r["cache_equal"] for r in result["rows"]],[True,False,True])

    def test_truncation_reordering_and_false_previous_session_are_blocked(self):
        a=history(8000,0)
        for field in ("page","previous_page","previous_end_page","base_session","sesno","appended","short"):
            b=deepcopy(a)
            if field=="short":
                b["sessions"].pop()
            elif field=="appended":
                b["sessions"][1]["appended"]["CLAIM"]-=1
            else:
                b["sessions"][1][field]+=1
            with self.subTest(field=field), self.assertRaises(ValueError):
                compare(a,b)
