<#
.SYNOPSIS
  Re-record, in place, the golden entries whose copies a deliberate change moved.

.DESCRIPTION
  Runs the given test targets -Runs times (default 2) with E3DIO_GOLDEN_RECORD set
  (tests/common/golden.rs). An entry of tests/golden/*.json is rewritten only when
  every run recorded its key exactly once, all runs agree on the bytes, and the
  copy was taken from the sample bytes the entry names (source_sha256): a moved
  sample is reported, never re-recorded. Only sha256 and len change; every other
  entry and line is left as it is. Prints each rewritten key with its length change.

.EXAMPLE
  pwsh -File tools/golden/rerecord_keys.ps1 -Test write_stage2_claim,write_stage9_alloc
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string[]]$Test,
    [int]$Runs = 2
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location -LiteralPath $repo
$tests = @($Test | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$targets = @(); foreach ($t in $tests) { $targets += '--test'; $targets += $t }
$entryLine = '^(\s*)"([^"]+)": \{ "source": "([^"]*)", "source_sha256": "([0-9A-F]+)", "sha256": "([0-9A-F]+)", "len": ([0-9]+) \}(,?)$'

$work = Join-Path ([IO.Path]::GetTempPath()) ('e3dio-rerecord-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$recordings = @()
for ($i = 1; $i -le $Runs; $i++) {
    $file = Join-Path $work "run$i.jsonl"
    $env:E3DIO_GOLDEN_RECORD = $file
    Write-Host ('[rerecord] run {0} of {1}: cargo test {2}' -f $i, $Runs, ($targets -join ' '))
    & cargo test --no-fail-fast @targets *> (Join-Path $work "run$i.log")
    $code = $LASTEXITCODE
    Remove-Item Env:E3DIO_GOLDEN_RECORD
    if ($code -ne 0) { throw "run $i failed (exit $code); see $work" }
    $byKey = @{}
    foreach ($line in Get-Content $file) { $j = $line | ConvertFrom-Json; if (-not $byKey.ContainsKey($j.key)) { $byKey[$j.key] = @() }; $byKey[$j.key] += $j }
    $recordings += , $byKey
}

$changed = 0
foreach ($golden in Get-ChildItem tests/golden -Filter *.json) {
    $lines = [IO.File]::ReadAllLines($golden.FullName)
    $dirty = $false
    for ($n = 0; $n -lt $lines.Length; $n++) {
        if ($lines[$n] -notmatch $entryLine) { continue }
        $indent, $key, $source, $sourceSha, $sha, $len, $comma = $Matches[1..7]
        $counts = @($recordings | ForEach-Object { if ($_.ContainsKey($key)) { $_[$key].Count } else { 0 } })
        if (@($counts | Where-Object { $_ -ne 0 }).Count -eq 0) { continue }
        if (@($counts | Where-Object { $_ -ne 1 }).Count) { Write-Warning "$key not recorded exactly once in every run; left as is"; continue }
        $got = @($recordings | ForEach-Object { $_[$key][0] })
        if (@($got | ForEach-Object { $_.sha256 + ':' + $_.len } | Sort-Object -Unique).Count -ne 1) { Write-Warning "$key differs between runs; left as is"; continue }
        if ($got[0].source_sha256 -ne $sourceSha) { Write-Warning "$key was copied from other sample bytes; left as is"; continue }
        if ($got[0].sha256 -eq $sha) { continue }
        $lines[$n] = $indent + '"' + $key + '": { "source": "' + $source + '", "source_sha256": "' + $sourceSha + '", "sha256": "' + $got[0].sha256 + '", "len": ' + $got[0].len + ' }' + $comma
        Write-Output ('{0}  {1}  len {2} -> {3} ({4})' -f $golden.Name, $key, $len, $got[0].len, ([long]$got[0].len - [long]$len))
        $dirty = $true; $changed++
    }
    if ($dirty) { [IO.File]::WriteAllText($golden.FullName, (($lines -join [char]10) + [char]10), (New-Object Text.UTF8Encoding $false)) }
}
Write-Output "[rerecord] $changed entries rewritten; runs kept in $work"
