"""Geometry controls use synthetic record words. They never count as a native capture."""
import copy
import math
import unittest

import write_change_facts as facts


BRANCH = "24384/26732"
ELBOW = "24384/26733"
PIPE = "24384/26731"


def entry(ref, k, lower, upper):
    sizes = [b-a for a, b in zip(lower, upper)]
    axis = max(i for i, v in enumerate(sizes) if v == min(sizes))
    key = (6*axis + 1)*100000000 + lower[axis]
    return [key, *map(int, ref.split("/")), k, *[v % 2**32 for v in lower+upper], 2]


def fixture():
    # The local X axis points along world Y. The parent origin is translated.
    row = dict(branch=BRANCH, pipe=PIPE, members=[ELBOW], end="tail",
               before_mm=[10., 0., 0.], after_mm=[12., 0., 0.],
               world_before_mm=[100., 210., 0.], world_after_mm=[100., 212., 0.],
               elbows=[dict(refno=ELBOW, from_mm=[8., 0., 0.], to_mm=[10., 0., 0.])])
    plan = dict(delta_mm=[0., 2., 0.], databases=[{}, dict(branches=[row])])
    old = {BRANCH: dict(entries=[entry(BRANCH, 1, [995, 2000, -5], [1005, 2070, 5])]),
           ELBOW: dict(entries=[entry(ELBOW, 0, [995, 2070, -5], [1005, 2090, 5]),
                                entry(ELBOW, 1, [995, 2090, -5], [1005, 2100, 5])])}
    new = {BRANCH: dict(entries=[entry(BRANCH, 1, [995, 2000, -5], [1005, 2090, 5])]),
           ELBOW: dict(entries=[entry(ELBOW, 0, [995, 2090, -5], [1005, 2110, 5]),
                                entry(ELBOW, 1, [995, 2110, -5], [1005, 2120, 5])])}
    return plan, old, new


class MoveSpace(unittest.TestCase):
    def test_missing_geometry_cannot_approve_rotated_branch(self):
        plan, old, new = fixture()
        new[BRANCH]["entries"][0][8] += 10000
        facts._bucket(new[BRANCH]["entries"][0])
        with self.assertRaises(ValueError):
            facts._route_space(plan, old, new)

    @staticmethod
    def proof():
        plan, old, new = fixture()
        row = plan["databases"][1]["branches"][0]
        row.update(fixed={"pos_mm": [0., 0., 0.]}, spans_before_mm=[7., 1.], spans_after_mm=[9., 1.])
        for views in (old, new):
            views[BRANCH]["record"] = {"attrs": {"HSTU": "13245/838807"}}
            views[ELBOW]["record"] = {"attrs": {"LSTU": "13245/838807"}}
        def report(records, delta):
            segments = []
            for ref, kind, a, b in [(ELBOW, "tube", 210.+delta, 209.+delta),
                                      (BRANCH, "head", 207.+delta, 200.)]:
                segments.append(dict(refno=ref, k=1, entry=kind, holds=True, failure=None,
                                     ends_mm=[[100.,a,0.],[100.,b,0.]],
                                     spec=dict(spec="13245/838807",flags=2,diameter_mm=1.)))
            return {BRANCH:dict(rotation=[[0.,-1.,0.],[1.,0.,0.],[0.,0.,1.]], origin_mm=[100.,200.,0.],
                                 segments=segments,order=[ELBOW, BRANCH],catalogues=[7000],
                                 entries={r:copy.deepcopy(item["entries"]) for r,item in records.items()})}
        return plan, old, new, (report(old, 0.), report(new, 2.))

    def test_rotated_elbow_and_asymmetric_tube_check_all_eleven_words(self):
        facts._route_space(*self.proof())
        for ref, index in ((BRANCH, 0), (ELBOW, 0), (ELBOW, 1)):
            for word in range(11):
                with self.subTest(ref=ref, k=index, word=word):
                    plan, old, new, proof = self.proof()
                    new[ref]["entries"][index][word] ^= 1
                    with self.assertRaises(ValueError):
                        facts._route_space(plan, old, new, proof)

    def test_rotated_adjacent_tube_cannot_copy_forged_upper_bound(self):
        plan, old, new, proof = self.proof()
        for source in (new[BRANCH]["entries"], proof[1][BRANCH]["entries"][BRANCH]):
            source[0][8] += 10000
        with self.assertRaisesRegex(ValueError, "endpoint displacement"):
            facts._route_space(plan, old, new, proof)

    def test_rotations_translation_and_endpoint_proof(self):
        from write_move_space import frame
        for degrees in (0, 17, 90, 133, 180, 270):
            c, s = math.cos(math.radians(degrees)), math.sin(math.radians(degrees))
            point, rotate = frame(dict(origin_mm=[-17.,90.,100.],rotation=[[c,-s,0.],[s,c,0.],[0.,0.,1.]]))
            self.assertAlmostEqual(rotate([2.,0.,0.])[1],2*s)
            self.assertAlmostEqual(point([2.,0.,1.])[0],-17.+2*c)
        for failure in ("reflected", "missing", "rotated", "changed", "end", "catalogue"):
            plan, old, new, proof = self.proof()
            after = proof[1][BRANCH]
            if failure == "reflected":
                for rep in proof:
                    rep[BRANCH]["rotation"][2][2] = -1.
            elif failure == "missing":
                after["segments"].pop()
            elif failure == "rotated":
                after["rotation"][1][0] = 0.
            elif failure == "changed":
                after["entries"][ELBOW][0][6] += 100
                new[ELBOW]["entries"][0][6] += 100
            elif failure == "end":
                after["segments"][0]["ends_mm"][0][0] += 10.
            else:
                after["catalogues"] = []
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                facts._route_space(plan, old, new, proof)
