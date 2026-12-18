"""Corrupt each phase of a delete and same-name recreate on throwaway evidence."""

import argparse
from pathlib import Path

from compare_pipe_delete import check, files
from test_equipment import exercise


def test(source):
    def changes(reject, both):
        zone = [s + "/zone/attributes.log" for s in ("native", "writer")]
        reject(zone, (b"1 STRU 1 ", b"1 PIPE 1 "))
        reject(zone, (b"ZONE-DONE", b"PARTIAL"))
        reject(["native/delete/attributes.log"], (b"Ref =24384/26733", b"Ref =24384/26731"))
        reject(["native/rebuild/attributes.log"], None)
        reject(["writer/delete.json"], lambda d: d["ops"].reverse())
        reject(["writer/delete-commit.json"], lambda d: d["commit"]["written"].update(sesno=1217))
        reject(["writer/delete-preview.json"], lambda d: d.update(dry_run=False))
        summaries = ["writer/delete-preview.json", "writer/delete-commit.json"]
        reject(summaries, lambda d: d["spatial"]["elements"]["24384/26733"]["removed"].pop())
        reject(summaries, lambda d: d["branch_entries"][0]["entries"][0].update(action="register"))
        reject(["writer/rebuild.json"], lambda d: d.update(name="/DIFFERENT"))
        reject(
            ["writer/rebuild-recovery.json"], lambda d: d["primary"].update(actual_parent_pipe="24384/26731")
        )
        reject(["writer/rebuild-commit.json"], lambda d: d.update(branch="24384/26732"))
        reject(["integrity.json"], lambda d: d["writer"]["delete"]["after"].reverse())
        reject(["integrity.json"], lambda d: d["native"]["source"].reverse())
        reject(["integrity.json"], lambda d: d["writer"]["exported"].reverse())
        reject(["session-1216.json"], lambda d: d["content"]["record"].update(compared=0))
        reject(["session-1216.json"], lambda d: d["content"]["table"]["compared"].pop())
        reject(["session-1217.json"], lambda d: d["content"]["table"]["compared"][3].update(entries_a=1838))
        reject(["session-1217.json"], lambda d: d["content"]["record"].update(compared=1))
        reject(["session-1216.json"], lambda d: d["session"]["diffs"].pop())
        reject(["writer/map-1216-26731.json"], None)
        reject(["native/map-1216-26732.json"], lambda d: d.update(entries=[[42]]))
        reject(["writer/map-1217-26733.json"], lambda d: d.update(sesno=1216))
        reject(["writer/spatial.json"], lambda d: d["databases"][0].update(entries=4))
        reject(both("attributes.log"), (b"Ref =24384/26734", b"Ref =24384/26731"))
        reject(both("pipe.rvm"), (b"/B1/E1", b"/B1/E2"))
        reject(both("check.log"), (b"HEAD", b"TAIL"))

    exercise(source, files, check, changes, "pipe deletion")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    test(parser.parse_args().source)
