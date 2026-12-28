"""Session-pinned, replay-free evidence for disposable AMS layout comparisons."""

import hashlib
import struct
import zipfile

from check_write_readiness import regular
from write_evidence import document_hash, require
from write_history_pages import TARGETS, claim_path, spatial_entries
from write_session_pages import (
    PAGE,
    TABLES,
    descriptor,
    indexed_cache,
    page_counts,
    session,
    split_allocation,
)

MAX_CHANGED = 2048
MAX_DB = 256 * 1024 * 1024


def sha(data):
    return hashlib.sha256(data).hexdigest()


def physical(data, dbno, n):
    """The descriptor and PREVSP on *this* side are authoritative, not the other file's page IDs."""
    row = session(data, descriptor(data, dbno), n)
    prior = session(data, row["previous_page"], n - 1)
    base, reason = struct.unpack_from(">2I", data, row["page"] * PAGE + 0x7F0)
    require(base == n - 1 and reason != 15, "wrong business session or logout page")
    result = dict(**row, base=base, reason=reason, sha256=sha(data), size=len(data))
    result.update(split_allocation(data, prior["page"], prior["end_page"], row["page"]))
    result["current_tail"] = page_counts(data, row["page"] + 1, row["end_page"] + 1)[0]
    result["order"] = []
    for i in range(prior["page"] + 1, row["end_page"] + 1):
        kind, table = struct.unpack_from(">II", data, i * PAGE)
        label = (
            TABLES.get(table, f"TABLE:{table}")
            if kind == 5
            else {3: "SESSION", 7: "DATA"}.get(kind, f"TYPE:{kind}")
        )
        result["order"].append(label)
    if dbno != 7999 or n > 242:
        result["claim"] = claim_path(data, row, dbno)
        if dbno == 7999:
            result["cache"] = indexed_cache(data, row, prior)
            result["branch_map"] = spatial_entries(data, row, TARGETS[dbno])["entries"]
            result["elbow_map"] = spatial_entries(data, row)["entries"]
    return result


def changed(before, after):
    require(
        len(before) <= len(after) <= MAX_DB and len(before) % PAGE == len(after) % PAGE == 0,
        "unsupported AMS file size",
    )
    old, new = memoryview(before), memoryview(after)
    pages = [i // PAGE for i in range(0, len(new), PAGE) if old[i : i + PAGE] != new[i : i + PAGE]]
    require(0 < len(pages) <= MAX_CHANGED, "empty or excessive AMS delta")
    return pages


def transition(before, after, dbno, n):
    base = session(before, descriptor(before, dbno), n - 1)
    result = physical(after, dbno, n)
    prior = session(after, result["previous_page"], n - 1)
    require(
        base["page"] == prior["page"]
        and base["previous_page"] == prior["previous_page"]
        and base["index_root"] == prior["index_root"]
        and base["end_page"] <= prior["end_page"],
        "broken predecessor or regressing end page",
    )
    result["before"] = dict(**base, sha256=sha(before), size=len(before))
    result["extended_tail"] = page_counts(after, base["end_page"] + 1, prior["end_page"] + 1)[0]
    if dbno != 7999 or n > 243:
        result["claim_before"] = claim_path(before, base, dbno)
        result["claim_prior"] = claim_path(after, prior, dbno)
    return result


def capture(folder, side, dbno, n, before, after):
    require(side in ("a", "b") and dbno in TARGETS, "bad layout side")
    report = transition(before, after, dbno, n)
    return dict(**report, **write_delta(folder, f"pages-{dbno}-{side}.zip", before, after))


def write_delta(folder, name, before, after):
    pages = changed(before, after)
    path = folder / name
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        for i in pages:
            archive.writestr(f"{i}.page", after[i * PAGE : (i + 1) * PAGE])
    return dict(delta_sha256=sha(regular(path).read_bytes()), changed=pages)


def capture_series(folder, before, after):
    return dict(
        size=len(after),
        sha256=sha(after),
        before=dict(sha256=sha(before)),
        **write_delta(folder, "controls.zip", before, after),
    )


def restore_delta(folder, name, before, report):
    require(
        name in {"controls.zip", *(f"pages-{db}-{side}.zip" for db in TARGETS for side in "ab")},
        "unexpected layout archive",
    )
    name = regular(folder / name)
    require(
        name.stat().st_size < 2 * PAGE * MAX_CHANGED
        and sha(name.read_bytes()) == report["delta_sha256"]
        and sha(before) == report["before"]["sha256"],
        "wrong layout input or delta",
    )
    size, ids = report["size"], report["changed"]
    require(
        type(size) is int
        and len(before) <= size <= MAX_DB
        and size % PAGE == 0
        and type(ids) is list
        and 0 < len(ids) <= MAX_CHANGED
        and all(type(i) is int and 0 <= i < size // PAGE for i in ids)
        and ids == sorted(set(ids)),
        "invalid changed pages",
    )
    data = bytearray(before)
    data.extend(bytes(size - len(data)))
    with zipfile.ZipFile(name) as archive:
        require(archive.namelist() == [f"{i}.page" for i in ids], "missing or duplicate page")
        for page, info in zip(ids, archive.infolist(), strict=True):
            require(
                info.file_size == PAGE and info.compress_type == zipfile.ZIP_DEFLATED,
                "bad page length or encoding",
            )
            chunk = archive.read(info)
            require(len(chunk) == PAGE, "truncated page")
            data[page * PAGE : (page + 1) * PAGE] = chunk
    require(changed(before, data) == ids and sha(data) == report["sha256"], "layout page checksum mismatch")
    return bytes(data)


def reconstruct(folder, side, dbno, n, before, report):
    require(side in ("a", "b") and dbno in TARGETS, "bad layout side")
    data = restore_delta(folder, f"pages-{dbno}-{side}.zip", before, report)
    ids = report["changed"]
    actual = transition(before, data, dbno, n)
    require(
        document_hash(report)
        == document_hash(dict(**actual, delta_sha256=report["delta_sha256"], changed=ids)),
        "layout does not match recorded pages",
    )
    return bytes(data)


def divergence(a, b):
    require(a["sesno"] == b["sesno"], "different sessions")
    first = next(
        (i for i, (x, y) in enumerate(zip(a["order"], b["order"])) if x != y),
        min(len(a["order"]), len(b["order"])),
    )
    first_change = None
    if first < max(len(a["order"]), len(b["order"])):
        first_change = []
        for state in (a, b):
            pos = state["previous_page"] + 1 + first
            stage = (
                "previous_tail"
                if pos <= state["previous_end_page"]
                else "appended"
                if pos < state["page"]
                else "session"
                if pos == state["page"]
                else "current_tail"
            )
            first_change.append(
                dict(page=pos, stage=stage, kind=state["order"][first])
                if first < len(state["order"])
                else None
            )
    return dict(
        first_type_change=first_change,
        page_delta=a["page"] - b["page"],
        previous_delta=a["previous_page"] - b["previous_page"],
        previous_tail_delta=(a["previous_end_page"] - a["previous_page"])
        - (b["previous_end_page"] - b["previous_page"]),
        appended_delta=(a["page"] - a["previous_end_page"]) - (b["page"] - b["previous_end_page"]),
        current_tail_delta=(a["end_page"] - a["page"]) - (b["end_page"] - b["page"]),
    )
