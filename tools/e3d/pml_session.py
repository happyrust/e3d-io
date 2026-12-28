"""Bind each DN65 Q SESSION block to the local DATE, USER and DESC of the committed page."""

from datetime import datetime
import hashlib
import re
import struct

from write_evidence import require
from write_session_pages import PAGE


MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split()
STAMP = re.compile(
    r" *Date: +([0-9]{1,2}):([0-9]{2}) +([0-9]{1,2}) ([A-Za-z]{3}) ([0-9]{4})"
    r" User: ([^ \t\r\n]+) Description: ([^\r\n]*)"
)


def parse_stamp(line):
    match = STAMP.fullmatch(line)
    require(match and match[4] in MONTHS, "malformed Q SESSION date, user or description")
    date = datetime(int(match[5]), MONTHS.index(match[4]) + 1, int(match[3]), int(match[1]), int(match[2]))
    return dict(date=date.isoformat(timespec="minutes"), user=match[6], comment=match[7])


def verify_stamp(line, record, db):
    try:
        observed = parse_stamp(line)
    except ValueError as error:
        raise ValueError(f"{db}: invalid Q SESSION details: {error}") from error
    # Q SESSION prints local DATE to the minute, not UDATE or the log collection time.
    expected = dict(date=record["date"][:16], user=record["user"], comment=record["comment"])
    for key, value in expected.items():
        require(observed[key] == value, f"{db}: Q SESSION {key} differs from the written page")


def _text(page, word, limit):
    # The AMS 3.1 fixture uses UTF-8 and NUL padding to the next 4-byte boundary.
    size = struct.unpack_from(">I", page, word * 4)[0]
    require(size <= limit, "session text crosses field boundary")
    start = (word + 1) * 4
    value = bytes(page[start : start + size * 4]).rstrip(b"\x00")
    require((len(value) + 3) // 4 == size, "invalid session text padding")
    text = value.decode("utf8")
    require(text.isprintable(), "invalid control character in session text")
    return text


def session_page(page, number, address, previous, end):
    """The layout is defined in src/session/mod.rs; dates are database-local, not host-local."""
    require(len(page) == PAGE and type(number) is int and number > 0, "invalid session page or number")
    words = struct.unpack_from(">17I", page)
    require(
        words[:4] == (3, previous, 1, number)
        and words[5:7] == (end, 1)
        and 1 < previous < address <= end
        and words[12] == 4,
        "wrong session page or predecessor",
    )
    require(1 <= words[13] <= 9999 and words[15] < 32 * 24 and words[16] < 3600, "bad session DATE")
    day, hour = divmod(words[15], 24)
    minute, second = divmod(words[16], 60)
    when = datetime(words[13], words[14], day, hour, minute, second)
    user = _text(page, 30, 9)
    require(user, "empty session user")
    return dict(date=when.isoformat(), user=user, comment=_text(page, 40, 158))


def committed_sessions(folder, entries, operation_id, hashes, project=None):
    """Use only the append protected by the journal. Never open a path recorded in evidence."""
    from check_write_readiness import regular
    from pml_snapshot import DBS, DESIGN, MAX_DELTA, snapshot_pages

    if project is None:
        pages = snapshot_pages(folder, hashes, operation_id)
    result = {}
    for item in entries:
        db = str(item["dbno"])
        expected = item["expected"]
        numbers = (item["end"], item["page"], item["previous"], expected["end"],
                   expected["page"], expected["bytes"], expected["session"])
        require(all(type(n) is int and n > 0 for n in numbers), "invalid session address or length")
        start = item["end"] + 1
        stop = expected["end"] + 1
        address = expected["page"]
        require(
            db in DESIGN and db not in result
            and expected["sha256"] == hashes[db]
            and expected["session"] == item["previous"] + 1
            and 1 < item["page"] < start <= address < stop
            and stop * PAGE == expected["bytes"]
            and (stop - start) * PAGE <= MAX_DELTA,
            "invalid committed page range",
        )
        if project is not None:
            with regular(project / DESIGN[db]).open("rb") as stream:
                stream.seek(start * PAGE)
                tail = stream.read((stop - start) * PAGE)
        else:
            data, raw = pages[db]
            indexes = data["pages"]
            count = stop - start
            require(
                data["length"] == stop * PAGE and indexes[-count:] == list(range(start, stop)),
                f"{db}: missing journal append in snapshot",
            )
            tail = raw[-count * PAGE :]
        require(
            len(tail) == (stop - start) * PAGE
            and hashlib.sha256(tail).hexdigest() == expected["appended_sha256"],
            f"{db}: changed journal append",
        )
        offset = (address - start) * PAGE
        result[db] = session_page(
            tail[offset : offset + PAGE], expected["session"], address, item["page"], expected["end"]
        )
    require(set(result) == set(DBS), "incomplete session metadata")
    return result
