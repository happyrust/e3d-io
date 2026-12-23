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
    def test_moving_port_matches_the_preview_in_world_coordinates(self):
        from write_move_space import check_moving_port
        for degrees in (0, 15, 30, 45, 90):
            c, s = math.cos(math.radians(degrees)), math.sin(math.radians(degrees))
            report = dict(rotation=[[c, -s, 0.], [s, c, 0.], [0., 0., 1.]], origin_mm=[31., 42., -5.])
            for end, prefix in (("head", "H"), ("tail", "T")):
                row = dict(branch=BRANCH, end=end, direction=[c, s, 0.], bore_mm=65., connection="FBD")
                attrs = {prefix+"BOR": 65., prefix+"CON": dict(text="FBD"), prefix+"DIR": [1., 0., 0.]}
                check_moving_port(row, report, attrs)
                for key, bad in (("DIR", [0., 0., 1.]), ("DIR", [0., 0., 0.]), ("DIR", [math.nan, 0., 0.]),
                                 ("CON", dict(text="BWD")), ("CON", None), ("CON", dict(text=" ")),
                                 ("BOR", 80.), ("BOR", True), ("BOR", math.inf), ("BOR", 0.)):
                    with self.subTest(degrees=degrees, end=end, key=key), self.assertRaises(ValueError):
                        check_moving_port(row, report, {**attrs, prefix+key: bad})
                for key in ("direction", "bore_mm", "connection"):
                    with self.assertRaises(ValueError):
                        check_moving_port({k: v for k, v in row.items() if k != key}, report, attrs)
                check_moving_port(row, report, {**attrs, prefix+"BOR": 65.0009})
                with self.assertRaises(ValueError):
                    check_moving_port(row, report, {**attrs, prefix+"BOR": 65.0011})

    def test_member_and_tube_references_must_match_the_frozen_selection(self):
        from write_move_space import check_selection
        plan, old, _, (prior, _) = self.proof()
        report = prior[BRANCH]
        report["catalogues"] = [{"dbno": 5053}]
        row = plan["databases"][1]["branches"][0]
        row["unchanged"] = [{"refno": ELBOW, "spre": "13245/838941"}]
        row["selection"] = [{"span": i, "tube": "13245/838807"} for i in range(2)]
        attrs = old[ELBOW]["record"]["attrs"]
        attrs["SPRE"] = "13245/838941"
        check_selection(row, report, old)
        for spec in ("15192/838941", "13245/838942", None, "013245/838941"):
            with self.subTest(spre=spec), self.assertRaises(ValueError):
                attrs["SPRE"] = spec
                check_selection(row, report, old)
        attrs["SPRE"] = "13245/838941"
        for spec in ("15192/838807", "13245/838808", "13245/0838807"):
            with self.subTest(tube=spec), self.assertRaises(ValueError):
                report["segments"][0]["spec"]["spec"] = spec
                check_selection(row, report, old)

    def test_recomputed_diameter_and_faces_must_match_the_independent_preview(self):
        from write_move_space import check_selection
        plan, old, _, (prior, _) = self.proof()
        report = prior[BRANCH]
        report["catalogues"] = [dict(dbno=5053)]
        row = plan["databases"][1]["branches"][0]
        row["unchanged"] = [dict(refno=ELBOW, spre="13245/838941")]
        old[ELBOW]["record"]["attrs"]["SPRE"] = "13245/838941"
        row["selection"] = [dict(span=i, tube="13245/838807") for i in range(2)]
        row["tube_geometry"] = [
            dict(refno=part["refno"], span=i, spec=copy.deepcopy(part["spec"]),
                 before_mm=copy.deepcopy(part["ends_mm"]))
            for i, part in enumerate(reversed(report["segments"]))
        ]
        check_selection(row, report, old, phase="before")
        segment = report["segments"][0]
        segment["spec"]["diameter_mm"] = 2.
        segment["ends_mm"][0][0] += 1.
        with self.assertRaisesRegex(ValueError, "dimensions"):
            check_selection(row, report, old, phase="before")
        segment["spec"]["diameter_mm"] = 1.
        with self.assertRaisesRegex(ValueError, "tube face"):
            check_selection(row, report, old, phase="before")

    def test_catalogue_order_is_an_ordered_subset_of_the_mdb(self):
        from write_move_space import _check_catalogues
        pins = [dict(dbno=db, session=1, relative=f"ams{db}_0001",
                     file_id=str(db), sha256=str(i)*64)
                for i, db in enumerate((7000, 6890, 5053))]
        files = {pin["relative"]: {"sha256": pin["sha256"]} for pin in pins}
        plan = dict(dependencies={"files": files}, catalogue_inputs=pins)
        cats = [pins[0], pins[2]]
        _check_catalogues(plan, cats, strict=True)
        for reported in (cats[::-1], [cats[0], cats[0]], [], [dict(cats[1], session=2)]):
            with self.subTest(reported=reported), self.assertRaises(ValueError):
                _check_catalogues(plan, reported, strict=True)
        del plan["catalogue_inputs"]
        _check_catalogues(plan, cats, strict=False)
        with self.assertRaisesRegex(ValueError, "missing frozen"):
            _check_catalogues(plan, cats, strict=True)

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
                                     spec=dict(spec="13245/838807", type_word=631901, flags=2, diameter_mm=1.)))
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
        with self.assertRaisesRegex(ValueError, "tube bounds"):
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

    def test_matching_shortened_tube_with_plausible_displacement_is_rejected(self):
        plan, old, new, proof = self.proof()
        for source in (new[BRANCH]["entries"], proof[1][BRANCH]["entries"][BRANCH]):
            source[0][8] -= 10
        with self.assertRaisesRegex(ValueError, "tube bounds"):
            facts._route_space(plan, old, new, proof)

    def test_equal_but_wrong_diameter_is_rejected(self):
        plan, old, new, proof = self.proof()
        for snapshot in proof:
            for segment in snapshot[BRANCH]["segments"]:
                segment["spec"]["diameter_mm"] *= 3
        with self.assertRaisesRegex(ValueError, "tube bounds"):
            facts._route_space(plan, old, new, proof)

    def test_world_bounds_are_independent_of_endpoint_order(self):
        from write_move_space import _tube_bounds
        # A 3-4-5 slope has projected radii of 0.4, 0.3 and 0.5 mm.
        for start, end, expected in (
            ([0., 0., 0.], [3., 4., 0.], [-4, -3, -5, 34, 43, 5]),
            ([-3., -4., 0.], [0., 0., 0.], [-34, -43, -5, 4, 3, 5]),
            ([1., 2., -7.], [1., 2., 3.], [5, 15, -70, 15, 25, 30]),
        ):
            self.assertEqual(_tube_bounds(start, end, 1.), expected)
            self.assertEqual(_tube_bounds(end, start, 1.), expected)

    def test_half_grid_and_invalid_bounds(self):
        from write_move_space import _grid
        for mm, expected in ((0.05, 1), (-0.05, -1), (0.25, 3), (-0.25, -3),
                             (math.nextafter(0.05, 0.), 0), (0., 0)):
            self.assertEqual(_grid(mm), expected)
        for mm in (math.inf, -math.inf, math.nan, 100000000., -100000000.):
            with self.assertRaises(ValueError):
                _grid(mm)

    def test_wrong_or_non_integer_tube_type_is_rejected(self):
        for value in (True, 631901.0, 1, None):
            plan, old, new, proof = self.proof()
            for snapshot in proof:
                snapshot[BRANCH]["segments"][0]["spec"]["type_word"] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                facts._route_space(plan, old, new, proof)

    def test_all_matching_coordinate_corruptions_are_rejected(self):
        for snapshot in (0, 1):
            for ref, pos in ((BRANCH, 0), (ELBOW, 1)):
                for index in range(4, 10):
                    plan, old, new, proof = self.proof()
                    for source in ((old, new)[snapshot][ref]["entries"], proof[snapshot][BRANCH]["entries"][ref]):
                        source[pos][index] += 1
                    with self.subTest(snapshot=snapshot, ref=ref, index=index), self.assertRaisesRegex(ValueError, "tube bounds"):
                        facts._route_space(plan, old, new, proof)

    def test_head_move_in_a_rotated_frame_checks_the_stationary_tube(self):
        plan, old, new, proof = self.proof()
        row = plan["databases"][1]["branches"][0]
        row.update(end="head", before_mm=[0., 0., 0.], after_mm=[2., 0., 0.],
                   world_before_mm=[100., 200., 0.], world_after_mm=[100., 202., 0.],
                   fixed={"pos_mm": [10., 0., 0.]}, elbows=[], spans_after_mm=[5., 1.])
        new = copy.deepcopy(old)
        new[BRANCH]["entries"][0][5] += 20
        after = copy.deepcopy(proof[0])
        after[BRANCH]["segments"][-1]["ends_mm"][1][1] += 2.
        after[BRANCH]["entries"][BRANCH] = copy.deepcopy(new[BRANCH]["entries"])
        facts._route_space(plan, copy.deepcopy(old), new, (proof[0], after))
        for source in (new[ELBOW]["entries"], after[BRANCH]["entries"][ELBOW]):
            source[1][8] -= 1
        with self.assertRaisesRegex(ValueError, "tube bounds"):
            facts._route_space(plan, old, new, (proof[0], after))

    def test_very_short_or_unrepresentable_segments_are_refused(self):
        from write_move_space import _tube_bounds
        for distance in (0., 0.999, 100000000., 1e250):
            with self.subTest(distance=distance), self.assertRaises(ValueError):
                _tube_bounds([0., 0., 0.], [0., 0., distance], 1.)
