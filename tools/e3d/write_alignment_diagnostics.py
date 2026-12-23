"""Compare two independently pinned histories. Diagnostics only, never a G1 result."""
import argparse
import json
from pathlib import Path
from write_evidence import require
from write_history_pages import inspect_history


def compare(a, b):
    """Explain page displacement per session; the first predecessor is an input, not new work."""
    require(a["format"] == b["format"] == "ams-history/1" and a["dbno"] == b["dbno"]
            and type(a["dbno"]) is int and a["dbno"] in (7997,7999,8000), "history database mismatch")
    x, y = a["sessions"], b["sessions"]
    require(x and len(x) == len(y), "incomplete comparison window")
    rows = []
    for i, (left, right) in enumerate(zip(x, y)):
        require(type(left["sesno"]) is int and type(right["sesno"]) is int
                and left["sesno"] == right["sesno"], "wrong paired business session")
        for group, row in ((x,left), (y,right)):
            if i:
                previous = group[i-1]
                require(row["sesno"] == previous["sesno"] + 1 and row["previous_page"] == previous["page"]
                        and row["previous_end_page"] == previous["end_page"], "incorrect predecessor")
            require(row["base_session"] == row["sesno"] - 1 and
                    1 < row["previous_page"] <= row["previous_end_page"] < row["page"] <= row["end_page"],
                    "bad history interval")
            for name, size in [("previous_tail", row["previous_end_page"] - row["previous_page"]),
                               ("appended", row["page"] - row["previous_end_page"] - 1)]:
                require(all(type(v) is int and v >= 0 for v in row[name].values())
                        and sum(row[name].values()) == size, f"truncated {name} counts")
        def delta(key):
            return left[key] - right[key]
        def totals(key):
            return {name:left[key].get(name,0)-right[key].get(name,0)
                    for name in sorted(left[key].keys() | right[key].keys())}
        tail, added = totals("previous_tail"), totals("appended")
        require(delta("page") == delta("previous_page") + sum(tail.values()) + sum(added.values()),
                "unexplained page delta")
        item = dict(session=left["sesno"], previous_pages=[left["previous_page"],right["previous_page"]],
                    prevsp_delta=delta("previous_page"), current_delta=delta("page"),
                    prior_tail_delta=tail, appended_delta=added,
                    claim_paths=[left["claim"],right["claim"]])
        if a["dbno"] == 7999:
            item["cachid"] = [left["cachid"],right["cachid"]]
            item["cache_equal"] = left["cachid"] == right["cachid"]
        rows.append(item)
    return dict(format="write-history-delta/1", dbno=a["dbno"], left=a["sha256"], right=b["sha256"],
                rows=rows, scope="DIAGNOSTIC_ONLY", production_accepted=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for side in ("left","right"):
        parser.add_argument("--"+side, required=True, type=Path)
        parser.add_argument("--"+side+"-sha256", required=True)
    parser.add_argument("--dbno", type=int, required=True, choices=(7997,7999,8000))
    parser.add_argument("--first", type=int, required=True)
    parser.add_argument("--last", type=int, required=True)
    args = parser.parse_args()
    try:
        require(not args.left.samefile(args.right), "two separate files required")
        pair = [inspect_history(getattr(args,side),getattr(args,side+"_sha256"),args.dbno,args.first,args.last)
                for side in ("left","right")]
        print(json.dumps(compare(*pair),indent=2))
    except (ValueError, TypeError, KeyError, OSError, OverflowError) as error:
        parser.exit(2, f"BLOCKED {error}\n")


if __name__ == "__main__":
    main()
