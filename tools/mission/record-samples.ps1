<#
.SYNOPSIS
  Record the SHA-256 freeze of the sample databases (sample-freeze.json beside
  this script), which check-samples.ps1 then guards.

.DESCRIPTION
  Walks the frozen roots, hashes every file under them and writes the
  manifest: the roots, a count, and for each file its path, length, SHA-256
  and last write time.

  The guard exists to say that the samples moved, and recording again makes it
  say they did not. So there are two moments for this script: when the frozen
  copies are first made, and when they are replaced on purpose. A manifest
  that is already there is not overwritten without -Force. With -Force the
  script first prints what differs between the manifest it replaces and the
  one it writes, file by file within each root, and -Note keeps the reason in
  the manifest. A root is compared with the earlier root of the same directory
  name, so a root that was moved is compared with itself.

  It reads only: no sample is opened for writing, copied or touched.

  Exit codes:
    0  manifest written
    1  refused: a manifest is there already and -Force was not given
    2  nothing written: a root is missing or holds no file, two roots have
       the same directory name, or a file could not be read

.EXAMPLE
  pwsh -NoProfile -File tools/mission/record-samples.ps1

.EXAMPLE
  pwsh -NoProfile -File tools/mission/record-samples.ps1 -Force `
    -Note 'frozen copies taken again after the directory was lost'
#>
[CmdletBinding()]
param(
    # The roots to freeze, in the order the manifest lists them: the database
    # directories of the frozen copies of the two sample projects, then the
    # pinned write fixtures (tools/golden/snapshot.ps1). `pwsh -File` binds one
    # value only; to name several, call the script from a PowerShell prompt.
    [string[]]$Root = @(
        'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000',
        'D:\work\plant-code\e3d-io-samples\TEST\TES000',
        $(if ($env:E3DIO_WRITE_FIXTURES) { $env:E3DIO_WRITE_FIXTURES } else { 'D:\work\plant-code\e3d-io-samples\phase3' })
    ),

    # Where to write. Defaults to sample-freeze.json beside this script.
    [string]$Manifest,

    # Why this recording was made. Kept in the manifest.
    [string]$Note,

    # Replace a manifest that is already there.
    [switch]$Force,

    # How many differing files to print per root when a manifest is replaced.
    [int]$ListLimit = 40
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# A path as PowerShell means it (relative to the current location, not to the
# process directory), whether or not it exists.
function Get-FullPath([string]$Path) {
    $full = [IO.Path]::GetFullPath($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path))
    if ($full.Length -gt 3) { $full = $full.TrimEnd('\') }
    return $full
}

# Written by hand rather than by ConvertTo-Json, whose layout and escaping
# differ between PowerShell versions: the manifest is a tracked file, and a
# recording should differ from the last one only where the samples do.
function ConvertTo-JsonText([string]$Text) {
    $out = [Text.StringBuilder]::new()
    [void]$out.Append('"')
    foreach ($ch in $Text.ToCharArray()) {
        $code = [int]$ch
        if ($code -eq 0x22) { [void]$out.Append('\"') }
        elseif ($code -eq 0x5C) { [void]$out.Append('\\') }
        elseif ($code -lt 0x20) { [void]$out.Append(('\u{0:x4}' -f $code)) }
        else { [void]$out.Append($ch) }
    }
    [void]$out.Append('"')
    return $out.ToString()
}

if (-not $Manifest) { $Manifest = Join-Path $PSScriptRoot 'sample-freeze.json' }
$Manifest = Get-FullPath $Manifest
$replacing = Test-Path -LiteralPath $Manifest -PathType Leaf
if ($replacing -and -not $Force) {
    Write-Output "[record] $Manifest is there already. A freeze is replaced only on purpose: give -Force, and -Note with the reason."
    exit 1
}

$roots = @($Root | ForEach-Object { Get-FullPath $_ })
$leaves = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($rootPath in $roots) {
    if (-not (Test-Path -LiteralPath $rootPath -PathType Container)) {
        Write-Output "[record] no such root: $rootPath"
        exit 2
    }
    $leaf = Split-Path -Leaf $rootPath
    if (-not $leaves.Add($leaf)) {
        Write-Output "[record] two roots are named ${leaf}: a root is compared with its earlier recording by directory name"
        exit 2
    }
}

$entries = [Collections.Generic.List[object]]::new()
$unread = [Collections.Generic.List[string]]::new()
$perRoot = @{}
$started = Get-Date
foreach ($rootPath in $roots) {
    $paths = [string[]]@(Get-ChildItem -LiteralPath $rootPath -Recurse -File -Force | ForEach-Object { $_.FullName })
    if ($paths.Count -eq 0) {
        Write-Output "[record] $rootPath holds no file: a freeze of nothing guards nothing"
        exit 2
    }
    # Ordinal, so the order does not depend on the machine's culture.
    [Array]::Sort($paths, [StringComparer]::OrdinalIgnoreCase)
    foreach ($path in $paths) {
        try {
            $file = Get-Item -LiteralPath $path -Force
            $entries.Add([pscustomobject]@{
                root       = $rootPath
                relative   = $path.Substring($rootPath.Length + 1)
                path       = $path
                size       = $file.Length
                sha256     = (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash
                last_write = $file.LastWriteTime.ToString('o')
            })
        } catch {
            $unread.Add("$path`t$($_.Exception.Message)")
        }
    }
    $perRoot[$rootPath] = $paths.Count
    if ($rootPath.StartsWith('D:\AVEVA\Projects\', [StringComparison]::OrdinalIgnoreCase)) {
        Write-Output "[notice] $rootPath is an installed project: E3D saves onto it, and the guard will report that as drift"
    }
}
if ($unread.Count -gt 0) {
    Write-Output "[record] $($unread.Count) file(s) could not be read, nothing written:"
    foreach ($line in $unread) { Write-Output "  $line" }
    exit 2
}

# What this recording changes, said before it is written.
if ($replacing) {
    try {
        $old = Get-Content -LiteralPath $Manifest -Raw -Encoding UTF8 | ConvertFrom-Json
        $was = @{}
        $oldRoots = @($old.roots | ForEach-Object { Get-FullPath $_ })
        foreach ($oldRoot in $oldRoots) {
            $was[(Split-Path -Leaf $oldRoot)] = @{ root = $oldRoot; files = @{} }
        }
        foreach ($entry in @($old.files)) {
            $path = Get-FullPath $entry.path
            $owner = $null
            foreach ($candidate in $oldRoots) {
                if ($path.StartsWith($candidate + '\', [StringComparison]::OrdinalIgnoreCase) -and
                    ($null -eq $owner -or $candidate.Length -gt $owner.Length)) { $owner = $candidate }
            }
            if ($null -ne $owner) {
                $was[(Split-Path -Leaf $owner)].files[$path.Substring($owner.Length + 1)] = $entry
            }
        }
        $stamp = $old.recorded_at
        if ($stamp -is [datetime]) { $stamp = $stamp.ToString('o') }
        Write-Output "[record] replacing the freeze recorded $stamp ($(@($old.files).Count) files)"
        foreach ($rootPath in $roots) {
            $leaf = Split-Path -Leaf $rootPath
            if (-not $was.ContainsKey($leaf)) {
                Write-Output "[record] ${leaf}: no root of that name in the freeze being replaced"
                continue
            }
            $before = $was[$leaf]
            $same = 0
            $seen = @{}
            $changes = [Collections.Generic.List[string]]::new()
            foreach ($entry in $entries) {
                if ($entry.root -ne $rootPath) { continue }
                $seen[$entry.relative] = $true
                if (-not $before.files.ContainsKey($entry.relative)) {
                    $changes.Add("ADDED`t$leaf\$($entry.relative)`t$($entry.size) bytes")
                    continue
                }
                $earlier = $before.files[$entry.relative]
                if ($earlier.size -ne $entry.size) {
                    $changes.Add("SIZE`t$leaf\$($entry.relative)`t$($earlier.size) -> $($entry.size) bytes")
                } elseif ($earlier.sha256 -ne $entry.sha256) {
                    $changes.Add("SHA256`t$leaf\$($entry.relative)`tsame length, $($earlier.sha256) -> $($entry.sha256)")
                } else {
                    $same++
                }
            }
            foreach ($relative in @($before.files.Keys | Sort-Object)) {
                if (-not $seen.ContainsKey($relative)) {
                    $changes.Add("GONE`t$leaf\$relative`t$($before.files[$relative].size) bytes in the freeze being replaced")
                }
            }
            $moved = if ($before.root -ne $rootPath) { " (was $($before.root))" } else { '' }
            Write-Output "[record] ${leaf}: $same unchanged, $($changes.Count) different$moved"
            $shown = [Math]::Min($changes.Count, $ListLimit)
            for ($i = 0; $i -lt $shown; $i++) { Write-Output "[change] $($changes[$i])" }
            if ($changes.Count -gt $shown) {
                Write-Output "[change] ... and $($changes.Count - $shown) more (raise -ListLimit to see them)"
            }
        }
    } catch {
        Write-Output "[record] the manifest being replaced could not be compared with: $($_.Exception.Message)"
    }
}

$recordedAt = (Get-Date).ToString('o')
$text = [Text.StringBuilder]::new()
function Add-Line([string]$Line) { [void]$text.Append($Line).Append("`n") }
Add-Line '{'
Add-Line ('  "recorded_at": ' + (ConvertTo-JsonText $recordedAt) + ',')
if ($Note) { Add-Line ('  "note": ' + (ConvertTo-JsonText $Note) + ',') }
Add-Line '  "roots": ['
for ($i = 0; $i -lt $roots.Count; $i++) {
    $comma = if ($i -lt $roots.Count - 1) { ',' } else { '' }
    Add-Line ('    ' + (ConvertTo-JsonText $roots[$i]) + $comma)
}
Add-Line '  ],'
Add-Line ('  "count": ' + $entries.Count + ',')
Add-Line '  "errors": [],'
Add-Line '  "files": ['
for ($i = 0; $i -lt $entries.Count; $i++) {
    $entry = $entries[$i]
    $comma = if ($i -lt $entries.Count - 1) { ',' } else { '' }
    Add-Line '    {'
    Add-Line ('      "path": ' + (ConvertTo-JsonText $entry.path) + ',')
    Add-Line ('      "size": ' + $entry.size + ',')
    Add-Line ('      "sha256": "' + $entry.sha256 + '",')
    Add-Line ('      "last_write": "' + $entry.last_write + '"')
    Add-Line ('    }' + $comma)
}
Add-Line '  ]'
Add-Line '}'
[IO.File]::WriteAllText($Manifest, $text.ToString(), [Text.UTF8Encoding]::new($false))

$elapsed = ((Get-Date) - $started).TotalSeconds
$breakdown = ($roots | ForEach-Object { "$(Split-Path -Leaf $_) $($perRoot[$_])" }) -join ', '
Write-Output ("[record] wrote {0}: {1} files ({2}) in {3:N1} s" -f $Manifest, $entries.Count, $breakdown, $elapsed)
Write-Output '[record] now run the guard on it: pwsh -NoProfile -File tools/mission/check-samples.ps1'
exit 0
