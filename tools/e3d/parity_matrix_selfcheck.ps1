<#
.SYNOPSIS
  Offline self-check for the parity matrix (tools/e3d/parity_matrix.ps1), no E3D needed.

.DESCRIPTION
  1. parity_matrix.ps1 parses, and every case directory under parity_cases/ holds an
     e3d.pml and an ops.json with an ops array.
  2. parity_matrix.ps1 -StandIn on parity_cases/smoke: every case's ops.json passes
     e3d-write apply --dry-run on a copy of the pinned sample, its e3d.pml renders to a
     macro with no placeholder left that SAVEWORKs, and the two e3d-io sessions compare
     equal (PASS, exit 0).
  3. parity_matrix.ps1 -StandIn on parity_cases/selfcheck: must-fail-desc, whose stand-in
     writes another DESC, FAILs on exactly that record and makes the runner exit 1;
     setup-xlen, whose ops name the BOX its setup.json minted, PASSes.
  4. parity_matrix.ps1 -RediffOnly on the outputs of 2 and 3 gives every case the verdict
     and the sessions it had, and leaves the compared copies as they were.

.EXAMPLE
  pwsh -File tools/e3d/parity_matrix_selfcheck.ps1
#>
[CmdletBinding()]
param([string]$Scratch = 'D:\e3dio-parity-matrix-selfcheck')
$ErrorActionPreference = 'Stop'
$count = 0
function Assert([bool]$condition, [string]$name) { if (-not $condition) { throw $name }; $script:count++ }

$runner = Join-Path $PSScriptRoot 'parity_matrix.ps1'
$tokens = $null; $errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($runner, [ref]$tokens, [ref]$errors)
Assert ($errors.Count -eq 0) "syntax parity_matrix.ps1: $errors"
# The live paths are never exercised offline; a mangled default only shows on E3D.
foreach ($parameter in $ast.ParamBlock.Parameters) {
    if ($parameter.DefaultValue -is [Management.Automation.Language.StringConstantExpressionAst]) {
        Assert ($parameter.DefaultValue.Value -notmatch '[\r\n\t]') "parity_matrix.ps1 -$($parameter.Name.VariablePath.UserPath) default holds a control character"
    }
}

$caseRoot = Join-Path $PSScriptRoot 'parity_cases'
foreach ($case in @(Get-ChildItem -LiteralPath $caseRoot -Directory | ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -Directory })) {
    Assert (Test-Path -LiteralPath (Join-Path $case.FullName 'e3d.pml')) "$($case.Name) has no e3d.pml"
    $ops = Get-Content -LiteralPath (Join-Path $case.FullName 'ops.json') -Raw | ConvertFrom-Json
    Assert ($null -ne $ops.ops) "$($case.Name)/ops.json has no ops array"
}

function Invoke-Matrix([string]$cases, [string]$scratch) {
    $out = & pwsh -NoProfile -File $runner -StandIn -Cases $cases -Scratch $scratch 2>&1 | Out-String
    [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = $out; Results = (Get-Content -LiteralPath (Join-Path $scratch 'results.json') -Raw | ConvertFrom-Json) }
}

$smokeScratch = Join-Path $Scratch 'smoke'
$smoke = Invoke-Matrix (Join-Path $caseRoot 'smoke') $smokeScratch
Assert ($smoke.ExitCode -eq 0) ("stand-in smoke run exits 0, not $($smoke.ExitCode):" + [Environment]::NewLine + $smoke.Output)
Assert ($smoke.Results.mode -eq 'standin') 'results.json records the stand-in mode'
Assert ($smoke.Results.source_sha256_before -eq $smoke.Results.source_sha256_after) 'the pinned sample is unchanged'
foreach ($name in @(Get-ChildItem -LiteralPath (Join-Path $caseRoot 'smoke') -Directory).Name) {
    $row = @($smoke.Results.cases | Where-Object case -eq $name)[0]
    Assert ($row.result -eq 'PASS') "stand-in $name PASSes, not $($row.result): $($row.error)"
    $dryRun = Get-Content -LiteralPath (Join-Path $smokeScratch "$name\dry-run.report.json") -Raw | ConvertFrom-Json
    Assert ($dryRun.dry_run -eq $true) "$name ops.json was dry-run"
    $macro = Get-Content -LiteralPath (Join-Path $smokeScratch "$name\e3d_macro.mac") -Raw
    Assert ($macro -notmatch '\{\{') "$name macro has no placeholder left"
    Assert ($macro -match '(?m)^SAVEWORK') "$name macro SAVEWORKs"
}

# -RediffOnly reruns step 5 alone on a run's outputs: the copies there are only read.
function Invoke-Rediff([string]$from, [string]$scratch) {
    $before = @{}
    foreach ($db in @(Get-ChildItem -LiteralPath $from -Recurse -File | Where-Object Name -in 'e3d_db', 'e3dio_db')) { $before[$db.FullName] = (Get-FileHash -LiteralPath $db.FullName).Hash }
    $out = & pwsh -NoProfile -File $runner -RediffOnly $from -Scratch $scratch 2>&1 | Out-String
    $exit = $LASTEXITCODE
    Assert ($before.Count -gt 0) "$from holds copies to re-diff"
    foreach ($db in $before.Keys) { Assert ((Get-FileHash -LiteralPath $db).Hash -eq $before[$db]) "-RediffOnly left $db as it was" }
    [pscustomobject]@{ ExitCode = $exit; Output = $out; Results = (Get-Content -LiteralPath (Join-Path $scratch 'results.json') -Raw | ConvertFrom-Json) }
}
function Assert-SameVerdicts($run, $again, [string]$what) {
    Assert ($again.Results.mode -eq 'rediff') "$what records the rediff mode"
    Assert (@($again.Results.cases).Count -eq @($run.Results.cases).Count) "$what re-diffs every case"
    foreach ($row in $run.Results.cases) {
        $other = @($again.Results.cases | Where-Object case -eq $row.case)[0]
        Assert ($other -and $other.result -eq $row.result -and $other.e3d_session -eq $row.e3d_session -and $other.e3dio_session -eq $row.e3dio_session) "$what gives $($row.case) $($row.result) at $($row.e3d_session)/$($row.e3dio_session), not $($other.result) at $($other.e3d_session)/$($other.e3dio_session): $($other.error)"
        Assert ((@($other.unexempted) -join '|') -eq (@($row.unexempted) -join '|')) "$what lists what $($row.case) left unexempted"
    }
}

$rediffSmoke = Invoke-Rediff $smokeScratch (Join-Path $Scratch 'rediff-smoke')
Assert ($rediffSmoke.ExitCode -eq 0) ("-RediffOnly on the smoke run exits 0, not $($rediffSmoke.ExitCode):" + [Environment]::NewLine + $rediffSmoke.Output)
Assert-SameVerdicts $smoke $rediffSmoke '-RediffOnly on the smoke run'

$seeded = Invoke-Matrix (Join-Path $caseRoot 'selfcheck') (Join-Path $Scratch 'selfcheck')
Assert ($seeded.ExitCode -eq 1) ("a run with a failing case exits 1, not $($seeded.ExitCode):" + [Environment]::NewLine + $seeded.Output)
$fail = @($seeded.Results.cases | Where-Object case -eq 'must-fail-desc')[0]
Assert ($fail.result -eq 'FAIL') "must-fail-desc FAILs, not $($fail.result): $($fail.error)"
Assert ($fail.scopes.record.unexempted -eq 1 -and @($fail.unexempted).Count -eq 1 -and $fail.unexempted[0] -match 'explicit:DESC') "must-fail-desc fails on its one DESC record: $($fail.unexempted -join '; ')"
$setup = @($seeded.Results.cases | Where-Object case -eq 'setup-xlen')[0]
Assert ($setup.result -eq 'PASS') "setup-xlen PASSes, not $($setup.result): $($setup.error)"
Assert ((Get-Content -LiteralPath (Join-Path $Scratch 'selfcheck\setup-xlen\e3d_macro.mac') -Raw) -match '(?m)^=\d+/\d+') 'setup-xlen macro names the minted BOX by refno'

$rediffSeeded = Invoke-Rediff (Join-Path $Scratch 'selfcheck') (Join-Path $Scratch 'rediff-selfcheck')
Assert ($rediffSeeded.ExitCode -eq 1) ("-RediffOnly on a run with a failing case exits 1, not $($rediffSeeded.ExitCode):" + [Environment]::NewLine + $rediffSeeded.Output)
Assert-SameVerdicts $seeded $rediffSeeded '-RediffOnly on the seeded run'

Write-Output "PASS parity-matrix offline ($count assertions)"
