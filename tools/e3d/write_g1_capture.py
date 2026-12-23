"""Copy a closed inventory and publish only independently rechecked G1 evidence."""
import hashlib
from pathlib import Path, PureWindowsPath
import shutil
import tempfile

from write_evidence import document_hash, require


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
