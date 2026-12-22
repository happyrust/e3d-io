"""X5 port and session controls. Synthetic geometry never counts as a native run."""
import copy
import unittest

from check_x5_geometry import check_index, measure, operations
from verify_cache_steps import check_leave


class LeaveGeometry(unittest.TestCase):
    def setUp(self):
        self.elbow = dict(refno="24383/101744", noun="ELBO", role="member", sesno=246, rules="confirmed", p_points=[
            dict(number=1, bore_mm=65, position_mm=[10705, 9341.29, -4004.8], direction=[-1, 0, 0]),
            dict(number=2, bore_mm=65, position_mm=[10800, 9436.29, -4004.8], direction=[0, 1, 0])])
        self.tail = [10800, 11541.29, -4004.8]
        self.branch = dict(refno="24383/101743", noun="BRAN", role="owner", sesno=246, rules="confirmed",
                           needs_unconfirmed=None, segments=[
                               dict(entry="head", holds=True, refno="24383/101743",
                                    ends_mm=[[10705, 9341.29, -4004.8], [10000, 9341.29, -4004.8]]),
                               dict(entry="tube", holds=True, refno="24383/101744",
                                    ends_mm=[self.tail, [10800, 9436.29, -4004.8]])])

        self.attrs = dict(HPOS=[10000, 9341.29, -4004.8], HDIR=[1, 0, 0], TPOS=self.tail, TDIR=[0, -1, 0])
        self.spatial = dict(sesno=246, refno="24383/101744", entries=[
            [1399959587, 24383, 101744, 0, 107050, 93048, 4294926883, 108365, 94363, 4294927613, 2],
            [1399959587, 24383, 101744, 1, 107635, 94363, 4294926883, 108365, 115413, 4294927613, 2]])

    def test_local_and_g1_reject_mislabelled_or_unresolved_ports(self):
        for obj, name, value in (("elbow", "role", "owner"), ("branch", "role", "member"),
                                 ("elbow", "needs_unconfirmed", ["POS"]), ("branch", "sesno", True)):
            with self.subTest(obj=obj, name=name):
                elbow, branch = copy.deepcopy(self.elbow), copy.deepcopy(self.branch)
                (elbow if obj == "elbow" else branch)[name] = value
                with self.assertRaises(ValueError):
                    measure(elbow, branch, self.tail, [0, -1, 0])
                with self.assertRaises(ValueError):
                    check_leave(self.attrs, elbow, branch, self.spatial, aligned=True)

    def test_local_and_g1_reject_every_shifted_tube_bound(self):
        self.assertEqual(check_index(self.spatial, 246, True), [0, 1])
        self.assertEqual(check_leave(self.attrs, self.elbow, self.branch, self.spatial, aligned=True), [])
        for i, value in [(i, self.spatial["entries"][1][i] + 1) for i in range(4, 10)] + [
                (0, -1), (10, 2**32), (1, True), (3, True)]:
            with self.subTest(index=i, value=value):
                spatial = copy.deepcopy(self.spatial)
                spatial["entries"][1][i] = value
                with self.assertRaises(ValueError):
                    check_index(spatial, 246, True)
                with self.assertRaises(ValueError):
                    check_leave(self.attrs, self.elbow, self.branch, spatial, aligned=True)

    def test_body_and_outlet_identify_the_actual_spatial_objects(self):
        for entry, indices in ((0, (0, 4, 5, 6, 7, 8, 9, 10)), (1, (0, 10))):
            for index in indices:
                with self.subTest(entry=entry, index=index):
                    altered = copy.deepcopy(self.spatial)
                    altered["entries"][entry][index] += 1
                    with self.assertRaises(ValueError):
                        check_index(altered, 246, True)
                    with self.assertRaises(ValueError):
                        check_leave(self.attrs, self.elbow, self.branch, altered, aligned=True)

    def test_disconnected_tube_is_diagnosed_even_without_a_tty_error(self):
        self.tail[:] = [13000, 9341.29, -4004.8]
        self.attrs["TDIR"] = [-1, 0, 0]
        self.branch["segments"][1]["holds"] = False
        self.spatial["entries"].pop()
        issues = check_leave(self.attrs, self.elbow, self.branch, self.spatial)
        self.assertEqual(len(issues), 2)
        self.assertIn("tube disconnected", issues[0])
        self.assertIn("key 1", issues[1])
        self.assertEqual(check_index(self.spatial, 246, False), [0])

    def test_baseline_and_independent_aligned_control(self):
        row = measure(self.elbow, self.branch, self.tail, [0, -1, 0])
        self.assertTrue(row["connected"])
        self.assertAlmostEqual(row["along_mm"], 2105)
        self.tail[:] = [13000, 9341.29, -4004.8]
        self.branch["segments"][1]["holds"] = False
        bad = measure(self.elbow, self.branch, self.tail, [-1, 0, 0])
        self.assertFalse(bad["connected"])
        self.assertAlmostEqual(bad["lateral_mm"], 2200)
        self.assertAlmostEqual(bad["along_mm"], -95)
        self.assertEqual(bad["facing_dot"], 0)
        self.assertEqual(operations(False)[2][0], operations(True)[2][1])

    def test_wrong_direction_negative_run_or_mixed_session_never_passes(self):
        for field, value in (("sesno", 245), ("refno", "24383/101745"), ("rules", "candidate")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                measure(dict(self.elbow, **{field: value}), self.branch, self.tail, [0, -1, 0])
        for direction in ([0, 1, 0], [-1, 0, 0], [0, -2, 0], [0, False, 0]):
            with self.subTest(direction=direction), self.assertRaises(ValueError):
                measure(self.elbow, self.branch, self.tail, direction)
        for point in ([10800, 9000, -4004.8], [10800, 9436.29, -4004.8], [10801, 11541.29, -4004.8]):
            self.tail[:] = point
            with self.subTest(point=point), self.assertRaises(ValueError):
                measure(self.elbow, self.branch, self.tail, [0, -1, 0])

    def test_stored_elbow_spatial_keys_match_each_session(self):
        obj = copy.deepcopy(self.spatial)
        second = obj["entries"].pop()
        self.assertEqual(check_index(obj, 246, False), [0])
        with self.assertRaises(ValueError):
            check_index(obj, 246, True)
        obj["entries"].append(second)
        self.assertEqual(check_index(obj, 246, True), [0, 1])
        with self.assertRaises(ValueError):
            check_index(obj, 246, False)
        with self.assertRaises(ValueError):
            check_index(dict(obj, sesno=247), 247, True)
        self.assertEqual(check_index(dict(obj, sesno=247, entries=[]), 247, True), [])
        for bad in ([second, second], [second[:-1]], [[0, 24383, 101745, 0]+[0]*7],
                    [[0, 24383, 101744, False]+[0]*7]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                check_index(dict(obj, entries=bad), 246, False)

    def test_wrong_segment_or_unresolved_entry_is_rejected(self):
        for key, value in (("holds", False), ("refno", "24383/1"), ("ends_mm", [[0, 0, 0]] * 2)):
            branch = copy.deepcopy(self.branch)
            branch["segments"][1][key] = value
            with self.assertRaises(ValueError):
                measure(self.elbow, branch, self.tail, [0, -1, 0])

    def test_fixed_inlet_and_tail_cannot_be_substituted(self):
        for key, value in (("number", True), ("position_mm", [10706, 9341.29, -4004.8]),
                           ("direction", [0, 1, 0])):
            elbow = copy.deepcopy(self.elbow)
            elbow["p_points"][0][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                measure(elbow, self.branch, self.tail, [0, -1, 0])
        for leg, end in ((0, 0), (0, 1), (1, 1)):
            branch = copy.deepcopy(self.branch)
            branch["segments"][leg]["ends_mm"][end][0] += 1
            with self.subTest(leg=leg, end=end), self.assertRaises(ValueError):
                measure(self.elbow, branch, self.tail, [0, -1, 0])
        self.tail[1] += 50
        with self.assertRaises(ValueError):
            measure(self.elbow, self.branch, self.tail, [0, -1, 0])
