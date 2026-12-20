"""Stream an independent AMS copy to a fresh NTFS-compressed local directory."""
import argparse
import hashlib
import os
import time
import shutil
import subprocess
from pathlib import Path


def check_path(path):
    if (os.name != "nt" or not path.is_absolute() or len(path.drive) != 2
            or path.drive[0].upper() not in "DEFGHIJKLMNOPQRSTUVWXYZ"
            or path.resolve() != path or any(p.is_symlink() or p.is_junction() for p in (path, *path.parents))):
        raise ValueError("expected an absolute local non-system path without links")


def copy_project(src, dst):
    check_path(src)
    check_path(dst)
    if dst.exists() or dst.is_relative_to(src) or src.is_relative_to(dst) or not src.is_dir():
        raise ValueError("expected an independent new project directory")
    dst.mkdir(parents=True)
    compact = Path(os.environ["SystemRoot"]) / "System32/compact.exe"
    subprocess.run([compact, "/C", "/Q", dst], stdout=subprocess.DEVNULL, check=True)
    if not dst.stat().st_file_attributes & 2048:
        raise ValueError("compressed scratch unavailable")
    count = 0
    for path in sorted(src.rglob("*")):
        if path.is_junction() or path.is_symlink() or path.resolve() != path:
            raise ValueError(f"unexpected link at {path}")
        target = dst / path.relative_to(src)
        if path.is_dir():
            target.mkdir()
            continue
        digest = hashlib.sha256()
        # Closing each bounded chunk releases temporary NTFS compression
        # reservations. Do not start the runtime until both copies match.
        with path.open("rb") as source:
            offset = 0
            while True:
                chunk = source.read(16 * 1024 * 1024)
                if not chunk and offset:
                    break
                limit = time.monotonic() + 120
                while shutil.disk_usage(dst).free < 1024**3 + len(chunk):
                    if time.monotonic() >= limit:
                        raise ValueError("insufficient space for the next block")
                    time.sleep(3)
                with target.open("ab" if offset else "xb") as dest:
                    if dest.tell() != offset or target.is_symlink() or target.stat().st_nlink != 1:
                        raise ValueError("unexpected destination identity")
                    dest.write(chunk)
                offset += len(chunk)
                digest.update(chunk)
                if not chunk:
                    break
        with target.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").digest() != digest.digest():
                raise ValueError(f"copy verification failed for {path.name}")
        count += 1
    print(f"Verified {count} copied files")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    copy_project(args.source, args.destination)
