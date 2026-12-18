"""A matching defect in both reconnect exports must also fail verification."""

import argparse
from pathlib import Path

from compare_demo_pipe import require
from compare_reconnect import check, files
from test_equipment import exercise


def test(source, end="tail"):
    def in_nozzle(number, before, after):
        def change(raw):
            start, marker, tail = raw.partition(f"ELEMENT =24381/{number}".encode())
            body, end, remaining = tail.partition(b"ELEMENT ")
            require(marker and body.count(before) == 1, "missing nozzle attribute")
            return start + marker + body.replace(before, after, 1) + end + remaining

        return change

    def changes(reject, both):
        linked, free = b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"
        reject(both("attributes.log"), in_nozzle(57801, free, linked))
        reject(both("attributes.log"), in_nozzle(57803, linked, free))
        reject(both("attributes.log"), in_nozzle(57710, linked, free))
        for change in [
            (b"Ref =24381/57803", b"Ref =24381/57801"),
            (b"Ref =24381/57801", b"Ref =24381/57803"),
            (b"Tref NOZZLE 3", b"Tref NOZZLE 1"),
            (b"Href NOZZLE 1", b"Href NOZZLE 3"),
            (b"D 5151.8mm", b"D 3871.8mm"),
            (b"D 5246.8mm", b"D 3966.8mm"),
            (free, linked),
            (b"Type NOZZ", b"Type PIPE"),
            (b"Owner /-RX-CCV-002RF", b"Owner /-RX-CCV-001RF"),
        ]:
            reject(both("attributes.log"), change)
        reject(both("check.log"), (b"NOZZLE =24381/57801", b"NOZZLE =24381/57803"))
        reject(both("pipe.rvm"), (b"/B1/E4", b"/B1/E3"))
        reject(["writer/export/attributes.log"], None)
        reject(["native/change/attributes.log"], (b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"))
        reject(["native/change/attributes.log"], (b"RECONNECT-DONE", b"ABORTED"))
        reject(["writer/export/pipe.rvm"], None)
        reject(["native/export/check.log"], None)
        reject(both("attributes.log"), (b"ELBOW /IO-EQUIP-065/B1/E4", b"ELBOW /IO-EQUIP-065/B1/E3"))
        reject(["native/states.json"], lambda d: d["before"][0].update(expng=-1))
        reject(["design.json"], lambda d: d["session"]["unexempted"].__setitem__(0, 9999))
        reject(["peer.json"], lambda d: d["session"]["diffs"].pop())
        reject(["native/after-57801.json"], lambda d: d["entries"][0].__setitem__(6, 1234))
        reject(["writer/before-57803.json"], lambda d: d.update(sesno=525))
        reject(["writer/after-57710.json"], lambda d: d.update(entries=[]))
        reject(["commit.json"], lambda d: d.update(old_nozzle="24381/57710"))
        reject(["preview.json"], lambda d: d.update(new_position_mm=[0, 0, 0]))
        reject(["preview.json", "commit.json"], lambda d: d.update(member_position_mm=[0, 0, 0]))
        reject(["commit.json"], lambda d: d["peer_commits"][0].update(appended_sha256=""))
        reject(["commit.json"], lambda d: d.update(end="head"))
        reject(["commit.json"], lambda d: d.update(moved_member=None))
        reject(["commit.json"], lambda d: d["peer_commits"][0]["targets"].reverse())
        reject(["commit.json"], lambda d: d["commit"]["previous"].update(sesno=1214))
        reject(["preview.json"], lambda d: d.update(peer_policy="allow-one-way"))
        reject(["refused.json"], None)
        reject(["recovery.json"], None)
        reject(["recovery.json"], lambda d: d["peers"][0]["targets"][0].update(actual_cref="24384/26732"))
        reject(["recovery.json"], lambda d: d["peers"][0]["targets"][1].update(previous_cref="24384/26732"))
        reject(["recovery.json"], lambda d: d["primary"].update(status="indeterminate"))
        reject(["recovery.json"], lambda d: d["primary"].update(actual_sha256="0" * 64))
        reject(["recovery.json"], lambda d: d["primary"].update(href="24381/57803"))
        reject(["repeat.json"], lambda d: d.update(exit_code=0))
        reject(["repeat.log"], None)
        reject(["integrity.json"], lambda d: d["after_preview"].reverse())
        reject(["source.json"], lambda d: d.update({"native-design": "0" * 64}))
        reject(["design.json"], lambda d: d.update(session_a=1217))
        reject(["peer.json"], lambda d: d["summary"]["scopes"].pop("table"))
        reject(["writer/spatial.json"], lambda d: d["databases"][0].update(entries=8))
        reject(["native/states.json"], lambda d: d["before"][1].update(expng=99999))

    def damage_offset(reject, both):
        head = end.startswith("head")
        old, new = (57710, 57711) if head else (57801, 57802)
        reject(both("attributes.log"), in_nozzle(old, b"Cref Nulref", b"Cref /IO-EQUIP-065/B1"))
        reject(both("attributes.log"), in_nozzle(new, b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"))
        reject(both("attributes.log"), (b"NOZZLE 2 of", b"NOZZLE 3 of"))
        reject(both("check.log"), (b"NO DATA INCONSISTENCIES", b"BAD GEOMETRY"))
        reject(both("pipe.rvm"), (b"/B1/E2", b"/B1/E1"))
        reject(["native/change/attributes.log"], None)
        reject(["commit.json", "preview.json"], lambda d: d.update(adjacent_move=None))
        reject(["commit.json", "preview.json"], lambda d: d["adjacent_move"].update(position_mm=[0, 0, 0]))
        reject(["recovery.json"], lambda d: d["primary"].pop("adjacent_move"))
        reject(["recovery.json"], lambda d: d["primary"]["adjacent_move"].update(refno="24384/26733"))
        reject(["recovery.json"], lambda d: d["peers"][0]["targets"].reverse())
        reject(["writer/spatial.json"], lambda d: d["databases"][0].update(entries=0))

    def damage_head(reject, both):
        reject(both("attributes.log"), in_nozzle(57710, b"Cref Nulref", b"Cref /IO-EQUIP-065/B1"))
        reject(both("attributes.log"), in_nozzle(57712, b"Cref /IO-EQUIP-065/B1", b"Cref Nulref"))
        reject(both("attributes.log"), (b"Href NOZZLE 3", b"Href NOZZLE 1"))
        reject(both("attributes.log"), (b"D 5151.8mm", b"D 3909.8mm"))
        reject(both("check.log"), (b"NOZZLE =24381/57710", b"NOZZLE =24381/57712"))
        reject(both("pipe.rvm"), (b"/B1/E1", b"/B1/E2"))
        reject(["native/change/attributes.log"], None)
        reject(["writer/before-57712.json"], lambda d: d.update(entries=[]))
        reject(["commit.json", "preview.json"], lambda d: d.update(end="tail"))
        reject(["recovery.json"], lambda d: d["primary"].update(moved_member="24384/26736"))
        reject(["recovery.json"], lambda d: d["peers"][0]["targets"].reverse())
        reject(["commit.json"], lambda d: d.update(member_position_mm=[0, 0, 0]))
        reject(["writer/spatial.json"], lambda d: d["databases"][0].update(entries=0))

    exercise(
        source,
        lambda: files(end),
        lambda root: check(root, end),
        damage_offset if end.endswith("-offset") else damage_head if end == "head" else changes,
        "reconnect " + end,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--end", choices=("head", "tail", "head-offset", "tail-offset"), default="tail")
    args = parser.parse_args()
    test(args.source, args.end)
