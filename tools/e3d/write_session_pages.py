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


def page_counts(data, start, stop, *, origin=0):
    """Count absolute physical pages in [start, stop), also for a retained tail."""
    require(all(type(v) is int for v in (origin, start, stop))
            and 0 <= origin <= start <= stop <= origin + len(data) // PAGE, "bad page interval")
    counts = Counter()
    prefix = 0
    for page in range(start, stop):
        kind, table = struct.unpack_from(">2I", data, (page - origin) * PAGE)
        label = TABLES.get(table, "other") if kind == 5 else "DATA" if kind == 7 else "other"
        counts[label] += 1
        if label == "CLAIM" and page == start + prefix:
            prefix += 1
    return dict(counts), prefix


def split_allocation(data, prior_page, prior_end, current_page, *, origin=0):
    """Never assign the previous session's extended tail to the new write."""
    require(all(word(n) for n in (prior_page, prior_end, current_page))
            and prior_page <= prior_end < current_page, "invalid prior end")
    tail, leading = page_counts(data, prior_page + 1, prior_end + 1, origin=origin)
    appended, prefix = page_counts(data, prior_end + 1, current_page, origin=origin)
    return dict(previous_end_page=prior_end, previous_tail=tail, appended=appended,
                previous_leading_claim=leading, appended_leading_claim=prefix)


def allocation(data, prior_page, current_page):
    require(1 < prior_page < current_page < len(data) // PAGE, "invalid allocation interval")
    counts, leading = page_counts(data, prior_page + 1, current_page)
    return {"leading_claim_pages": leading, "between_sessions": counts}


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
        keys = [entry[:2] for entry in entries]
        if level and keys[0] == (0x80000001, 0x80000001):
            keys[0] = (-1, -1)
        require(all(a < b for a, b in zip(keys, keys[1:])), "unordered X5 ELEMENT index")
        if not level:
            matches = [e for e in entries if e[:2] == target]
            require(len(matches) == 1, "missing or duplicate indexed X5 branch")
            _, _, page, packed = matches[0]
            break
        # The first child may use the special start marker instead of a lower bound.
        require(keys[0] <= target and len({e[2] for e in entries}) == len(entries)
                and all(e[3] == 1 and 1 < e[2] < high for e in entries),
                "invalid X5 child or target range")
        child = entries[0]
        for entry in entries[1:]:
            if entry[:2] > target:
                break
            child = entry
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


def indexed_cache(data, row, previous):
    number = row["sesno"]
    actual = session(data, row["page"], number)
    check_row(row, actual)
    prior = session(data, actual["previous_page"], number - 1)
    check_row(previous, prior)
    low, high = prior["end_page"] + 1, actual["page"]
    require(low < high, "invalid cache session bounds")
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
    require(len(values) == 1, "raw cache absent or ambiguous on indexed X5 branch")
    return values[0]


def cache_in_session(data, row, previous, value):
    require(type(value) is int and 0 <= value < 2**32 and indexed_cache(data, row, previous) == value,
            "raw cache different on indexed X5 branch")
