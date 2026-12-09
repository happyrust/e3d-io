<#
.SYNOPSIS
  Check docs/write-status-matrix.md: every cell holds one of the five values, every
  test, case directory and document a row cites exists, and the "E3D 对拍" column is
  the one the parity results give.

.DESCRIPTION
  The matrix is the table between <!-- matrix:begin --> and <!-- matrix:end -->. Its
  columns are: id, row, 读, 写, E3D 读回, E3D 对拍, 证据. A cell other than id, row and
  证据 is exactly one of 支持, 有差异, 拒写, 不写, 无样本.

  In the 证据 cell every `backticked` token that starts with src/, tests/, examples/,
  docs/ or tools/ is a path that must exist under the crate. A token
  tests/<file>.rs::<name> must also name a fn <name> in that file. A token under
  tools/e3d/parity_cases/ names one case directory (it holds ops.json), or, ending in /,
  every case directly under that family directory; those are the row's parity cases.

  The "E3D 对拍" cell is derived from the cases a row cites and the results.json files of
  parity_matrix.ps1 given by -Results:
    a case with FAIL           -> 有差异
    every case REFUSED         -> 拒写
    otherwise (PASS, REFUSED)  -> 支持
    no case cited              -> the 写 cell when it is 拒写 or 不写, else 无样本
  A cited case with no result, or with ERROR or INVALID, is an error: rerun it first.
  Every case in the results must be cited by some row, and every case directory under
  tools/e3d/parity_cases (selfcheck/ and project/ diagnostic probes aside) must have a result.

  -Update rewrites the "E3D 对拍" column and the summary line between
  <!-- parity:begin --> and <!-- parity:end --> instead of failing on a difference.

  Exit 0 when the matrix holds, 1 when it does not (each problem is printed), 2 when an
  input cannot be read.

.EXAMPLE
  pwsh -NoProfile -File tools/mission/status-matrix.ps1
  pwsh -NoProfile -File tools/mission/status-matrix.ps1 -Update
  pwsh -NoProfile -File tools/mission/status-matrix.ps1 -Results D:\e3dio-parity-matrix\results.json
#>
[CmdletBinding()]
param(
    [string]$Matrix = (Join-Path $PSScriptRoot '..\..\docs\write-status-matrix.md'),
    [string[]]$Results = @(),
    [switch]$Update
)

$ErrorActionPreference = 'Stop'
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$values = @('支持', '有差异', '拒写', '不写', '无样本')
$casesRoot = Join-Path $crate 'tools\e3d\parity_cases'
$utf8 = [Text.UTF8Encoding]::new($false)
$problems = [Collections.Generic.List[string]]::new()

try {
    $text = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $Matrix).Path, $utf8)
} catch {
    Write-Output "cannot read the matrix ${Matrix}: $($_.Exception.Message)"
    exit 2
}
if (-not $Results) {
    $Results = @(Get-ChildItem -LiteralPath (Join-Path $crate 'docs\evidence\2026-12-07-stage-ab-integration') -Filter '*.json' -File -ErrorAction SilentlyContinue | Sort-Object Name | ForEach-Object FullName)
}
if (-not $Results) { Write-Output 'no results.json given and none under docs/evidence/2026-12-07-stage-ab-integration'; exit 2 }

# results: "family/case" -> result, family being the path under tools/e3d/parity_cases.
$outcome = @{}
foreach ($file in $Results) {
    try {
        $run = [IO.File]::ReadAllText($file, $utf8) | ConvertFrom-Json
    } catch {
        Write-Output "cannot read results ${file}: $($_.Exception.Message)"
        exit 2
    }
    if ($run.schema -ne 'e3dio-parity-matrix/v1') { Write-Output "$file is not a parity_matrix results.json (schema '$($run.schema)')"; exit 2 }
    if ($run.mode -ne 'live') { $problems.Add("$file was a $($run.mode) run, not a live one") }
    $dir = ([string]$run.cases_dir).Replace('\', '/')
    $at = $dir.LastIndexOf('/parity_cases/')
    if ($at -lt 0) { Write-Output "$file names cases_dir '$dir', not one under tools/e3d/parity_cases"; exit 2 }
    $family = $dir.Substring($at + '/parity_cases/'.Length).TrimEnd('/')
    foreach ($case in $run.cases) {
        $key = "$family/$($case.case)"
        if ($outcome.ContainsKey($key)) { $problems.Add("$key has a result in two files; give one run per family") }
        $outcome[$key] = [string]$case.result
    }
}

function Get-CaseDirs([string]$family) {
    $dir = Join-Path $casesRoot $family
    @(Get-ChildItem -LiteralPath $dir -Directory -ErrorAction SilentlyContinue | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'ops.json') } | Sort-Object Name | ForEach-Object { "$family/$($_.Name)" })
}

$begin = $text.IndexOf('<!-- matrix:begin -->')
$end = $text.IndexOf('<!-- matrix:end -->')
if ($begin -lt 0 -or $end -lt $begin) { Write-Output "$Matrix has no <!-- matrix:begin --> ... <!-- matrix:end --> block"; exit 2 }
$lines = $text.Substring($begin, $end - $begin) -split "`n"
$cited = @{}
$rows = 0
$counts = [ordered]@{}
foreach ($column in '读', '写', 'E3D 读回', 'E3D 对拍') { $counts[$column] = [ordered]@{}; foreach ($v in $values) { $counts[$column][$v] = 0 } }
$newLines = foreach ($raw in $lines) {
    $line = $raw.TrimEnd("`r")
    if ($line -notmatch '^\|' -or $line -match '^\|\s*-' -or $line -match '^\|\s*id\s*\|') { $raw; continue }
    $cells = @($line.Trim().Trim('|').Split('|') | ForEach-Object { $_.Trim() })
    if ($cells.Count -ne 7) { $problems.Add("row '$line' has $($cells.Count) cells, not 7"); $raw; continue }
    $rows++
    $id = $cells[0]
    foreach ($i in 2..5) {
        if ($cells[$i] -notin $values) { $problems.Add("${id}: cell '$($cells[$i])' is not one of $($values -join ', ')") }
    }
    $rowCases = [Collections.Generic.List[string]]::new()
    foreach ($m in [regex]::Matches($cells[6], '`([^`]+)`')) {
        $token = $m.Groups[1].Value
        if ($token -notmatch '^(src|tests|examples|docs|tools)/') { continue }
        $path, $fn = $token -split '::', 2
        $full = Join-Path $crate $path
        if (-not (Test-Path -LiteralPath $full)) { $problems.Add("${id}: $path does not exist"); continue }
        if ($fn -and -not (Select-String -LiteralPath $full -Pattern "fn $([regex]::Escape($fn))\b" -Quiet)) { $problems.Add("${id}: $path has no fn $fn") }
        if ($path -like 'tools/e3d/parity_cases/*') {
            $rel = $path.Substring('tools/e3d/parity_cases/'.Length)
            if ($rel.EndsWith('/')) {
                $family = Get-CaseDirs $rel.TrimEnd('/')
                if (-not $family) { $problems.Add("${id}: $path holds no case") }
                foreach ($c in $family) { $rowCases.Add($c) }
            } elseif (Test-Path -LiteralPath (Join-Path $full 'ops.json')) {
                $rowCases.Add($rel)
            } else {
                $problems.Add("${id}: $path is not a case directory (no ops.json)")
            }
        }
    }
    foreach ($c in $rowCases) { $cited[$c] = $true }
    $parity = if (-not $rowCases.Count) {
        if ($cells[3] -in '拒写', '不写') { $cells[3] } else { '无样本' }
    } else {
        $unjudged = 0
        $got = @(foreach ($c in $rowCases) {
            if (-not $outcome.ContainsKey($c)) { $problems.Add("${id}: $c has no result"); $unjudged++; continue }
            if ($outcome[$c] -notin 'PASS', 'FAIL', 'REFUSED') { $problems.Add("${id}: $c is $($outcome[$c]); rerun it"); $unjudged++ }
            $outcome[$c]
        })
        # A row with a case nobody judged keeps what it says: the problem is already listed.
        if ($unjudged) { $cells[5] } elseif ($got -contains 'FAIL') { '有差异' } elseif (-not ($got | Where-Object { $_ -ne 'REFUSED' })) { '拒写' } else { '支持' }
    }
    if ($cells[5] -ne $parity) {
        if ($Update) { $cells[5] = $parity } else { $problems.Add("${id}: E3D 对拍 says '$($cells[5])', the results give '$parity' (run with -Update)") }
    }
    foreach ($pair in @(@('读', 2), @('写', 3), @('E3D 读回', 4), @('E3D 对拍', 5))) {
        if ($cells[$pair[1]] -in $values) { $counts[$pair[0]][$cells[$pair[1]]]++ }
    }
    '| ' + ($cells -join ' | ') + ' |'
}

$allCases = @(Get-ChildItem -LiteralPath $casesRoot -Directory | Where-Object { $_.Name -notin 'selfcheck', 'project' } | ForEach-Object {
    $family = $_.Name
    Get-CaseDirs $family
    Get-ChildItem -LiteralPath $_.FullName -Directory | Where-Object { -not (Test-Path -LiteralPath (Join-Path $_.FullName 'ops.json')) } | ForEach-Object { Get-CaseDirs "$family/$($_.Name)" }
})
foreach ($c in $allCases) { if (-not $outcome.ContainsKey($c)) { $problems.Add("case $c has no result in the results given") } }
foreach ($c in $outcome.Keys | Sort-Object) { if (-not $cited.ContainsKey($c)) { $problems.Add("case $c is cited by no row") } }

$tally = [ordered]@{}
foreach ($r in $outcome.Values) { $tally[$r] = 1 + [int]$tally[$r] }
$summary = "对拍来源：$($outcome.Count) 个场景（" + (($tally.Keys | Sort-Object | ForEach-Object { "$_ $($tally[$_])" }) -join '，') + "），结果文件 " + (($Results | ForEach-Object { '`' + [IO.Path]::GetRelativePath($crate, $_).Replace('\', '/') + '`' }) -join '、') + '。'

if ($Update) {
    $text = $text.Substring(0, $begin) + ($newLines -join "`n") + $text.Substring($end)
    $pb = $text.IndexOf('<!-- parity:begin -->')
    $pe = $text.IndexOf('<!-- parity:end -->')
    if ($pb -ge 0 -and $pe -gt $pb) {
        $text = $text.Substring(0, $pb + '<!-- parity:begin -->'.Length) + "`n$summary`n" + $text.Substring($pe)
    }
    [IO.File]::WriteAllText((Resolve-Path -LiteralPath $Matrix).Path, $text, $utf8)
} else {
    $pb = $text.IndexOf('<!-- parity:begin -->')
    $pe = $text.IndexOf('<!-- parity:end -->')
    if ($pb -lt 0 -or $pe -lt $pb) { $problems.Add('no <!-- parity:begin --> ... <!-- parity:end --> summary') }
    elseif ($text.Substring($pb + '<!-- parity:begin -->'.Length, $pe - $pb - '<!-- parity:begin -->'.Length).Trim() -ne $summary) { $problems.Add("the parity summary is stale; it should read: $summary") }
}

Write-Output "$rows rows, $($outcome.Count) cases with a result"
foreach ($column in $counts.Keys) {
    Write-Output (("{0,-9} " -f $column) + (($values | ForEach-Object { "$_ $($counts[$column][$_])" }) -join '  '))
}
if ($problems.Count) {
    foreach ($p in $problems) { Write-Output "FAIL $p" }
    exit 1
}
Write-Output "PASS status matrix$(if ($Update) { ' (updated)' })"
exit 0
