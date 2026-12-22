"""Read the fixed 2048-byte, primary-extent AMS evidence pages without an SDK."""
import struct
from collections import Counter

from write_evidence import require


PAGE = 2048
TABLES = {7618377: "CLAIM", 13387743: "INDEX", 230902453: "SPAMAP"}


def word(value):
    return type(value) is int and 0 < value < 2**32


def descriptor(data, dbno):
    require(len(data) >= 2 * PAGE and len(data) % PAGE == 0, "truncated AMS file")
    fields = struct.unpack_from(">14I", data)
    require(fields[0] == 0 and fields[2:4] == (dbno, 1) and fields[11] == 1
            and fields[13] == PAGE // 4 and 1 < fields[10] < len(data) // PAGE,
            "wrong AMS descriptor, extent or database")
    return fields[10]


def session(data, page, number):
    require(word(page) and page < len(data) // PAGE and word(number), "invalid session address")
    header = struct.unpack_from(">9I", data, page * PAGE)
    require(header[0] == 3 and header[2:4] == (1, number) and header[6] == header[8] == 1
            and 1 < header[1] < page <= header[5] < len(data) // PAGE
            and 1 < header[7] < page, "invalid physical session page")
    return {"sesno": number, "page": page, "previous_page": header[1],
            "end_page": header[5], "index_root": header[7]}


def check_row(row, physical):
    require(all(word(row.get(k)) and row[k] == v for k, v in physical.items()),
            "reported session differs from physical page")


def allocation(data, prior_page, current_page):
    require(1 < prior_page < current_page < len(data) // PAGE, "invalid allocation interval")
    counts = Counter()
    leading = 0
    for n in range(prior_page + 1, current_page):
        kind, table = struct.unpack_from(">2I", data, n * PAGE)
        label = TABLES.get(table, "other") if kind == 5 else "DATA" if kind == 7 else "other"
        counts[label] += 1
        if label == "CLAIM" and n == prior_page + 1 + leading:
            leading += 1
    return {"leading_claim_pages": leading, "between_sessions": dict(counts)}


def x5_record(data, root, low, high):
    """Follow the ELEMENT index to BRAN 24383/101743 on the X5 primary extent."""
    target = (24383, 101743)
    page = root
    parent_level = None
    while True:
        require(1 < page < high, "invalid X5 index address")
        node = struct.unpack_from(">512I", data, page * PAGE)
        level = node[2]
        used = 512 - node[6]
        require(node[:2] == (5, 13387743) and node[3:5] == (2, 2)
                and (parent_level is None or level + 1 == parent_level)
                and 11 <= used <= 512 and (used - 7) % 4 == 0, "invalid X5 index page")
        entries = [node[i:i+4] for i in range(7, used, 4)]
        if not level:
            matches = [e for e in entries if e[:2] == target]
            require(len(matches) == 1, "missing or duplicate indexed X5 branch")
            _, _, page, packed = matches[0]
            break
        # The first child may use the special start marker instead of a lower bound.
        child = entries[0]
        for entry in entries[1:]:
            if entry[:2] > target:
                break
            child = entry
        require(child[3] == 1, "wrong index child extent")
        page, parent_level = child[2], level

    offset = packed >> 13
    require(packed & 0x1fff == 1 and low <= page < high and 0 < offset <= 501,
            "index does not point to this X5 append")
    record = struct.unpack_from(">512I", data, page * PAGE)
    require(record[0] == 7 and record[offset+1:offset+4] == (*target, 808220)
            and 11 <= record[offset] <= 512-offset, "wrong X5 record owner or noun")
    return record[offset+6], record[offset+7], (record[offset+10] >> 14) & 0x3fff


def explicit_words(data, address, low, high):
    page, packed, count = address
    require(0 < count < 0x3fff, "unsupported X5 explicit length")
    words, seen = [], set()
    while page or packed:
        offset = packed >> 13
        require((page, packed) not in seen and low <= page < high
                and packed & 0x1fff == 1 and 0 < offset <= 507, "bad X5 block address")
        seen.add((page, packed))
        block = struct.unpack_from(">512I", data, page * PAGE)
        size = block[offset] & 0xffff
        require(block[0] == 7 and block[offset] >> 16 == 1 and 5 < size <= 512-offset
                and block[offset+1:offset+3] == (24383, 101743), "wrong explicit block owner")
        words.extend(block[offset+5:offset+size])
        require(len(words) <= count, "too many X5 attribute words")
        page, packed = block[offset+3:offset+5]
    require(len(words) == count, "truncated X5 attribute stream")
    return words


def cache_in_session(data, row, previous, value):
    number = row["sesno"]
    actual = session(data, row["page"], number)
    check_row(row, actual)
    prior = session(data, actual["previous_page"], number - 1)
    check_row(previous, prior)
    low, high = prior["end_page"] + 1, actual["page"]
    require(low < high and type(value) is int and 0 <= value < 2**32,
            "invalid cache session bounds or value")
    address = x5_record(data, actual["index_root"], low, high)
    fields = explicit_words(data, address, low, high)
    pos, values = 0, []
    while pos < len(fields):
        require(pos + 2 <= len(fields), "truncated X5 field header")
        key, shape = fields[pos:pos+2]
        end = pos + 2 + (shape & 0xffff)
        require(end <= len(fields), "truncated X5 field value")
        if key == 0x03BF50D7:
            require(shape == 0x0C000001, "wrong raw cache field type")
            values.append(fields[pos+2])
        pos = end
    require(values == [value], "raw cache absent, ambiguous or different on indexed X5 branch")
