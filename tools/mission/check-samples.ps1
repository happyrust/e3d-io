<#
.SYNOPSIS
  Check the sample databases against the SHA-256 freeze beside this script
  (sample-freeze.json).

.DESCRIPTION
  The samples under D:\AVEVA\Projects are live: E3D saves onto them, and a
  shadow root that shares hard links with the live files writes through to
  every link at once. Every regression, gate or golden recording is only
  comparable while the bytes it reads are the bytes the freeze recorded, so
  this script is run before each of them.

  The freeze lists three roots under D:\work\plant-code\e3d-io-samples: the
  database directories of the frozen copies of the two sample projects
  (AvevaMarineSample\ams000, TEST\TES000) and the pinned write fixtures
  (phase3). No gate writes there: a gate copies a project out to its own
  scratch directory first.

  For every file the freeze lists it compares length and SHA-256. It also
  walks the three roots: a file the freeze does not list under a live project
  root is drift (E3D saved a new database), while one added to the pinned
  snapshot directory is only a notice, because pinning another sample there
  is an addition.

  Exit codes:
    0  every listed file is present with its recorded hash, no unlisted file
       under a live root
    1  drift: at least one file is missing, resized, rewritten or unlisted
    2  the manifest cannot be read, or it is internally inconsistent

  -RootMap redirects a frozen root at another copy, so the guard can be
  proved to fail: map a throw-away copy, change one byte in it, and expect
  exit 1 with that file listed.

.EXAMPLE
  pwsh -NoProfile -File tools/mission/check-samples.ps1

.EXAMPLE
  # Prove the guard on a copy rather than on the live samples.
  pwsh -NoProfile -File tools/mission/check-samples.ps1 `
    -RootMap 'D:\work\plant-code\e3d-io-samples\phase3=D:\e3dio-tmp\drift-check\phase3'

.NOTES
  The freeze is recorded by tools/mission/record-samples.ps1, never by this
  script. When a sample is deliberately re-pinned (tools/golden/snapshot.ps1),
  the manifest has to be re-recorded as well, or the guard will keep reporting
  the re-pin as drift.
#>
[CmdletBinding()]
param(
    # The recorded hashes. Defaults to sample-freeze.json beside this script.
    [string]$Manifest,

    # 'oldroot=newroot' pairs, repeatable: check a copy of a frozen root.
    [string[]]$RootMap = @(),

    # Length and last write time only: a fast pre-flight that cannot see a
    # same-length rewrite.
    [switch]$Quick,

    # Directories that are populated on purpose by tools/golden/snapshot.ps1.
    # A file the freeze does not list is reported there as a notice, not as
    # drift: pinning one more sample is an addition, and the listed files are
    # still hash-checked. The live project roots get no such allowance — a
    # database E3D saved for the first time is drift.
    [string[]]$PinnedRoot = @($(if ($env:E3DIO_WRITE_FIXTURES) { $env:E3DIO_WRITE_FIXTURES } else { 'D:\work\plant-code\e3d-io-samples\phase3' })),

    # How many drift lines to print before summarising the rest.
    [int]$ListLimit = 200
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if (-not $Manifest) { $Manifest = Join-Path $PSScriptRoot 'sample-freeze.json' }
if (-not (Test-Path -LiteralPath $Manifest)) {
    Write-Output "[samples] no manifest at $Manifest"
    exit 2
}

function Get-NormalizedPath([string]$Path) {
    $full = [IO.Path]::GetFullPath($Path)
    if ($full.Length -gt 3) { $full = $full.TrimEnd('\') }
    return $full
}

$maps = @(
    foreach ($pair in $RootMap) {
        $at = $pair.IndexOf('=')
        if ($at -lt 2) {
            Write-Output "[samples] -RootMap wants 'oldroot=newroot', got '$pair'"
            exit 2
        }
        [pscustomobject]@{
            Old = (Get-NormalizedPath $pair.Substring(0, $at))
            New = (Get-NormalizedPath $pair.Substring($at + 1))
        }
    }
) | Sort-Object -Property @{ Expression = { $_.Old.Length } } -Descending

# Longest prefix wins, so a mapped subdirectory is not shadowed by its parent.
function ConvertTo-MappedPath([string]$Path) {
    $normalized = Get-NormalizedPath $Path
    foreach ($map in $maps) {
        if ($normalized.Equals($map.Old, [StringComparison]::OrdinalIgnoreCase)) { return $map.New }
        if ($normalized.StartsWith($map.Old + '\', [StringComparison]::OrdinalIgnoreCase)) {
            return $map.New + $normalized.Substring($map.Old.Length)
        }
    }
    return $normalized
}

try {
    $freeze = Get-Content -LiteralPath $Manifest -Raw -Encoding UTF8 | ConvertFrom-Json
} catch {
    Write-Output "[samples] $Manifest does not parse: $($_.Exception.Message)"
    exit 2
}

# A manifest missing a field is a manifest problem, not drift: say which field
# rather than failing later on a null.
$missingFields = @()
foreach ($field in @('recorded_at', 'roots', 'count', 'errors', 'files')) {
    if ($null -eq $freeze.PSObject.Properties[$field]) { $missingFields += $field }
}
if ($missingFields.Count -gt 0) {
    Write-Output "[samples] $Manifest is missing field(s): $($missingFields -join ', ')"
    exit 2
}

$files = @($freeze.files)
$recordedErrors = @($freeze.errors)
if ($recordedErrors.Count -gt 0) {
    Write-Output "[samples] the manifest recorded $($recordedErrors.Count) error(s) while it was made:"
    $recordedErrors | Select-Object -First $ListLimit | ForEach-Object { Write-Output "  $_" }
    exit 2
}
if ($freeze.count -ne $files.Count) {
    Write-Output "[samples] manifest count $($freeze.count) does not match its $($files.Count) file entries"
    exit 2
}

$roots = @($freeze.roots)
$perRoot = @{}
foreach ($root in $roots) { $perRoot[(Get-NormalizedPath $root)] = 0 }

function Get-RootOf([string]$Path) {
    $best = $null
    foreach ($root in $roots) {
        $normalized = Get-NormalizedPath $root
        if ($Path.Equals($normalized, [StringComparison]::OrdinalIgnoreCase) -or
            $Path.StartsWith($normalized + '\', [StringComparison]::OrdinalIgnoreCase)) {
            if ($null -eq $best -or $normalized.Length -gt $best.Length) { $best = $normalized }
        }
    }
    return $best
}

$drift = [System.Collections.Generic.List[string]]::new()
$expected = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$checked = 0
$started = Get-Date

foreach ($entry in $files) {
    $where = ConvertTo-MappedPath $entry.path
    [void]$expected.Add($where)
    $root = Get-RootOf (Get-NormalizedPath $entry.path)
    if ($null -ne $root) { $perRoot[$root] = $perRoot[$root] + 1 }
    $checked++

    if (-not (Test-Path -LiteralPath $where -PathType Leaf)) {
        $drift.Add("MISSING`t$where`tthe freeze recorded $($entry.size) bytes")
        continue
    }
    # A copy is taken by reading the file, not by copying it: the guard must
    # leave every sample byte-identical, and touching one would itself be
    # drift the next run reports.
    $file = Get-Item -LiteralPath $where
    if ($file.Length -ne $entry.size) {
        $drift.Add("SIZE`t$where`texpected $($entry.size) bytes, found $($file.Length)")
        continue
    }
    if ($Quick) {
        $stamp = $file.LastWriteTime.ToString('yyyy-MM-ddTHH:mm:ss')
        $frozen = ([datetime]$entry.last_write).ToString('yyyy-MM-ddTHH:mm:ss')
        if ($stamp -ne $frozen) {
            $drift.Add("MTIME`t$where`texpected $frozen, found $stamp")
        }
        continue
    }
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $where).Hash
    if ($hash -ne $entry.sha256) {
        $drift.Add("SHA256`t$where`texpected $($entry.sha256), found $hash")
    }
}

# A database E3D saved for the first time is drift the per-file list cannot
# see, so the roots are walked as well.
$notices = [System.Collections.Generic.List[string]]::new()
$pinnedRoots = @($PinnedRoot | ForEach-Object { Get-NormalizedPath $_ })
foreach ($root in $roots) {
    $mapped = ConvertTo-MappedPath $root
    if (-not (Test-Path -LiteralPath $mapped -PathType Container)) { continue }
    $pinned = $false
    foreach ($candidate in $pinnedRoots) {
        if ((Get-NormalizedPath $root).Equals($candidate, [StringComparison]::OrdinalIgnoreCase)) { $pinned = $true }
    }
    foreach ($file in Get-ChildItem -LiteralPath $mapped -Recurse -File -Force) {
        $full = Get-NormalizedPath $file.FullName
        if ($expected.Contains($full)) { continue }
        if ($pinned) {
            $notices.Add("UNPINNED`t$full`t$($file.Length) bytes, added to a pinned snapshot directory")
        } else {
            $drift.Add("EXTRA`t$full`t$($file.Length) bytes, not in the freeze")
        }
    }
}

$elapsed = ((Get-Date) - $started).TotalSeconds
$breakdown = ($roots | ForEach-Object {
    $normalized = Get-NormalizedPath $_
    "$(Split-Path -Leaf $normalized) $($perRoot[$normalized])"
}) -join ', '

# ConvertFrom-Json turns the stamp into a date where it can; print it as it
# was recorded, not in this machine's culture.
$recordedAt = $freeze.recorded_at
if ($recordedAt -is [datetime]) { $recordedAt = $recordedAt.ToString('o') }
Write-Output "[samples] manifest $Manifest (recorded $recordedAt)"
Write-Output "[samples] expected $($files.Count) files: $breakdown"
Write-Output ("[samples] checked {0} files in {1:N1} s{2}" -f $checked, $elapsed, $(if ($Quick) { ' (quick: length and last write only)' } else { '' }))

foreach ($notice in $notices) { Write-Output "[notice] $notice" }

if ($drift.Count -eq 0) {
    $what = if ($Quick) { 'its recorded length and last write time' } else { 'its recorded SHA-256' }
    Write-Output "[samples] OK: every listed file is present with $what, and no unlisted file sits under the live roots"
    exit 0
}

Write-Output "[samples] DRIFT: $($drift.Count) difference(s) from the freeze"
$shown = [Math]::Min($drift.Count, $ListLimit)
for ($i = 0; $i -lt $shown; $i++) { Write-Output "[drift] $($drift[$i])" }
if ($drift.Count -gt $shown) {
    Write-Output "[drift] ... and $($drift.Count - $shown) more (raise -ListLimit to see them)"
}
Write-Output '[samples] stop: do not run a gate, a regression or a golden recording on a drifted sample set. Report the list to the orchestrator; do not re-record the freeze to make this pass.'
exit 1
