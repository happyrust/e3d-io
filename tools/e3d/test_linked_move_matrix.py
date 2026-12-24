"""Local AMS equipment movement controls. No native or production acceptance is inferred."""

import argparse
import json
import math
import os
import shutil
from pathlib import Path
from test_equipment_move import (
    AXIS,
    DESIGN,
    POINTS,
    SCHEMA,
    TARGET,
    ZONE,
    Matrix,
    db,
    manifest,
    ordinary,
    require,
    sha,
)
from copy_project_compressed import check_path, copy_project


class LinkedMoves(Matrix):
    def copy_unconnected(self, frozen):
        copy_project(self.source, self.path)
        # Start with the original disconnected equipment on both sides of the link.
        for n in (7997, 8000):
            source = frozen / "ams000" / f"ams{n}_0001"
            require(
                source.is_file() and source.resolve() == source and source.stat().st_nlink == 1,
                "expected frozen, isolated AMS input",
            )
            shutil.copyfile(source, db(self.path, n))
            require(sha(source) == sha(db(self.path, n)), "incorrect fixture copy")

    def install(self, frozen, count, same):
        self.copy_unconnected(frozen)
        branches = []
        for i, point in enumerate(POINTS[:count]):
            attached = dict(
                mode="connect_to", target=f"24381/{57801 + i}", ppoint=1, write_peer_cref=True
            )
            free = dict(
                mode="explicit",
                pos=[x + 3000 * d for x, d in zip(point, AXIS)],
                dir=[-d for d in AXIS],
                bore=65,
                con="FBD",
            )
            head, tail = (attached, free) if i % 2 == 0 else (free, attached)
            branches.append(dict(name=f"/LINKED-{count}/B{i + 1}", head=head, tail=tail))
        self.perform(
            "build",
            dict(kind="create_pipe", name=f"/LINKED-{count}", pspe="/UAC1", branches=branches),
            target=ZONE if same else "24384/47",
        )

    def publish(self, count, label, delta, same):
        before = manifest(self.path)
        participants = [7997] if same else [7997, 8000]
        sources = {n: sha(db(self.path, n)) for n in participants}
        plan = self.preview(label + "-plan", self.path, delta)
        require(before == manifest(self.path), "preview changed source files")
        equipment, route = plan["databases"][0], plan["databases"][-1]
        require(
            [row["dbno"] for row in plan["databases"]] == participants
            and plan["in_place"] is same
            and len(route["branches"]) == count,
            "wrong participant set",
        )
        command = [
            self.cli,
            "project-move-commit" if same else "project-move-commit-multi",
            "--root",
            self.path,
            "--plan",
            ordinary(plan["plan"]),
        ]
        commit = self.request(label + "-saved", command, "verified", 0)
        receipt = self.verify(label + "-verify", self.path, ordinary(commit["journal"]))
        require(len(receipt["databases"]) == len(participants), "incomplete recovery")
        for index, row in enumerate(plan["databases"]):
            n = row["dbno"]
            saved = commit["databases"][index]
            require(
                row["written"] == row["previous"] + 1 == saved["session"]
                and saved["dbno"] == n
                and saved["sha256"] == sha(db(self.path, n))
                and sources[n] == sha(ordinary(plan["plan"]).parent / f"backup-{n}.db"),
                "session, saved bytes or backup mismatch",
            )
        current = manifest(self.path)
        require(
            before.keys() == current.keys()
            and {k for k in before if before[k] != current[k]}
            == {str(db(self.path, n).relative_to(self.path)) for n in participants},
            "unexpected database changes",
        )
        nozzles = {r["refno"]: r["cref"] for r in equipment["equipment"]["nozzles"] if r["cref"]}
        require(len(nozzles) == count, "wrong connected nozzle count")
        ids = equipment["equipment"]["members"]
        require(TARGET in ids and set(nozzles) <= set(ids), "incomplete equipment subtree")
        actual = json.loads(
            self.run(
                [
                    self.desc,
                    "change-facts",
                    "--db",
                    db(self.path, 7997),
                    "--schema",
                    SCHEMA,
                    "--base-session",
                    equipment["previous"],
                    "--refnos",
                    ",".join(ids),
                ]
            ).stdout
        )
        require(
            actual["session"] == equipment["written"] and actual["sha256"] == sha(db(self.path, 7997)),
            "wrong equipment snapshot",
        )
        for phase in ("before", "after"):
            records = actual[phase]
            require(
                math.dist(
                    records[TARGET]["record"]["attrs"]["POS"], equipment["equipment"][phase + "_mm"]
                )
                < 1e-6
                and all(
                    records[nozzle]["record"]["attrs"]["CREF"] == branch
                    for nozzle, branch in nozzles.items()
                ),
                "wrong equipment position or reverse references",
            )
        for ref in ids:
            if ref != TARGET:
                require(
                    actual["before"][ref]["record"] == actual["after"][ref]["record"],
                    f"unexpected change in local attributes {ref}",
                )
        seen = set()
        endpoints = {}
        for link in route["branches"]:
            require(
                nozzles[link["nozzle"]] == link["branch"]
                and link["nozzle"] not in seen
                and link["end"]
                == ("head" if (int(link["nozzle"].split("/")[1]) - 57801) % 2 == 0 else "tail"),
                "wrong mixed branch end",
            )
            seen.add(link["nozzle"])
            self.route_readback(plan, route, link, same_database=same)
            endpoints[link["nozzle"]] = link
        self.record(
            label + "-confirmed", len(seen) == count, {"branches": count, "endpoints": sorted(seen)}
        )
        return equipment["equipment"], endpoints

    def exercise(self, frozen, count, same):
        self.install(frozen, count, same)
        start = manifest(self.path)
        self.preview("reject-lateral", self.path, [0.0, 0.0, 50.0], fail="no terminal elbow")
        require(manifest(self.path) == start, "failed plan changed files")
        prior = 0
        initial = None
        for target in (50, 100, 25, 0):
            row, links = self.publish(
                count, f"move-{target}", [(target - prior) * d for d in AXIS], same
            )
            if initial is None:
                initial = row["before_mm"]
                original = links
            require(links.keys() == original.keys(), "connected nozzle set changed")
            for nozzle, link in links.items():
                prior_link = original[nozzle]
                for key in (
                    "branch",
                    "end",
                    "pipe",
                    "members",
                    "selection",
                    "fixed",
                    "opposite",
                    "bore_mm",
                    "connection",
                    "direction",
                ):
                    require(prior_link[key] == link[key], f"changed {key} for {nozzle}")
                expected = [p + target * d for p, d in zip(prior_link["world_before_mm"], AXIS)]
                require(
                    math.dist(expected, link["world_after_mm"]) < 1e-6, f"wrong displacement {nozzle}"
                )
            prior = target
        self.record("return-position", math.dist(initial, row["after_mm"]) < 1e-6, initial)
        return manifest(self.path)


class NestedMoves(LinkedMoves):
    """Use independently calculated local endpoints under a translated SITE and four ZONEs."""

    angles = (15, 30, 45, 90)
    site_angles = (0, 0, 30)
    zone_angles = ((0, 0, 15), (0, 0, 30), (0, 0, 45), (0, 0, 90))

    @staticmethod
    def rotate(angles, vector, *, inverse=False):
        value = list(vector)
        for axis in (2, 1, 0) if inverse else (0, 1, 2):
            angle = math.radians(angles[axis]) * (-1 if inverse else 1)
            i, j = (axis + 1) % 3, (axis + 2) % 3
            a, b = value[i], value[j]
            s, c = math.sin(angle), math.cos(angle)
            value[i], value[j] = c * a - s * b, s * a + c * b
        return value

    def to_local(self, zone, vector):
        site = self.rotate(self.site_angles, vector, inverse=True)
        return self.rotate(zone, site, inverse=True)

    def to_world(self, zone, vector):
        return self.rotate(self.site_angles, self.rotate(zone, vector))

    def install(self, frozen, count, same):
        self.copy_unconnected(frozen)
        site = "/LINKED-SITE"
        self.perform(
            "new-site",
            dict(
                ops=[
                    dict(
                        op="insert",
                        owner="16192/0",
                        noun="SITE",
                        attrs=dict(
                            NAME=site, POS="125 -250 75", ORI=" ".join(map(str, self.site_angles))
                        ),
                    )
                ]
            ),
            target="16192/0",
        )
        self.origin = [
            v + d for v, d in zip((125, -250, 75), self.rotate(self.site_angles, (200, 300, 100)))
        ]
        for j, angle in enumerate(self.angles):
            frame = self.zone_angles[j]
            zone = f"/LINKED-ZONE-{angle}"
            pipe = f"/LINKED-PIPE-{angle}"
            self.perform(
                f"zone-{angle}",
                dict(
                    ops=[
                        dict(
                            op="insert",
                            owner=site,
                            noun="ZONE",
                            attrs=dict(NAME=zone, POS="200 300 100", ORI=" ".join(map(str, frame))),
                        )
                    ]
                ),
                target=site,
            )
            branches = []
            for i in (2 * j, 2 * j + 1):
                tip = [x + 3000 * d - p for x, d, p in zip(POINTS[i], AXIS, self.origin)]
                attached = dict(
                    mode="connect_to", target=f"24381/{57801 + i}", ppoint=1, write_peer_cref=True
                )
                free = dict(
                    mode="explicit",
                    pos=self.to_local(frame, tip),
                    dir=self.to_local(frame, [-v for v in AXIS]),
                    bore=65,
                    con="FBD",
                )
                head, tail = (attached, free) if i % 2 == 0 else (free, attached)
                branches.append(dict(name=f"{pipe}/B{i + 1}", head=head, tail=tail))
            self.perform(
                f"pipe-{angle}",
                dict(kind="create_pipe", name=pipe, pspe="/UAC1", branches=branches),
                target=zone,
            )

    def publish(self, count, label, delta, same):
        equipment, links = super().publish(count, label, delta, same)
        shift = int(label.split("-")[-1])
        for i, point in enumerate(POINTS):
            link = links[f"24381/{57801 + i}"]
            frame = self.zone_angles[i // 2]
            require(math.dist(link["direction"], AXIS) < 1e-6, "unexpected moving direction")
            fixed_axis = self.to_world(frame, link["fixed"]["direction"])
            require(math.dist(fixed_axis, [-v for v in AXIS]) < 1e-6, "unexpected fixed direction")
            for item, offset in ((link["after_mm"], shift), (link["fixed"]["pos_mm"], 3000)):
                actual = [v + p for v, p in zip(self.to_world(frame, item), self.origin)]
                expected = [x + offset * d for x, d in zip(point, AXIS)]
                require(math.dist(actual, expected) < 1e-6, f"wrong nested endpoint {i} at {shift}")
        self.record(
            label + "-frames",
            True,
            {
                "angles": self.angles,
                "endpoints": 2 * len(links),
                "site": self.site_angles,
                "zones": self.zone_angles,
            },
        )
        return equipment, links


class CrossAxisMoves(NestedMoves):
    site_angles = (30, 0, 0)
    zone_angles = ((0, 15, 0), (0, -30, 0), (0, 45, -15), (0, 90, 30))


class Geometry(Matrix):
    def replace_catalogue(self):
        initial = manifest(self.path)
        plan = self.preview("prior-identity", self.path, (0, 20, 50))
        pin = next(p for p in plan["catalogue_inputs"] if p["dbno"] == 5053)
        catalogue = self.path / pin["relative"]
        check_path(catalogue)
        require(
            catalogue == self.path / DESIGN / "ams5053_0001"
            and catalogue.stat().st_nlink == 1
            and sha(catalogue) == pin["sha256"],
            "unexpected catalogue path",
        )
        parked = self.out / "original-5053"
        require(not parked.exists(), "unexpected backup")
        catalogue.rename(parked)
        shutil.copyfile(parked, catalogue)
        require(
            not parked.samefile(catalogue) and manifest(self.path) == initial,
            "same-byte replacement failed",
        )
        path = ordinary(plan["plan"])
        response = self.request(
            "old-plan",
            [self.cli, "project-move-commit-multi", "--root", self.path, "--plan", path],
            "refused",
            1,
        )
        self.record(
            "same-bytes-new-file",
            "catalogue identity" in response["reason"]
            and manifest(self.path) == initial
            and list(path.parent.iterdir()) == [path],
            response["reason"],
        )
        require(parked.stat().st_nlink == 1 and sha(parked) == pin["sha256"], "backup changed")
        parked.unlink()
        return pin["file_id"]

    def save_move(self, label, target, delta, end, count):
        initial = manifest(self.path)
        plan = self.preview(label + "-plan", self.path, delta, target)
        equipment, design = plan["databases"]
        (branch,) = design["branches"]
        require(
            [equipment["dbno"], design["dbno"]] == [7997, 8000]
            and branch["end"] == end
            and len(branch["elbows"]) == count
            and manifest(self.path) == initial,
            label,
        )
        path = ordinary(plan["plan"])
        saved = self.request(
            label + "-commit",
            [self.cli, "project-move-commit-multi", "--root", self.path, "--plan", path],
            "verified",
            0,
        )
        self.verify(label + "-check", self.path, ordinary(saved["journal"]))
        for index, row in enumerate((equipment, design)):
            n = row["dbno"]
            prior = initial[str(db(self.path, n).relative_to(self.path))]
            actual = saved["databases"][index]
            require(
                row["previous"] + 1 == row["written"] == actual["session"]
                and n == actual["dbno"]
                and sha(path.parent / f"backup-{n}.db") == prior
                and sha(db(self.path, n)) == actual["sha256"],
                "session or backup mismatch",
            )
        self.route_readback(plan, design, branch, same_database=False)
        return plan

    def exercise(self):
        copy_project(self.source, self.path)
        old = self.replace_catalogue()
        for label, target, delta, end, count in [
            ("double", TARGET, [0, 20, 50], "tail", 2),
            ("head", "24381/57646", [0, 0, 50], "head", 1),
            ("axis", TARGET, [v * 100 for v in AXIS], "tail", 0),
        ]:
            out = self.save_move(label, target, delta, end, count)
            back = self.save_move(label + "-return", target, [-v for v in delta], end, count)
            a, z = [p["databases"][1]["branches"][0] for p in (out, back)]
            old_bends = {e["refno"]: e["from_mm"] for e in a["elbows"]}
            new_bends = {e["refno"]: e["to_mm"] for e in z["elbows"]}
            self.record(
                label + "-reversible",
                old_bends.keys() == new_bends.keys()
                and all(math.dist(pos, new_bends[k]) < 1e-6 for k, pos in old_bends.items())
                and math.dist(a["world_before_mm"], z["world_after_mm"]) < 1e-6
                and math.dist(
                    out["databases"][0]["equipment"]["before_mm"],
                    back["databases"][0]["equipment"]["after_mm"],
                )
                < 1e-6
                and out["catalogue_inputs"] == back["catalogue_inputs"]
                and next(p for p in out["catalogue_inputs"] if p["dbno"] == 5053)["file_id"] != old,
                sorted(old_bends),
            )
        self.preview("first-alone", self.path, [0, 20, 50])
        point = POINTS[1]
        free = dict(
            mode="explicit",
            pos=[x + 3000 * d for x, d in zip(point, AXIS)],
            dir=[-d for d in AXIS],
            bore=65,
            con="FBD",
        )
        attached = dict(mode="connect_to", target="24381/57802", ppoint=1, write_peer_cref=True)
        self.perform(
            "add-straight",
            dict(
                kind="create_pipe",
                name="/MIXED",
                pspe="/UAC1",
                branches=[dict(name="/MIXED/B1", head=free, tail=attached)],
            ),
            target="24384/47",
        )
        prior = manifest(self.path)
        state = manifest(self.state)
        denied = self.preview("one-unsolved", self.path, [0, 20, 50], fail="no terminal elbow")
        self.record(
            "no-partial-write",
            "24381/57802" in denied["reason"]
            and manifest(self.path) == prior
            and state == manifest(self.state),
            denied["reason"],
        )
        axial = self.preview("both-solvable", self.path, [50 * v for v in AXIS])
        require(
            len(axial["databases"][1]["branches"]) == 2 and manifest(self.path) == prior,
            "mixed control did not cover both branches",
        )
        return prior


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("source", "bin", "out"):
        parser.add_argument("--" + arg, type=Path, required=True)
    parser.add_argument("--frozen", type=Path)
    parser.add_argument(
        "--same-db", action="store_true", help="create the mixed branches in equipment DB 7997"
    )
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument(
        "--nested", action="store_true", help="eight branches in four rotated zones under a rotated site"
    )
    group.add_argument(
        "--cross-axis", action="store_true", help="eight branches with noncommuting rotations"
    )
    group.add_argument("--count", type=int, choices=(2, 4, 8))
    group.add_argument(
        "--geometry",
        action="store_true",
        help="commit and reverse two-elbow, head and axial moves on prepared AMS",
    )
    parser.add_argument("--clean", action="store_true")
    args = parser.parse_args()
    require(os.name == "nt", "isolated Windows paths required")
    if args.nested or args.cross_axis:
        if args.same_db:
            parser.error("rotated fixtures require a cross-database project")
        args.count = 8
    if args.geometry:
        if args.frozen or args.same_db:
            parser.error("--frozen and --same-db apply only to --count")
        matrix = Geometry(args.bin, args.source, args.out)
        files = matrix.exercise()
    else:
        if not args.frozen:
            parser.error("linked moves require --frozen")
        check_path(args.frozen)
        require(
            args.frozen.resolve() == args.frozen
            and args.frozen.drive.upper() != "C:"
            and not args.frozen.is_relative_to(args.out)
            and not args.out.is_relative_to(args.frozen),
            "isolated Windows paths required",
        )
        original = manifest(args.frozen)
        scenario = CrossAxisMoves if args.cross_axis else NestedMoves if args.nested else LinkedMoves
        matrix = scenario(args.bin, args.source, args.out)
        files = matrix.exercise(args.frozen, args.count, args.same_db)
        matrix.record("frozen-unchanged", original == manifest(args.frozen), len(original))
    matrix.finish(files, args.clean)


if __name__ == "__main__":
    main()
