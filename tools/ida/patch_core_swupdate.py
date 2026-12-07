# -*- coding: utf-8 -*-
"""Neutralise core.dll's swupdate exit check.

sub_5B83FB0 (RVA 0xA13FB0) is the only function that performs the
POST http://swupdate.aveva.com/aveva/swupdatecheck. Its only caller is
sub_5B849F0. The patch rewrites the entry with

    mov eax, 200   ; 200 = "up to date", the normal no-update result
    ret 0x24       ; pop the function's 9 stack arguments

so the function returns immediately and no WinHTTP handle is ever opened.

Usage: patch_core_swupdate.py <core.dll> [--check]
"""
import hashlib
import sys

import pefile

RVA = 0xA13FB0
ORIGINAL = bytes.fromhex("558bec81ecd8040000")
PATCHED = bytes.fromhex("b8c8000000c22400")


def file_offset(pe, rva):
    for s in pe.sections:
        if s.VirtualAddress <= rva < s.VirtualAddress + max(s.Misc_VirtualSize, s.SizeOfRawData):
            return s.PointerToRawData + (rva - s.VirtualAddress)
    raise ValueError(f"RVA {rva:#x} is not mapped")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest().upper()


def main():
    if len(sys.argv) < 2:
        print("usage: patch_core_swupdate.py <core.dll> [--check]", file=sys.stderr)
        return 2
    path = sys.argv[1]
    check_only = "--check" in sys.argv[2:]

    pe = pefile.PE(path, fast_load=True)
    off = file_offset(pe, RVA)
    with open(path, "rb") as fh:
        fh.seek(off)
        current = fh.read(len(ORIGINAL))

    print(f"path    {path}")
    print(f"rva     {RVA:#x}  file offset {off:#x}")
    print(f"before  {current.hex()}")
    print(f"sha256  {sha256(path)}")

    if current == PATCHED + ORIGINAL[len(PATCHED):]:
        print("state   already patched")
        return 0
    if current[:len(ORIGINAL)] != ORIGINAL:
        print(f"state   unexpected bytes, expected {ORIGINAL.hex()}", file=sys.stderr)
        return 1
    if check_only:
        print("state   patchable")
        return 0

    with open(path, "r+b") as fh:
        fh.seek(off)
        fh.write(PATCHED)
        fh.flush()
    with open(path, "rb") as fh:
        fh.seek(off)
        after = fh.read(len(ORIGINAL))
    print(f"after   {after.hex()}")
    print(f"sha256  {sha256(path)}")
    if after[:len(PATCHED)] != PATCHED:
        print("state   write verification failed", file=sys.stderr)
        return 1
    print("state   patched")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
