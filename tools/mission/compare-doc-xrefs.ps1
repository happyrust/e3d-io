<#
.SYNOPSIS
  Compare the addresses a Phase_4_Evidence_Doc cites outside its environment
  section against the addresses that section records.

.DESCRIPTION
  powershell -NoProfile -File tools/mission/compare-doc-xrefs.ps1 [<doc> ...]

  With no argument: the four Phase_4_Evidence_Doc files under docs/evidence.

  Body side - everything outside the "## <environment>" section: every
  sub_XXXXXXXX name and every "name @ `0x...`" notation. A bare address
  introduced by the words for instruction / call / call site / thunk is an
  instruction address, not a citation, and is skipped (those words are not
  ASCII, so the name pattern never matches them).

  Environment side - every 0x token and every sub_XXXXXXXX name inside the
  section.

  Both sides are compared by address value, so sub_1037D1A4 and 0x1037D1A4
  are the same address.

  One line per document with the counts, then one line per address cited in
  the body but absent from the environment section. Exit 0 when no document
  has a missing address, 1 otherwise, 2 on a usage or read error.
#>
$ErrorActionPreference = 'Stop'

if ($args.Count -gt 0 -and ($args[0] -eq '-h' -or $args[0] -eq '--help')) {
    Get-Help $PSCommandPath -Full
    exit 0
}

$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

# The heading, from code points: Windows PowerShell reads this file in the
# ANSI code page.
function Text([int[]]$Points) { -join ($Points | ForEach-Object { [char]$_ }) }
$environmentHeading = Text 0x73AF, 0x5883

if ($args.Count -eq 0) {
    $docs = @(
        '2026-11-04-spamap-branch-walk.md',
        '2026-11-04-spamap-branch-member.md',
        '2026-11-04-spamap-branch-tube.md',
        '2026-11-04-spamap-branch-recompute.md'
    ) | ForEach-Object { Join-Path $repo (Join-Path 'docs\evidence' $_) }
} else {
    $docs = @($args | ForEach-Object { [string]$_ })
}

$bodyAddressPattern = [regex]::new('sub_([0-9A-Fa-f]{6,8})\b')
$bodyNotationPattern = [regex]::new('`?([A-Za-z_][A-Za-z0-9_:./]{2,})`?\s*@\s*`?(0x[0-9A-Fa-f]+)')
$envTokenPattern = [regex]::new('0x([0-9A-Fa-f]+)')
$envNamePattern = [regex]::new('sub_([0-9A-Fa-f]{6,8})\b')

$totalMissing = 0

foreach ($doc in $docs) {
    if (-not (Test-Path -LiteralPath $doc -PathType Leaf)) {
        [Console]::Error.WriteLine("missing document: $doc")
        exit 2
    }

    $lines = @(Get-Content -LiteralPath $doc -Encoding UTF8)
    $inEnvironment = $false
    $environmentLines = New-Object System.Collections.Generic.List[string]
    $bodyLines = New-Object System.Collections.Generic.List[string]
    foreach ($line in $lines) {
        if ($line -match '^## ') {
            $inEnvironment = $line.Contains($environmentHeading)
            if (-not $inEnvironment) { $bodyLines.Add($line) }
            continue
        }
        if ($inEnvironment) { $environmentLines.Add($line) } else { $bodyLines.Add($line) }
    }

    $environment = New-Object 'System.Collections.Generic.HashSet[UInt64]'
    foreach ($line in $environmentLines) {
        foreach ($match in $envTokenPattern.Matches($line)) {
            [void]$environment.Add([Convert]::ToUInt64($match.Groups[1].Value, 16))
        }
        foreach ($match in $envNamePattern.Matches($line)) {
            [void]$environment.Add([Convert]::ToUInt64($match.Groups[1].Value, 16))
        }
    }

    $body = New-Object 'System.Collections.Generic.SortedSet[UInt64]'
    foreach ($line in $bodyLines) {
        foreach ($match in $bodyAddressPattern.Matches($line)) {
            [void]$body.Add([Convert]::ToUInt64($match.Groups[1].Value, 16))
        }
        foreach ($match in $bodyNotationPattern.Matches($line)) {
            [void]$body.Add([Convert]::ToUInt64($match.Groups[2].Value.Substring(2), 16))
        }
    }

    $missing = New-Object System.Collections.Generic.List[UInt64]
    foreach ($address in $body) {
        if (-not $environment.Contains($address)) { $missing.Add($address) }
    }

    $name = Split-Path -Leaf $doc
    Write-Output ("{0}: body={1} environment={2} missing={3}" -f $name, $body.Count, $environment.Count, $missing.Count)
    foreach ($address in $missing) {
        Write-Output ("  MISSING 0x{0:X}" -f $address)
    }
    $totalMissing += $missing.Count
}

if ($totalMissing -gt 0) { exit 1 }
exit 0
