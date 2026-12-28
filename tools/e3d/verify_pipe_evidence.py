import argparse
import json
import re
from pathlib import Path

from compare_demo_pipe import PIPES, compare, require
from compare_extended import PIPES as EXT
from compare_extended import compare as extended


def value(path):
    def unique(items):
        d = dict(items)
        require(len(d) == len(items), f"duplicate JSON key in {path}")
        return d

    return json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=unique)


def check_strict_details(pair):
    scopes = pair["summary"]["scopes"]
    for key in ("session", "page0"):
        details = pair[key]
        words = [d["word"] for d in details["diffs"]]
        require(
            len(set(words)) == len(words)
            and len(set(details["unexempted"])) == len(details["unexempted"])
            and set(details["unexempted"]) <= set(words)
            and len(details["diffs"]) == scopes[key]["diffs"]
            and len(details["unexempted"]) == scopes[key]["unexempted"],
            "missing strict evidence",
        )


def check_session(path, number, *, exact_records=None, retain_differences=False):
    data = value(path)
    require(
        data["session_a"] == data["session_b"] == number and data["input_a"] != data["input_b"],
        "wrong session pair",
    )
    scopes = data["summary"]["scopes"]
    require(set(scopes) == set("base elements page0 page1 record session table".split()), "missing scope")
    for scope in scopes.values():
        require(
            all(type(scope[k]) is int for k in ("unexempted", "diffs"))
            and 0 <= scope["unexempted"] <= scope["diffs"],
            "bad diff count",
        )
    passed = all(s["unexempted"] == 0 for s in scopes.values())
    require(data["summary"]["pass"] is passed, "contradictory session status")
    rec = data["content"]["record"]
    require(
        type(rec["compared"]) is int
        and (rec["compared"] >= 2 if exact_records is None else rec["compared"] == exact_records)
        and len(rec["diffs"]) == scopes["record"]["diffs"]
        and sum(1 for d in rec["diffs"] if d["exempt"] is False)
        == rec["unexempted_count"]
        == scopes["record"]["unexempted"],
        "missing record evidence",
    )
    for d in rec["diffs"]:
        if retain_differences and not passed and d["exempt"] is False:
            continue
        if d["key"].startswith("members:") or d["noun"] == "ZONE":
            require(
                d["key"] == "members:slack"
                and d["noun"] == "BRAN"
                and sorted((d["a"], d["b"]), key=len) == [[], [0]]
                and type((d["a"] or d["b"])[0]) is int,
                "order or member change",
            )
    return {
        "session": number,
        "pass": passed,
        "unexempted": {k: s["unexempted"] for k, s in scopes.items() if s["unexempted"]},
    }


def check_export(folder, connected):
    db = value(folder / "database-check.json")
    keys = {"native", "writer"}
    if connected:
        keys.update(("native-peer", "writer-peer"))
    require(set(db) == keys, "missing pre/post export checks")
    for pair in db.values():
        a, b = pair["before"], pair["after"]
        require(
            a["sha256_except_expng"] == b["sha256_except_expng"]
            and re.fullmatch("[a-fA-F0-9]{64}", a["sha256_except_expng"])
            and b["expng"] >= a["expng"],
            "database changed during export",
        )


def check_commit(folder, prefix, session, peers=False, *, targets=("24381/57710", "24381/57713")):
    commit, preview, recovery = [
        value(folder / (prefix + name + ".json")) for name in ["commit", "preview", "recovery"]
    ]
    require(
        preview["dry_run"] is True
        and preview["commit"] is None
        and not preview["peer_commits"]
        and commit["dry_run"] is False
        and commit["kind"] == "create_pipe"
        and commit["pipe"] == commit["parent_pipe"]
        and commit["zone"] == "24384/47"
        and not commit["one_way_notices"],
        "missing or invalid plan",
    )
    for k in [
        "kind",
        "zone",
        "pipe",
        "branch",
        "members",
        "head_connection",
        "tail_connection",
        "selected_hstu",
        "selected_members",
        "branch_entries",
    ]:
        require(commit[k] == preview[k], f"plan differs from commit for {k}")
    if "branches" in commit or "branches" in preview:
        require(
            commit["branches"] == preview["branches"]
            and commit["branches"]
            and all(
                commit["branches"][0][k] == commit[k]
                for k in [
                    "branch",
                    "members",
                    "head_connection",
                    "tail_connection",
                    "selected_hstu",
                    "selected_members",
                ]
            ),
            "inconsistent branches",
        )
    for plan in [preview, commit]:
        require(
            plan["error"] is None
            and plan["spatial_policy"] == "require"
            and plan["spatial"]["skipped"] == plan["spatial"]["unreachable"] == [],
            "incomplete spatial validation",
        )
    primary = recovery["primary"]
    require(
        commit["commit"]["previous"]["sesno"] == session - 1
        and commit["commit"]["written"]["sesno"]
        == session
        == primary["actual_sesno"]
        == primary["expected_sesno"]
        and primary["actual_parent_pipe"] == commit["pipe"]
        and primary["branch"] == commit["branch"]
        and primary["actual_sha256"] == primary["expected_sha256"] == commit["primary_appended_sha256"]
        and primary["status"] == primary["content_status"] == primary["session_status"] == "matched"
        and recovery["status"] == "verified"
        and recovery["kind"] == "create_pipe"
        and recovery["rollback_failures"] == []
        and len(commit["peer_commits"]) == len(recovery["peers"]) == int(peers),
        "inconsistent recovery evidence",
    )
    branches = commit.get("branches", [commit])
    require(
        primary["members_checked"] == sum(len(r["members"]) for r in branches)
        and primary.get("branches_checked", 1) == len(branches)
        and primary["written_in_session"] is True
        and primary["previously_indexed"] is False
        and primary["previous_sesno"] == session - 1
        and primary["zone"] == commit["zone"],
        "recovery hierarchy mismatch",
    )
    require(
        [g["refno"] for g in commit["branch_entries"]]
        == [
            key for branch in branches for key in [branch["branch"], *(m["refno"] for m in branch["members"])]
        ],
        "missing branch spatial entries",
    )
    if peers:
        peer = recovery["peers"][0]
        require(
            peer["actual_sesno"] == 524
            and peer["dbno"] == 7997
            and peer["status"] == "matched"
            and len(peer["targets"]) == 2
            and {t["target"] for t in peer["targets"]} == set(targets)
            and all(
                t["actual_cref"] == t["expected_cref"] == commit["branch"] and t["status"] == "matched"
                for t in peer["targets"]
            ),
            "bad nozzle peer",
        )
    return commit


def spatial(file, branch, session, members, entries):
    report = value(file)
    (db,) = report["databases"]
    require(
        report["rules"] == "confirmed"
        and report["errors"] == []
        and db["unreadable_records"] == []
        and db["refno"] == branch
        and db["sesno"] == session
        and db["authored_elements"] == members + 1
        and db["entries"] == entries
        and db["branch"]["catalogue_unreachable"]["count"] == 0,
        "bad SPAMAP evidence",
    )
    for name, count in [("coverage", members + 1), ("flags", entries), ("key0", entries)]:
        part = db[name]
        require(part["agree"] == part["total"] == count and part["waiting"] == 0, f"SPAMAP {name}")
    for name, count in [
        ("entries_k", members + 1),
        ("head", 1),
        ("tube", members),
        ("member_built_in", members),
    ]:
        part = db["branch"][name]
        require(
            part["agree"] == part["total"] == count and part["waiting"] == part["counterexamples"] == 0,
            f"SPAMAP branch {name}",
        )


def verify(demos, extended_root):
    results = {}
    sessions = {}
    for shape in PIPES:
        root = demos / shape
        check_export(root, shape == "Nozzle")
        report = compare(root / "native", root / "writer", shape)
        stored = value(root / "comparison.json")
        tty = value(root / "tty-comparison.json")
        require(
            tty["scope"] == "E3D TTY"
            and all(
                tty[k] == report[k]
                for k in report.keys()
                - {"native", "writer", "spatial_entries", "identical_descriptor_attributes"}
            ),
            "stale TTY report",
        )
        for k in report.keys() - {"native", "writer"}:
            require(report[k] == stored[k], f"stale {shape} summary {k}")
        commit = check_commit(root / "writer", "", 1215, shape == "Nozzle")
        entries = {"Straight": 1, "Elbow": 3, "Valve": 11, "Nozzle": 15}[shape]
        for side in ["writer", "native"]:
            spatial(
                root / side / "spamap-check.json", commit["branch"], 1215, len(commit["members"]), entries
            )
        sessions[shape] = check_session(root / "pipe-session-diff.json", 1215)
        results[shape] = dict(attributes=sum(report["q_att_rows"].values()), spatial_entries=entries)
    report = extended(extended_root)
    require(report == value(extended_root / "comparison.json"), "stale extended comparison")
    check_export(extended_root, False)
    for i, case in enumerate(EXT, 1215):
        commit = check_commit(extended_root / "writer", case + "-", i)
        expected = [
            {
                "reducer": ("26732", 1),
                "tee": ("26735", 1),
                "dn50": ("26739", 0),
                "dn80": ("26741", 0),
                "elbow80": ("26743", 1),
            }[case]
        ]
        if case == "tee":
            expected.append(("26737", 0))
            end = commit["branches"][1]["head_connection"]
            require(
                end["target"] == "24384/26736" and end["ppoint"] == 3 and end["write_peer_cref"] is True,
                "TEE connection",
            )
            (target,) = value(extended_root / "writer/tee-recovery.json")["primary"]["local_targets"]
            require(
                target["target"] == end["target"]
                and target["actual_cref"] == "24384/26737"
                and target["status"] == "matched",
                "TEE CREF",
            )
        require(
            [(b["branch"], len(b["members"])) for b in commit["branches"]]
            == [("24384/" + k, n) for k, n in expected],
            "missing or unexpected branch",
        )
        for k, n in expected:
            for side in ["writer", "native"]:
                spatial(extended_root / side / f"{case}-24384-{k}.json", "24384/" + k, 1219, n, 1 + 2 * n)
        sessions[case] = check_session(extended_root / f"session-{i}.json", i)
    total = report["total_rows"] + sum(d["attributes"] for d in results.values())
    return dict(
        tty="PASS",
        q_att_rows=total,
        rvm_files=len(sessions),
        dn65=results,
        extended=report["geometry"],
        recovery_reports=len(sessions),
        spatial="PASS",
        strict_database_pass=all(v["pass"] for v in sessions.values()),
        sessions=sessions,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Recompute the pipe evidence from original paired files")
    parser.add_argument("demos", type=Path)
    parser.add_argument("extended", type=Path)
    args = parser.parse_args()
    print(json.dumps(verify(args.demos, args.extended), indent=2))
