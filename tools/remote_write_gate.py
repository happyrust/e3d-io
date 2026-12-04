#!/usr/bin/env python3
"""Zero-pollution remote write & read parity gate against live E3D 3.1 on e3d-win.

Gates:
  A: Read-only ATTLIST parity between remote E3D 3.1 (`APS`) and local `e3d-descriptor extract-complete`.
  B: Two-way interoperability:
       1) Local `e3d-write apply` -> upload to isolated Windows sandbox
       2) Remote E3D 3.1 reads elements, modifies BOX + creates CYLI + SAVEWORK
       3) Pull back -> verify `sessions`, `spamap-check --rules confirmed`, `extract-complete`
  C: Commit parity:
       Remote E3D 3.1 sandbox `NEW EQUI /E3DIO-PARITY` + `SAVEWORK` vs local `e3d-write apply`
       on byte-identical baseline, checked via `e3d-descriptor session-diff --page0`.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any


REPO_ROOT = Path(__file__).resolve().parent.parent
WORKSPACE_ROOT = REPO_ROOT.parent
MCP_SRC = WORKSPACE_ROOT / "e3d-tty-mcp" / "src"
if str(MCP_SRC) not in sys.path:
    sys.path.insert(0, str(MCP_SRC))

from e3d_tty_mcp.config import PROJECTS, ProjectSpec, SSH_HOST  # noqa: E402
from e3d_tty_mcp.guard import build_attlist_commands  # noqa: E302, E402
from e3d_tty_mcp.ssh_runner import (  # noqa: E402
    _ps_single_quote,
    run_remote_powershell,
    run_tty_macro,
)


E3D_DESCRIPTOR_BIN = REPO_ROOT / "target" / "debug" / "e3d-descriptor"
E3D_WRITE_BIN = REPO_ROOT / "target" / "debug" / "e3d-write"
SCHEMA_E3D31 = REPO_ROOT / "schema" / "e3d31"
EXEMPT_TSV = REPO_ROOT / "tools" / "e3d" / "parity_exempt.tsv"

TARGET_DB_NAME = "aps250164_0001"
GATE_A_TARGETS = (
    ("aps250172_0001", "2013286716/2", "ZONE"),
    ("aps250164_0001", "2013286708/2", "ZONE"),
    ("aps250164_0001", "2013286708/1549", "BOX"),
)

SANDBOX_ROOT_WIN = r"C:\e3d-tty\scratch-write"
APS_SPEC = PROJECTS["APS"]
APS_ORIG_ROOT_WIN = rf"{APS_SPEC.projects_dir}\{APS_SPEC.project_name}"


class GateFailure(RuntimeError):
    """Raised when any verification check in a remote write gate fails."""


def _win_to_scp_path(win_path: str) -> str:
    return win_path.replace("\\", "/")


async def _run_ps_with_retry(
    script: str,
    *,
    ssh_host: str = SSH_HOST,
    timeout_secs: int = 120,
    retries: int = 3,
) -> str:
    last_err = ""
    for attempt in range(1, retries + 1):
        res = await run_remote_powershell(
            script, ssh_host=ssh_host, timeout_secs=timeout_secs
        )
        if res.returncode == 0:
            return res.stdout
        last_err = (
            f"rc={res.returncode}, stdout={res.stdout!r}, stderr={res.stderr!r}"
        )
        if res.returncode == 255 and attempt < retries:
            await asyncio.sleep(2.0 * attempt)
            continue
        break
    raise GateFailure(f"Remote PowerShell failed: {last_err}")


async def _run_tty_with_retry(
    *,
    commands: str,
    project: ProjectSpec,
    mdb: str = "/ALL",
    login: str = "SYSTEM/XXXXXX",
    timeout_secs: int = 120,
    ssh_host: str = SSH_HOST,
    retries: int = 2,
) -> dict[str, Any]:
    last_res: dict[str, Any] | None = None
    for attempt in range(1, retries + 1):
        res = await run_tty_macro(
            commands=commands,
            project=project,
            mdb=mdb,
            login=login,
            timeout_secs=timeout_secs,
            keep_artifacts=False,
            ssh_host=ssh_host,
        )
        last_res = res
        if res.get("ok") and res.get("marker_found"):
            return res
        # Retry only on transient SSH connection drops (rc=255), never on E3D runtime errors.
        if res.get("exit_code") == 255 and attempt < retries:
            await asyncio.sleep(2.0)
            continue
        break
    raise GateFailure(f"Remote E3D TTY run failed: {json.dumps(last_res, ensure_ascii=False)}")


def _scp_transfer(src: str, dst: str, *, retries: int = 3) -> None:
    cmd = ["scp", "-o", "BatchMode=yes", src, dst]
    last_stderr = ""
    last_rc = -1
    for attempt in range(1, retries + 1):
        proc = subprocess.run(cmd, capture_output=True, text=True)
        if proc.returncode == 0:
            return
        last_rc = proc.returncode
        last_stderr = proc.stderr.strip()
        if proc.returncode == 255 and attempt < retries:
            time.sleep(2.0 * attempt)
            continue
        break
    raise GateFailure(
        f"scp failed ({' '.join(shlex.quote(c) for c in cmd)}): rc={last_rc}, stderr={last_stderr}"
    )


def _run_cli(
    cmd: list[str], *, check_zero: bool = True
) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if check_zero and proc.returncode != 0:
        raise GateFailure(
            f"CLI failed ({' '.join(shlex.quote(c) for c in cmd)}): "
            f"rc={proc.returncode}\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
        )
    return proc


def _extract_marked_segment(text: str, begin_tag: str, end_tag: str) -> str:
    lines = text.replace("\r\n", "\n").replace("\r", "\n").splitlines()
    start: int | None = None
    end: int | None = None
    for idx, line in enumerate(lines):
        s = line.strip()
        if start is None and s == begin_tag:
            start = idx + 1
        elif start is not None and s == end_tag:
            end = idx
            break
    if start is None or end is None or end <= start:
        raise GateFailure(
            f"Missing segment {begin_tag!r}..{end_tag!r} in output:\n{text}"
        )
    return "\n".join(lines[start:end])


def _parse_refno_from_attlist(attlist_text: str) -> str:
    # Matches either `Q REF` output (`=2013286708/1899`) or `REF =2013286708/1899`
    m = re.search(r"=\s*(\d+/\d+)", attlist_text)
    if not m:
        raise GateFailure(f"Could not find RefNo (`=word0/word1`) in ATTLIST:\n{attlist_text[:500]}")
    return m.group(1)


def _attr_map_from_complete(complete_json: dict[str, Any]) -> dict[str, dict[str, Any]]:
    out: dict[str, dict[str, Any]] = {}
    for row in complete_json.get("attributes", []):
        out[str(row["name"]).upper()] = row
        binary_name = row.get("binary_name")
        if binary_name:
            out[str(binary_name).upper()] = row
    return out


def _assert_close(actual: Any, expected: float, label: str, tol: float = 1e-3) -> None:
    if not isinstance(actual, (int, float)):
        raise GateFailure(f"{label}: expected numeric value ~{expected}, got {actual!r}")
    if abs(float(actual) - expected) > tol:
        raise GateFailure(f"{label}: expected {expected} (+/-{tol}), got {actual!r}")


def _assert_vec_close(
    actual: Any, expected: list[float], label: str, tol: float = 1e-3
) -> None:
    if not isinstance(actual, list) or len(actual) != len(expected):
        raise GateFailure(f"{label}: expected vector {expected}, got {actual!r}")
    for i, (a, e) in enumerate(zip(actual, expected)):
        _assert_close(a, e, f"{label}[{i}]", tol=tol)


def _assert_complete_clean(
    complete_json: dict[str, Any], label: str
) -> dict[str, dict[str, Any]]:
    comp = complete_json.get("comparison_counts", {})
    disagree = int(comp.get("disagree", 0))
    if disagree != 0:
        bad = [
            row
            for row in complete_json.get("attributes", [])
            if row.get("comparison") == "disagree"
        ]
        raise GateFailure(
            f"{label}: extract-complete reported {disagree} disagree attribute(s):\n"
            + json.dumps(bad, indent=2, ensure_ascii=False)
        )
    return _attr_map_from_complete(complete_json)


def _latest_real_session(db_path: Path) -> dict[str, Any]:
    proc = _run_cli(
        [str(E3D_DESCRIPTOR_BIN), "sessions", "--db", str(db_path)]
    )
    data = json.loads(proc.stdout)
    for ses in data.get("sessions", []):
        tail = ses.get("tail") or {}
        if tail.get("reason") != 15:
            return ses
    raise GateFailure(f"No real (reason != 15) session found in {db_path}")


@dataclass
class RemoteSandbox:
    run_id: str
    ssh_host: str = SSH_HOST
    keep_sandbox: bool = False
    created: bool = False

    @property
    def run_root_win(self) -> str:
        return rf"{SANDBOX_ROOT_WIN}\{self.run_id}"

    @property
    def projects_dir_win(self) -> str:
        return self.run_root_win

    @property
    def project_dir_win(self) -> str:
        return rf"{self.run_root_win}\{APS_SPEC.project_name}"

    @property
    def target_db_win(self) -> str:
        return rf"{self.project_dir_win}\aps000\{TARGET_DB_NAME}"

    @property
    def orig_target_db_win(self) -> str:
        return rf"{self.run_root_win}\{TARGET_DB_NAME}.orig"

    @property
    def baseline_json_win(self) -> str:
        return rf"{self.run_root_win}\baseline.json"

    @property
    def spec(self) -> ProjectSpec:
        return ProjectSpec(
            key=f"APS_SANDBOX_{self.run_id}",
            projects_dir=self.projects_dir_win,
            project_code=APS_SPEC.project_code,
            project_name=APS_SPEC.project_name,
            share_name=APS_SPEC.share_name,
            default_mdb=APS_SPEC.default_mdb,
            default_login=APS_SPEC.default_login,
            note="Ephemeral remote zero-pollution sandbox",
        )

    async def create(self) -> dict[str, Any]:
        script = f"""
$ErrorActionPreference = 'Stop'
$origRoot = {_ps_single_quote(APS_ORIG_ROOT_WIN)}
$runRoot = {_ps_single_quote(self.run_root_win)}
$sbProj = {_ps_single_quote(self.project_dir_win)}
$origBackup = {_ps_single_quote(self.orig_target_db_win)}
$baselinePath = {_ps_single_quote(self.baseline_json_win)}
$targetDb = {_ps_single_quote(TARGET_DB_NAME)}

New-Item -ItemType Directory -Path $runRoot -Force | Out-Null
New-Item -ItemType Directory -Path $sbProj -Force | Out-Null

# Capture cryptographic baseline of evars + all aps000 files + subdirectory counts before touching anything.
$files = New-Object System.Collections.Generic.List[object]
$evarsOrig = Join-Path $origRoot 'evarsAvevaPlantSample.bat'
$evarsInfo = Get-Item -LiteralPath $evarsOrig
$evarsHash = (Get-FileHash -LiteralPath $evarsOrig -Algorithm SHA256).Hash
$files.Add(@{{
    rel = 'evarsAvevaPlantSample.bat'
    length = $evarsInfo.Length
    ticks = $evarsInfo.LastWriteTimeUtc.Ticks
    sha256 = $evarsHash
}})
foreach ($f in (Get-ChildItem -LiteralPath (Join-Path $origRoot 'aps000') -File | Sort-Object Name)) {{
    $h = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash
    $files.Add(@{{
        rel = ('aps000\\' + $f.Name)
        length = $f.Length
        ticks = $f.LastWriteTimeUtc.Ticks
        sha256 = $h
    }})
}}
$dirs = @()
foreach ($d in (Get-ChildItem -LiteralPath $origRoot -Directory | Sort-Object Name)) {{
    $all = Get-ChildItem -LiteralPath $d.FullName -Recurse -File
    $sumLen = ($all | Measure-Object -Property Length -Sum).Sum
    if ($null -eq $sumLen) {{ $sumLen = 0 }}
    $dirs += @{{ name = $d.Name; count = $all.Count; bytes = [int64]$sumLen }}
}}
$baseline = @{{ files = $files; dirs = $dirs }}
$baseline | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $baselinePath -Encoding UTF8

# 100% physical isolated copy (no HardLink or Junction sharing with the original directory).
& robocopy $origRoot $sbProj /E /MT:16 /NFL /NDL /NJH /NJS /NP | Out-Null
$rc = $LASTEXITCODE
$global:LASTEXITCODE = 0
if ($rc -ge 8) {{
    throw "robocopy failed with exit code $rc"
}}
Copy-Item -LiteralPath (Join-Path $origRoot "aps000\\$targetDb") -Destination $origBackup -Force
Write-Output (@{{ baseline_files = $files.Count; baseline_dirs = $dirs.Count; target = $targetDb; robocopy_rc = $rc }} | ConvertTo-Json -Compress)
"""
        self.created = True
        out = await _run_ps_with_retry(script, ssh_host=self.ssh_host, timeout_secs=240)
        for line in reversed(out.strip().splitlines()):
            if line.strip().startswith("{"):
                return json.loads(line.strip())
        return {"raw": out.strip()}

    async def reset_target_db(self) -> None:
        script = f"""
$ErrorActionPreference = 'Stop'
Copy-Item -LiteralPath {_ps_single_quote(self.orig_target_db_win)} -Destination {_ps_single_quote(self.target_db_win)} -Force
"""
        await _run_ps_with_retry(script, ssh_host=self.ssh_host, timeout_secs=60)

    def upload_target_db(self, local_path: Path) -> None:
        _scp_transfer(str(local_path), f"{self.ssh_host}:{_win_to_scp_path(self.target_db_win)}")

    def download_target_db(self, local_path: Path) -> None:
        _scp_transfer(f"{self.ssh_host}:{_win_to_scp_path(self.target_db_win)}", str(local_path))

    async def cleanup_and_verify_zero_pollution(self) -> dict[str, Any]:
        if not self.created:
            return {"skipped": True, "reason": "sandbox not created"}
        script = f"""
$ErrorActionPreference = 'Stop'
$origRoot = {_ps_single_quote(APS_ORIG_ROOT_WIN)}
$runRoot = {_ps_single_quote(self.run_root_win)}
$sbProj = {_ps_single_quote(self.project_dir_win)}
$baselinePath = {_ps_single_quote(self.baseline_json_win)}
$keepSandbox = {'$true' if self.keep_sandbox else '$false'}

if (Test-Path -LiteralPath $baselinePath) {{
    $baseline = Get-Content -LiteralPath $baselinePath -Raw -Encoding UTF8 | ConvertFrom-Json
}} else {{
    $baseline = $null
}}

if (-not $keepSandbox) {{
    if (Test-Path -LiteralPath $sbProj) {{
        $reparseDirs = Get-ChildItem -LiteralPath $sbProj -Recurse -Force -ErrorAction SilentlyContinue | Where-Object {{
            $_.PSIsContainer -and (($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)
        }} | Sort-Object {{ $_.FullName.Length }} -Descending
        foreach ($rp in $reparseDirs) {{
            [System.IO.Directory]::Delete($rp.FullName)
        }}
        $leftover = Get-ChildItem -LiteralPath $runRoot -Recurse -Force -ErrorAction SilentlyContinue | Where-Object {{
            $_.PSIsContainer -and (($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)
        }}
        if ($leftover) {{
            throw "Refusing Remove-Item because ReparsePoints still exist under $runRoot"
        }}
    }}
    if (Test-Path -LiteralPath $runRoot) {{
        Remove-Item -LiteralPath $runRoot -Recurse -Force
    }}
}}

if ($null -eq $baseline) {{
    Write-Output (@{{ verified_files = 0; verified_subdirs = 0; sandbox_removed = (-not $keepSandbox); mismatches = 0; note = 'baseline missing after aborted create' }} | ConvertTo-Json -Compress)
    exit 0
}}

# Verify every baseline file SHA-256 and subdir count/byte total in original APS root is untouched.
$mismatch = New-Object System.Collections.Generic.List[string]
foreach ($item in $baseline.files) {{
    $full = Join-Path $origRoot $item.rel
    if (-not (Test-Path -LiteralPath $full)) {{
        $mismatch.Add("MISSING: $($item.rel)")
        continue
    }}
    $info = Get-Item -LiteralPath $full
    if ($info.Length -ne $item.length) {{
        $mismatch.Add("LENGTH: $($item.rel) expected=$($item.length) got=$($info.Length)")
        continue
    }}
    $hash = (Get-FileHash -LiteralPath $full -Algorithm SHA256).Hash
    if ($hash -ne $item.sha256) {{
        $mismatch.Add("SHA256: $($item.rel) expected=$($item.sha256) got=$hash")
    }}
}}
$curAps000 = Get-ChildItem -LiteralPath (Join-Path $origRoot 'aps000') -File
$expectedAps000Count = ($baseline.files | Where-Object {{ $_.rel -like 'aps000\\*' }}).Count
if ($curAps000.Count -ne $expectedAps000Count) {{
    $mismatch.Add("FILECOUNT aps000 expected=$expectedAps000Count got=$($curAps000.Count)")
}}
foreach ($d in $baseline.dirs) {{
    $curDir = Join-Path $origRoot $d.name
    $all = Get-ChildItem -LiteralPath $curDir -Recurse -File
    $sumLen = ($all | Measure-Object -Property Length -Sum).Sum
    if ($null -eq $sumLen) {{ $sumLen = 0 }}
    if ($all.Count -ne $d.count -or [int64]$sumLen -ne [int64]$d.bytes) {{
        $mismatch.Add("SUBDIR $($d.name): expected count=$($d.count),bytes=$($d.bytes) got count=$($all.Count),bytes=$sumLen")
    }}
}}
if ($mismatch.Count -gt 0) {{
    throw ("ORIGINAL APS DIRECTORY CHANGED:`n" + ($mismatch -join "`n"))
}}
Write-Output (@{{
    verified_files = $baseline.files.Count
    verified_subdirs = $baseline.dirs.Count
    sandbox_removed = (-not $keepSandbox)
    mismatches = 0
}} | ConvertTo-Json -Compress)
"""
        out = await _run_ps_with_retry(script, ssh_host=self.ssh_host, timeout_secs=180)
        for line in reversed(out.strip().splitlines()):
            if line.strip().startswith("{"):
                return json.loads(line.strip())
        return {"raw": out.strip()}


async def run_gate_a(work_dir: Path, ssh_host: str) -> dict[str, Any]:
    print("\n=== [Gate A] Read-only APS ATTLIST vs e3d-descriptor extract-complete ===")
    gate_dir = work_dir / "gate_a"
    gate_dir.mkdir(parents=True, exist_ok=True)
    downloaded: dict[str, Path] = {}
    results: list[dict[str, Any]] = []

    for db_name, refno, expected_noun in GATE_A_TARGETS:
        local_db = gate_dir / db_name
        if db_name not in downloaded:
            print(f"  -> scp {db_name} from remote APS")
            _scp_transfer(
                f"{ssh_host}:{_win_to_scp_path(APS_ORIG_ROOT_WIN)}/aps000/{db_name}",
                str(local_db),
            )
            downloaded[db_name] = local_db

        print(f"  -> remote APS ATTLIST for ={refno} ({expected_noun})")
        tty_res = await _run_tty_with_retry(
            commands=build_attlist_commands(f"={refno}"),
            project=APS_SPEC,
            mdb="/ALL",
            login="SYSTEM/XXXXXX",
            timeout_secs=90,
            ssh_host=ssh_host,
        )
        tty_log = gate_dir / f"attlist_{refno.replace('/', '_')}.log"
        tty_log.write_text(tty_res["output"], encoding="utf-8")

        proc = _run_cli(
            [
                str(E3D_DESCRIPTOR_BIN),
                "extract-complete",
                "--db",
                str(local_db),
                "--schema",
                str(SCHEMA_E3D31),
                "--refno",
                refno,
                "--tty-log",
                str(tty_log),
            ]
        )
        complete = json.loads(proc.stdout)
        if complete.get("noun_name") != expected_noun:
            raise GateFailure(
                f"Gate A ={refno}: expected noun {expected_noun}, got {complete.get('noun_name')}"
            )
        attrs = _assert_complete_clean(complete, f"Gate A {db_name} ={refno}")
        comp = complete.get("comparison_counts", {})
        print(
            f"     PASS {db_name} ={refno} ({expected_noun}): "
            f"tty_rows={complete.get('tty_row_count')}, comparisons={comp}"
        )
        results.append(
            {
                "db": db_name,
                "refno": refno,
                "noun": expected_noun,
                "tty_row_count": complete.get("tty_row_count"),
                "comparison_counts": comp,
                "pos": attrs.get("POS", {}).get("binary_value"),
            }
        )
    return {"passed": True, "targets": results}


async def run_gate_b(
    sandbox: RemoteSandbox, work_dir: Path, orig_local_db: Path
) -> dict[str, Any]:
    print("\n=== [Gate B] Two-way Write Interop: e3d-io <-> E3D 3.1 Sandbox SAVEWORK ===")
    gate_dir = work_dir / "gate_b"
    gate_dir.mkdir(parents=True, exist_ok=True)

    written_db = gate_dir / "aps250164_written.db"
    shutil.copy2(orig_local_db, written_db)

    ops_b = {
        "comment": "Gate B: insert EQUI + BOX, update DESC, rename EQUI",
        "ops": [
            {
                "op": "insert",
                "id": "eq",
                "owner": "/ZONE-EQUIPMENT-AREA01",
                "noun": "EQUI",
                "name": "/E3DIO-REMOTE-EQ",
                "attrs": {"DESC": "FROM-E3DIO"},
            },
            {
                "op": "insert",
                "id": "box",
                "owner": "@eq",
                "noun": "BOX",
                "name": "/E3DIO-REMOTE-BOX",
                "attrs": {
                    "POS": "100 200 300",
                    "XLEN": "500",
                    "YLEN": "400",
                    "ZLEN": "300",
                },
                "aabb": [-150.0, 0.0, 150.0, 350.0, 400.0, 450.0],
            },
            {
                "op": "set",
                "refno": "@eq",
                "attrs": {"DESC": "UPDATED-BY-E3DIO"},
            },
            {
                "op": "rename",
                "refno": "@eq",
                "name": "/E3DIO-REMOTE-EQ2",
            },
        ],
    }
    ops_path = gate_dir / "ops_b.json"
    ops_path.write_text(json.dumps(ops_b, indent=2), encoding="utf-8")
    report_path = gate_dir / "write_report_b.json"

    print("  -> applying local e3d-write ops (insert EQUI+BOX, set DESC, rename EQUI)")
    _run_cli(
        [
            str(E3D_WRITE_BIN),
            "apply",
            "--db",
            str(written_db),
            "--ops",
            str(ops_path),
            "--schema",
            str(SCHEMA_E3D31),
            "--user",
            "SYSTEM",
            "--comment",
            "E3D-IO GATE-B",
            "--report",
            str(report_path),
        ]
    )

    print("  -> uploading written aps250164_0001 to remote sandbox")
    sandbox.upload_target_db(written_db)

    # Phase 2 inside remote E3D 3.1 sandbox:
    # 1. Verify local writes via ATTLIST + Q queries
    # 2. Modify BOX (XLEN 850), EQUI (DESC 'E3D31-SAVED') and create CYLI /E3D31-CREATED-CYLI
    # 3. SAVEWORK + re-export ATTLIST of EQUI, BOX & CYLI
    macro_lines = [
        "$P GATE-B-STEP1-BEGIN",
        "/E3DIO-REMOTE-EQ2",
        "$P EQ_TYPE_CHECK",
        "Q TYPE",
        "Q DESC",
        "Q OWNER",
        "$P GATE-B-BOX-BEFORE-BEGIN",
        build_attlist_commands("/E3DIO-REMOTE-BOX").strip(),
        "$P GATE-B-BOX-BEFORE-END",
        "$P GATE-B-MODIFY-BEGIN",
        "/E3DIO-REMOTE-BOX",
        "XLEN 850",
        "/E3DIO-REMOTE-EQ2",
        "DESC 'E3D31-SAVED'",
        "NEW CYLI /E3D31-CREATED-CYLI",
        "DIAM 300",
        "HEIG 400",
        "SAVEWORK",
        "$P GATE-B-SAVEWORK-DONE",
        "Q SESSION",
        "$P GATE-B-EQUI-AFTER-BEGIN",
        build_attlist_commands("/E3DIO-REMOTE-EQ2").strip(),
        "$P GATE-B-EQUI-AFTER-END",
        "$P GATE-B-BOX-AFTER-BEGIN",
        build_attlist_commands("/E3DIO-REMOTE-BOX").strip(),
        "$P GATE-B-BOX-AFTER-END",
        "$P GATE-B-CYLI-AFTER-BEGIN",
        build_attlist_commands("/E3D31-CREATED-CYLI").strip(),
        "$P GATE-B-CYLI-AFTER-END",
        "$P GATE-B-ALL-DONE",
    ]
    print("  -> running remote E3D 3.1 sandbox verification + SAVEWORK macro")
    tty_res = await _run_tty_with_retry(
        commands="\n".join(macro_lines) + "\n",
        project=sandbox.spec,
        mdb="/ALL",
        login="SYSTEM/XXXXXX",
        timeout_secs=120,
        ssh_host=sandbox.ssh_host,
    )
    out = tty_res["output"]
    (gate_dir / "sandbox_gate_b.log").write_text(out, encoding="utf-8")
    if "GATE-B-ALL-DONE" not in out or "MCP-ERROR:" in out:
        raise GateFailure(f"Gate B remote E3D macro hit an error:\n{out}")

    # Verify E3D read back e3d-io's EQUI write cleanly
    step1_seg = _extract_marked_segment(out, "GATE-B-STEP1-BEGIN", "GATE-B-BOX-BEFORE-BEGIN")
    if "UPDATED-BY-E3DIO" not in step1_seg or "/ZONE-EQUIPMENT-AREA01" not in step1_seg:
        raise GateFailure(f"Remote E3D did not read back expected EQUI attributes:\n{step1_seg}")

    box_before_seg = _extract_marked_segment(
        out, "GATE-B-BOX-BEFORE-BEGIN", "GATE-B-BOX-BEFORE-END"
    )
    box_before_log = gate_dir / "box_before.log"
    box_before_log.write_text(box_before_seg, encoding="utf-8")
    box_ref = _parse_refno_from_attlist(box_before_seg)
    pre_cmp = json.loads(
        _run_cli(
            [
                str(E3D_DESCRIPTOR_BIN),
                "extract-complete",
                "--db",
                str(written_db),
                "--schema",
                str(SCHEMA_E3D31),
                "--refno",
                box_ref,
                "--tty-log",
                str(box_before_log),
            ]
        ).stdout
    )
    pre_attrs = _assert_complete_clean(pre_cmp, "Gate B BOX before E3D edit")
    _assert_close(pre_attrs["XLEN"]["binary_value"], 500.0, "Gate B pre BOX.XLEN")
    _assert_close(pre_attrs["YLEN"]["binary_value"], 400.0, "Gate B pre BOX.YLEN")
    _assert_close(pre_attrs["ZLEN"]["binary_value"], 300.0, "Gate B pre BOX.ZLEN")
    _assert_vec_close(pre_attrs["POS"]["binary_value"], [100.0, 200.0, 300.0], "Gate B pre BOX.POS")

    # Download E3D 3.1 SAVEWORK-appended DB and validate everything locally
    returned_db = gate_dir / "aps250164_returned.db"
    print("  -> downloading SAVEWORKed aps250164_0001 back to local")
    sandbox.download_target_db(returned_db)

    sessions_before = json.loads(
        _run_cli([str(E3D_DESCRIPTOR_BIN), "sessions", "--db", str(orig_local_db)]).stdout
    )
    sessions_written = json.loads(
        _run_cli([str(E3D_DESCRIPTOR_BIN), "sessions", "--db", str(written_db)]).stdout
    )
    sessions_after = json.loads(
        _run_cli([str(E3D_DESCRIPTOR_BIN), "sessions", "--db", str(returned_db)]).stdout
    )
    if (sessions_after.get("newest") or 0) <= (sessions_written.get("newest") or 0):
        raise GateFailure(
            f"Expected E3D SAVEWORK to advance newest session beyond {sessions_written.get('newest')}, "
            f"got {sessions_after.get('newest')}"
        )

    print("  -> running spamap-check --rules confirmed on returned DB")
    spamap = json.loads(
        _run_cli(
            [
                str(E3D_DESCRIPTOR_BIN),
                "spamap-check",
                "--rules",
                "confirmed",
                "--schema",
                str(SCHEMA_E3D31),
                "--input",
                str(returned_db),
            ]
        ).stdout
    )
    db_rep = spamap["databases"][0]
    unreadable = db_rep.get("unreadable_records", [])
    if unreadable:
        raise GateFailure(f"Gate B spamap-check found unreadable_records: {unreadable}")
    for metric in ("entries_k", "built_in_aabb", "key0"):
        m = db_rep[metric]
        if m["agree"] != m["total"]:
            raise GateFailure(
                f"Gate B spamap-check {metric} mismatch: agree={m['agree']} total={m['total']} first={m.get('first')}"
            )

    # Verify E3D SAVEWORKed EQUI + BOX + CYLI via extract-complete
    equi_after_seg = _extract_marked_segment(out, "GATE-B-EQUI-AFTER-BEGIN", "GATE-B-EQUI-AFTER-END")
    box_after_seg = _extract_marked_segment(out, "GATE-B-BOX-AFTER-BEGIN", "GATE-B-BOX-AFTER-END")
    cyli_after_seg = _extract_marked_segment(out, "GATE-B-CYLI-AFTER-BEGIN", "GATE-B-CYLI-AFTER-END")
    equi_after_log = gate_dir / "equi_after.log"
    box_after_log = gate_dir / "box_after.log"
    cyli_after_log = gate_dir / "cyli_after.log"
    equi_after_log.write_text(equi_after_seg, encoding="utf-8")
    box_after_log.write_text(box_after_seg, encoding="utf-8")
    cyli_after_log.write_text(cyli_after_seg, encoding="utf-8")
    equi_ref = _parse_refno_from_attlist(equi_after_seg)
    cyli_ref = _parse_refno_from_attlist(cyli_after_seg)

    equi_post = json.loads(
        _run_cli(
            [
                str(E3D_DESCRIPTOR_BIN),
                "extract-complete",
                "--db",
                str(returned_db),
                "--schema",
                str(SCHEMA_E3D31),
                "--refno",
                equi_ref,
                "--tty-log",
                str(equi_after_log),
            ]
        ).stdout
    )
    equi_post_attrs = _assert_complete_clean(equi_post, "Gate B EQUI after E3D SAVEWORK")
    if equi_post_attrs["NAME"]["binary_value"] != "/E3DIO-REMOTE-EQ2":
        raise GateFailure(
            f"Gate B post EQUI.NAME mismatch: {equi_post_attrs['NAME']['binary_value']!r}"
        )
    if equi_post_attrs["DESC"]["binary_value"] != "E3D31-SAVED":
        raise GateFailure(
            f"Gate B post EQUI.DESC mismatch: {equi_post_attrs['DESC']['binary_value']!r}"
        )

    box_post = json.loads(
        _run_cli(
            [
                str(E3D_DESCRIPTOR_BIN),
                "extract-complete",
                "--db",
                str(returned_db),
                "--schema",
                str(SCHEMA_E3D31),
                "--refno",
                box_ref,
                "--tty-log",
                str(box_after_log),
            ]
        ).stdout
    )
    box_post_attrs = _assert_complete_clean(box_post, "Gate B BOX after E3D SAVEWORK")
    _assert_close(box_post_attrs["XLEN"]["binary_value"], 850.0, "Gate B post BOX.XLEN")

    cyli_post = json.loads(
        _run_cli(
            [
                str(E3D_DESCRIPTOR_BIN),
                "extract-complete",
                "--db",
                str(returned_db),
                "--schema",
                str(SCHEMA_E3D31),
                "--refno",
                cyli_ref,
                "--tty-log",
                str(cyli_after_log),
            ]
        ).stdout
    )
    cyli_post_attrs = _assert_complete_clean(cyli_post, "Gate B CYLI after E3D SAVEWORK")
    if cyli_post_attrs["NAME"]["binary_value"] != "/E3D31-CREATED-CYLI":
        raise GateFailure(
            f"Gate B CYLI.NAME mismatch: {cyli_post_attrs['NAME']['binary_value']!r}"
        )
    _assert_close(cyli_post_attrs["DIAM"]["binary_value"], 300.0, "Gate B CYLI.DIAM")
    _assert_close(cyli_post_attrs["HEIG"]["binary_value"], 400.0, "Gate B CYLI.HEIG")

    print(
        f"     PASS Gate B: sessions {sessions_before['newest']} -> {sessions_written['newest']} -> {sessions_after['newest']}, "
        f"unreadable=0, authored={db_rep['authored_elements']}, "
        f"entries_k={db_rep['entries_k']['agree']}/{db_rep['entries_k']['total']}, "
        f"built_in_aabb={db_rep['built_in_aabb']['agree']}/{db_rep['built_in_aabb']['total']}"
    )
    return {
        "passed": True,
        "sessions": [sessions_before["newest"], sessions_written["newest"], sessions_after["newest"]],
        "authored_elements": db_rep["authored_elements"],
        "entries_k": [db_rep["entries_k"]["agree"], db_rep["entries_k"]["total"]],
        "built_in_aabb": [db_rep["built_in_aabb"]["agree"], db_rep["built_in_aabb"]["total"]],
        "box_ref": box_ref,
        "cyli_ref": cyli_ref,
    }


async def run_gate_c(
    sandbox: RemoteSandbox, work_dir: Path, orig_local_db: Path
) -> dict[str, Any]:
    print("\n=== [Gate C] Commit Parity: E3D 3.1 SAVEWORK vs e3d-write apply session-diff ===")
    gate_dir = work_dir / "gate_c"
    gate_dir.mkdir(parents=True, exist_ok=True)

    print("  -> resetting remote sandbox aps250164_0001 to byte-identical baseline")
    await sandbox.reset_target_db()

    macro = "\n".join(
        [
            "$P PARITY-E3D-BEGIN",
            "/ZONE-EQUIPMENT-AREA01",
            "NEW EQUI /E3DIO-PARITY",
            "SAVEWORK",
            "$P PARITY-E3D-SAVED",
            "Q SESSION",
            "$P PARITY-E3D-END",
        ]
    ) + "\n"
    print("  -> running remote E3D 3.1 parity macro (NEW EQUI /E3DIO-PARITY + SAVEWORK)")
    tty_res = await _run_tty_with_retry(
        commands=macro,
        project=sandbox.spec,
        mdb="/ALL",
        login="SYSTEM/XXXXXX",
        timeout_secs=120,
        ssh_host=sandbox.ssh_host,
    )
    out = tty_res["output"]
    (gate_dir / "sandbox_gate_c.log").write_text(out, encoding="utf-8")
    if "PARITY-E3D-SAVED" not in out or "MCP-ERROR:" in out:
        raise GateFailure(f"Gate C remote E3D macro failed:\n{out}")

    e3d_db = gate_dir / "aps250164_e3d_saved.db"
    sandbox.download_target_db(e3d_db)
    e3d_ses = _latest_real_session(e3d_db)
    e3d_sesno = int(e3d_ses["sesno"])
    e3d_user = str(e3d_ses.get("user") or "SYSTEM")
    e3d_comment = str(e3d_ses.get("comment") or "")

    local_db = gate_dir / "aps250164_e3dio_saved.db"
    shutil.copy2(orig_local_db, local_db)
    ops_c = {
        "comment": "Gate C parity: same EQUI /E3DIO-PARITY under /ZONE-EQUIPMENT-AREA01",
        "ops": [
            {
                "op": "insert",
                "owner": "/ZONE-EQUIPMENT-AREA01",
                "noun": "EQUI",
                "name": "/E3DIO-PARITY",
            }
        ],
    }
    ops_c_path = gate_dir / "ops_c.json"
    ops_c_path.write_text(json.dumps(ops_c, indent=2), encoding="utf-8")

    write_cmd = [
        str(E3D_WRITE_BIN),
        "apply",
        "--db",
        str(local_db),
        "--ops",
        str(ops_c_path),
        "--schema",
        str(SCHEMA_E3D31),
        "--user",
        e3d_user,
    ]
    if e3d_comment:
        write_cmd.extend(["--comment", e3d_comment])
    _run_cli(write_cmd)

    e3dio_ses = _latest_real_session(local_db)
    e3dio_sesno = int(e3dio_ses["sesno"])

    diff_cmd = [
        str(E3D_DESCRIPTOR_BIN),
        "session-diff",
        "--input-a",
        str(e3d_db),
        "--session-a",
        str(e3d_sesno),
        "--input-b",
        str(local_db),
        "--session-b",
        str(e3dio_sesno),
        "--page0",
        "--exempt-file",
        str(EXEMPT_TSV),
    ]
    diff_proc = _run_cli(diff_cmd, check_zero=False)
    (gate_dir / "session_diff.json").write_text(diff_proc.stdout, encoding="utf-8")
    if diff_proc.returncode != 0:
        raise GateFailure(
            f"Gate C session-diff found unexempted differences (rc={diff_proc.returncode}):\n"
            f"{diff_proc.stdout}\n{diff_proc.stderr}"
        )

    diff_json = json.loads(diff_proc.stdout)
    ses_diffs = len(diff_json.get("session_page", {}).get("diffs", []))
    page0_diffs = len(diff_json.get("page0", {}).get("diffs", []))
    print(
        f"     PASS Gate C: E3D session={e3d_sesno} vs e3d-io session={e3dio_sesno}, "
        f"exempted_session_diffs={ses_diffs}, exempted_page0_diffs={page0_diffs}, unexempted=0"
    )
    return {
        "passed": True,
        "e3d_sesno": e3d_sesno,
        "e3dio_sesno": e3dio_sesno,
        "user": e3d_user,
        "exempted_session_diffs": ses_diffs,
        "exempted_page0_diffs": page0_diffs,
    }


async def async_main(args: argparse.Namespace) -> int:
    for bin_path in (E3D_DESCRIPTOR_BIN, E3D_WRITE_BIN):
        if not bin_path.exists():
            raise GateFailure(f"Missing CLI binary {bin_path}; run cargo build --bins first")

    run_id = args.run_id or f"gate-{time.strftime('%Y%m%d-%H%M%S')}-{uuid.uuid4().hex[:6]}"
    gates = {"a", "b", "c"} if args.all or args.gate == "all" else {args.gate}

    temp_ctx: tempfile.TemporaryDirectory[str] | None = None
    if args.work_dir:
        work_dir = Path(args.work_dir).resolve()
        work_dir.mkdir(parents=True, exist_ok=True)
    else:
        temp_ctx = tempfile.TemporaryDirectory(prefix="e3d_remote_gate_")
        work_dir = Path(temp_ctx.name)

    report: dict[str, Any] = {"run_id": run_id, "work_dir": str(work_dir), "gates": {}}
    sandbox = RemoteSandbox(run_id=run_id, ssh_host=args.ssh_host, keep_sandbox=args.keep_sandbox)

    primary_exc: BaseException | None = None
    try:
        if "a" in gates:
            report["gates"]["a"] = await run_gate_a(work_dir, args.ssh_host)

        if "b" in gates or "c" in gates:
            print(f"\n=== [Sandbox] Provisioning C:\\e3d-tty\\scratch-write\\{run_id} ===")
            sb_info = await sandbox.create()
            print("  -> sandbox ready:", json.dumps(sb_info))
            report["sandbox_create"] = sb_info

            orig_local_db = work_dir / f"{TARGET_DB_NAME}.orig"
            _scp_transfer(
                f"{args.ssh_host}:{_win_to_scp_path(sandbox.orig_target_db_win)}",
                str(orig_local_db),
            )

            if "b" in gates:
                report["gates"]["b"] = await run_gate_b(sandbox, work_dir, orig_local_db)
            if "c" in gates:
                report["gates"]["c"] = await run_gate_c(sandbox, work_dir, orig_local_db)
    except BaseException as exc:
        primary_exc = exc
        print(f"\n[PRIMARY ERROR] {type(exc).__name__}: {exc}", file=sys.stderr, flush=True)
        raise
    finally:
        if sandbox.created:
            print("\n=== [Cleanup] Removing sandbox safely & verifying original APS SHA-256 ===", flush=True)
            try:
                cleanup_info = await sandbox.cleanup_and_verify_zero_pollution()
                report["cleanup_verify"] = cleanup_info
                print("  -> cleanup verified:", json.dumps(cleanup_info), flush=True)
            except Exception as cleanup_exc:
                print(f"[CLEANUP ERROR] {cleanup_exc}", file=sys.stderr, flush=True)
                if primary_exc is None:
                    raise
        if temp_ctx is not None and not args.keep_work_dir:
            temp_ctx.cleanup()

    print("\n=== SUMMARY ===")
    print(json.dumps(report, indent=2, ensure_ascii=False))
    return 0


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--gate",
        choices=("a", "b", "c", "all"),
        default="all",
        help="Which gate to run (default: all)",
    )
    parser.add_argument("--all", action="store_true", help="Alias for --gate all")
    parser.add_argument("--run-id", default=None, help="Explicit sandbox run ID")
    parser.add_argument("--ssh-host", default=SSH_HOST, help="SSH host alias")
    parser.add_argument("--work-dir", default=None, help="Optional local work directory")
    parser.add_argument(
        "--keep-sandbox",
        action="store_true",
        help="Keep remote scratch sandbox for debugging",
    )
    parser.add_argument(
        "--keep-work-dir",
        action="store_true",
        help="Keep temporary local work directory",
    )
    return parser.parse_args()


def main() -> int:
    try:
        return asyncio.run(async_main(parse_args()))
    except GateFailure as exc:
        print(f"\n[FAIL] {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
