"""Copy a closed inventory and publish only independently rechecked G1 evidence."""
import hashlib
from pathlib import Path, PureWindowsPath
import shutil
import tempfile

from write_evidence import document_hash, reference_dbno, require, strict_result


def regular(path):
    require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_nlink == 1,
            f"linked or missing evidence {path.name}")
    return path


def digest(path):
    with regular(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def snapshot(entries, *, copy_to=None):
    """Only trusted scenario inventories can select originals. Keep the hash tied to each name."""
    hashes, seen = {}, set()
    for name, source in entries:
        relative = PureWindowsPath(name)
        require(relative.parts and relative.as_posix() == name and not relative.anchor
                and ".." not in relative.parts and ":" not in name and relative not in seen,
                f"unsafe or duplicate capture name {name}")
        seen.add(relative)
        hashes[name] = digest(source)
        if copy_to is not None:
            dest = copy_to / name
            require(dest.resolve() == dest and dest.is_relative_to(copy_to), "linked capture destination")
            dest.parent.mkdir(parents=True, exist_ok=True)
            with regular(source).open("rb") as src, dest.open("xb") as dst:
                shutil.copyfileobj(src, dst, 1024 * 1024)
    require(hashes, "empty capture")
    return hashes


def _word(x):
    return type(x) is int and 0 <= x < 2**32


def _words(x):
    return isinstance(x, list) and all(_word(w) for w in x)


def _check_differences(pair, key):
    """An unexplained difference must name what actually differed, not just a count."""
    db = int(key.rsplit("/", 1)[1])
    content = pair["content"]
    for page in (pair["session"], pair["page0"], content["page1"]):
        for diff in page["diffs"]:
            require(_word(diff["a"]) and _word(diff["b"]) and diff["a"] != diff["b"],
                    f"invalid differing words {key}")
    actions = (None, "inserted", "modified", "rewritten", "deleted")
    for diff in content["elements"]["diffs"]:
        require(reference_dbno(diff["refno"]) == db and diff["a"] in actions and diff["b"] in actions
                and diff["a"] != diff["b"], f"invalid element difference {key}")
    record = content["record"]
    if record["diffs"]:
        require(type(record.get("compared")) is int and
                record["compared"] >= len({row["refno"] for row in record["diffs"]}),
                f"invalid record comparison count {key}")
    for diff in record["diffs"]:
        a, b = diff["a"], diff["b"]
        require(reference_dbno(diff["refno"]) == db and isinstance(diff["noun"], str) and diff["noun"]
                and isinstance(diff["key"], str) and diff["key"] and diff["key"] != "unreadable"
                and all(x is None or _words(x) for x in (a, b)) and a != b,
                f"invalid record difference {key}")
    for diff in content["table"]["diffs"]:
        a, b = diff["a"], diff["b"]
        kind = diff["kind"]
        require(_words(diff["key"]) and all(x is None or _words(x) for x in (a, b))
                and (not diff["key"]) == (kind in ("table_only_a", "table_only_b", "shape"))
                and (kind != "shape" or (a is not None and b is not None and len(a) == len(b) == 2))
                and (kind in ("table_only_a", "table_only_b") or a != b),
                f"invalid table difference {key}")


def score(failed, key, pair, session, tables=()):
    """Keep complete strict failures; malformed or contradictory evidence still raises."""
    passed = strict_result(pair, session, key, tables)
    _check_differences(pair, key)
    if not passed:
        failed[key] = {scope: totals["unexempted"] for scope, totals in pair["summary"]["scopes"].items()
                       if totals["unexempted"]}


def check_binding(row, batch, diagnostics, kind):
    key = row["case"]
    expected = batch["rows"][key]
    require(all(row[field]["sha256"].lower() == value["sha256"] if isinstance(value, dict)
                else row[field] == value for field, value in expected.items()),
            f"wrong {kind} capture or runtime {key}")
    if key in batch["failed"]:
        diagnostics[key] = {
            "unexempted": [f"{name}: {count}" for name, count in batch["failed"][key].items()]
        }


def publish(folder, target, sources, inventory, validate, *, kind):
    """Validate the staged copy, recheck the source and reserve the destination only on success."""
    def available():
        require(folder.resolve(strict=True) == folder and target.is_relative_to(folder)
                and target.resolve() == target and not target.is_symlink(), f"linked {kind} destination")
        require(not target.exists(), f"{kind} capture already present")

    available()
    for source in sources:
        require(source.resolve(strict=True) == source and not source.is_relative_to(folder)
                and not folder.is_relative_to(source), f"overlapping {kind} source and candidate")
    with tempfile.TemporaryDirectory(dir=folder, prefix=f".collect-{kind}-") as tmp:
        stage = Path(tmp) / target.name
        hashes = snapshot(inventory(), copy_to=stage)
        result = validate(stage, document_hash(hashes))
        require(snapshot(inventory()) == hashes, f"{kind} source changed during collection")
        available()
        target.parent.mkdir(parents=True, exist_ok=True)
        available()
        stage.rename(target)
    return result
