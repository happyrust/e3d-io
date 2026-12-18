"""Check full pipe deletion and same-name replacement in two E3D projects."""

import argparse
import json
import re
from pathlib import Path

from compare_demo_pipe import compare_tty, require, tty_files
from verify_pipe_evidence import check_commit, check_session, check_strict_details, spatial, value

OLD = ["24384/26731", "24384/26732", "24384/26733"]
NEW = {"PIPE": "24384/26734", "BRAN": "24384/26735", "ELBO": "24384/26736"}
SIDES = ("native", "writer")
TABLES = {
    "CLAIM": (3132, 3134),
    "HSTU": (534, 535),
    "LSTU": (2606, 2607),
    "NAME": (1838, 1841),
    "SPAMAP": (3747, 3750),
    "SPRE": (2686, 2687),
    "TYPEX": (5944, 5947),
}


def files():
    yield from (
        "integrity.json",
        "session-1216.json",
        "session-1217.json",
        "native/delete/attributes.log",
        "native/rebuild/attributes.log",
        "writer/rebuild-recovery.json",
    )
    for step in ("delete", "rebuild"):
        for suffix in ("", "-preview", "-commit"):
            yield f"writer/{step}{suffix}.json"
    for side in SIDES:
        for file in ["zone/attributes.log", "spatial.json", *tty_files("Elbow")]:
            yield f"{side}/{file}"
        for number in (1216, 1217):
            for ref in OLD:
                yield f"{side}/map-{number}-{ref.split('/')[1]}.json"


def verify_integrity(root):
    proof = value(root / "integrity.json")
    for side in SIDES:
        p = proof[side]
        require(
            p["copied"] == p["source"] == p["original_after"]
            and p["deleted"] == p["reopened"]
            and p["rebuilt"] == p["exported"],
            "DB changed",
        )
        pairs = [p[k] for k in ("source", "deleted", "rebuilt")]
        require(
            all(len(pair) == 2 and all(re.fullmatch("[0-9A-F]{64}", s) for s in pair) for pair in pairs)
            and len({pair[0] for pair in pairs}) == 3
            and len({pair[1] for pair in pairs}) == 1,
            "missing design change or unexpected peer change",
        )
    for step, baseline in [("delete", "copied"), ("rebuild", "reopened")]:
        p = proof["writer"]
        require(p[step]["before"] == p[step]["after"] == p[baseline], "preview changed project")


def verify_zone(root):
    def log(name):
        return (root / name / "attributes.log").read_text(encoding="utf-8-sig").splitlines()

    first = log("native/delete")
    require(
        first
        == [
            "PIPE /IO-L-065",
            "Ref =" + OLD[0],
            "Members",
            " 1 BRAN 1 /IO-L-065/B1",
            "",
            "BRANCH /IO-L-065/B1",
            "Ref =" + OLD[1],
            "Members",
            " 1 ELBO 1 /IO-L-065/B1/E1",
            "",
            "ELBOW /IO-L-065/B1/E1",
            "Ref =" + OLD[2],
            "PIPE /IO-L-065",
            "ZONE /1RX03-MSUP",
            "DELETE-DONE",
        ],
        "wrong original pipe",
    )
    require(
        log("native/rebuild")
        == [
            "CREATE-START",
            "ZONE /1RX03-MSUP",
            "PIPE /IO-L-065",
            "BRANCH /IO-L-065/B1",
            "ELBOW /IO-L-065/B1/E1",
            "CREATE-DONE",
        ],
        "wrong native creation",
    )
    zone = log("native/zone")
    require(
        zone == log("writer/zone")
        and len(zone) == 131
        and zone[:5] == ["ZONE-START", "ZONE /1RX03-MSUP", "Ref =24384/47", "Name /1RX03-MSUP", "Members"]
        and zone[-2:] == ["", "ZONE-DONE"],
        "bad zone",
    )
    for i, line in enumerate(zone[5:-2], 1):
        require(re.fullmatch(rf"\s*{i} STRU {i}\s*/\S+", line) and "/IO-L-065" not in line, "zone residue")


def verify_delete(folder):
    actions = [dict(op="delete", refno=r) for r in reversed(OLD)]
    require(value(folder / "delete.json") == dict(ops=actions), "wrong input")
    dry, commit = [value(folder / f"delete-{phase}.json") for phase in ("preview", "commit")]
    require(
        dry["dry_run"] is True
        and dry["commit"] is None
        and commit["dry_run"] is False
        and commit["commit"]["previous"]["sesno"] == 1215
        and commit["commit"]["written"]["sesno"] == 1216,
        "invalid delete sessions",
    )
    for d in (dry, commit):
        require([g["refno"] for g in d["branch_entries"]] == OLD[1:], "wrong removed owners")
        for g in d["branch_entries"]:
            expected = d["spatial"]["elements"][g["refno"]]["removed"]
            require(
                all(row["action"] == "remove" and row["k"] == row["key"][3] for row in g["entries"])
                and [{"key": r["key"], "value": r["value"]} for r in g["entries"]] == expected,
                "inconsistent removed entries",
            )
        state = d["spatial"]
        require(
            d["primary_dbno"] == 8000
            and d["error"] is None
            and d["spatial_policy"] == "require"
            and d["ops"] == [dict(index=i, **op) for i, op in enumerate(actions)]
            and state["skipped"] == state["unreachable"] == []
            and set(state["elements"]) == set(OLD),
            "incomplete deletion",
        )
        for i, ref in enumerate(OLD):
            e = state["elements"][ref]
            require(
                "Deleted" in e["causes"]
                and e["registered"] == []
                and len(e["removed"]) == i
                and all(entry["key"][1:3] == [24384, 26731 + i] for entry in e["removed"]),
                "missing spatial removals",
            )
    require(
        dry["branch_entries"] == commit["branch_entries"]
        and dry["spatial"]["elements"] == commit["spatial"]["elements"],
        "different preview",
    )


def verify_indexes(root, session):
    p = root / f"session-{session}.json"
    count = 1 if session == 1216 else 4
    verdict = check_session(p, session, exact_records=count)
    data = value(p)
    check_strict_details(data)
    content = data["content"]
    require(
        content["base_session"] == 1214
        and content["elements"]["changed_a"] == content["elements"]["changed_b"] == count,
        "wrong changed set",
    )
    for side, k in zip(SIDES, ("input_a", "input_b")):
        require(
            data[k].replace("\\", "/").endswith(f"/{side}/AvevaMarineSample/ams000/ams8000_0001"), "wrong DB"
        )
        for ref in OLD:
            m = value(root / side / f"map-{session}-{ref.split('/')[1]}.json")
            require(
                m["refno"] == ref
                and m["sesno"] == session
                and m["db"] == data[k]
                and m["entries"] == []
                and m["entries_in_table"] == TABLES["SPAMAP"][session - 1216],
                "stale map",
            )
    for name in ("record", "elements", "table", "page1", "base"):
        require(
            content[name]["diff_count"]
            == content[name]["unexempted_count"]
            == data["summary"]["scopes"][name]["diffs"]
            == 0
            and content[name].get("diffs", []) == [],
            "unexpected difference",
        )
    tables = content["table"]["compared"]
    require(
        len(tables) == len(TABLES) and {t["table"] for t in tables} == set(TABLES),
        "incomplete index comparison",
    )
    for t in tables:
        require(
            t["entries_a"] == t["entries_b"] == TABLES[t["table"]][session - 1216]
            and t["diffs"] == t["unexempted"] == 0,
            "stale index",
        )
    return verdict


def check(root):
    for relative in ["zone/attributes.log", "spatial.json"]:
        require(
            not (root / "native" / relative).samefile(root / "writer" / relative), "shared delete evidence"
        )
    verify_integrity(root)
    verify_zone(root)
    verify_delete(root / "writer")
    sessions = [verify_indexes(root, n) for n in (1216, 1217)]
    c = check_commit(root / "writer", "rebuild-", 1217)
    require(
        c["pipe"] == NEW["PIPE"]
        and c["branch"] == NEW["BRAN"]
        and c["members"] == [{"noun": "ELBO", "refno": NEW["ELBO"]}],
        "wrong new identities",
    )
    spec = value(root / "writer/rebuild.json")
    require(
        spec["kind"] == "create_pipe"
        and spec["name"] == "/IO-L-065"
        and spec["branch"]["name"] == "/IO-L-065/B1"
        and [m["name"] for m in spec["branch"]["members"]] == ["/IO-L-065/B1/E1"],
        "wrong reused names",
    )
    for side in SIDES:
        spatial(root / side / "spatial.json", NEW["BRAN"], 1217, 1, 3)
    report, refs = compare_tty(root / "native", root / "writer", "Elbow")
    require(refs == NEW, "stale references")
    return dict(
        result="PASS",
        deleted=OLD,
        rebuilt=NEW,
        remaining_zone_members=124,
        q_att_rows=sum(report["q_att_rows"].values()),
        normalized_rvm_sha256=report["normalized_rvm_sha256"],
        attribute_sha256=report["attribute_log_sha256"],
        sessions=sessions,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    print(json.dumps(check(parser.parse_args().root), indent=2))
