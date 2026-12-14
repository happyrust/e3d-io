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
  5. Get-ShutdownVerdict, the live run's check of how E3D ended, taken from
     parity_matrix.ps1: a run is valid only when E3D left on its own and wrote a
     reason-15 session after its SAVEWORK session; a killed or timed-out session, one
     with no such session, or one with no driver evidence is a problem.
  6. Every family.json names a macro encoding the runner knows. The text families
     (parity_cases/text, FORMAT 1, and parity_cases/text/format0, FORMAT 0 on TES023) run
     stand-in: each case PASSes, or is REFUSED by e3d-io when its expect.json says E3D
     refuses it, and every rendered macro starts with a UTF-8 BOM.
  7. Write-Macro refuses non-ASCII text under -MacroEncoding ascii and writes the BOM and the
     UTF-8 bytes under utf8bom; Get-LauncherShutdownVerdict, the check for a project run
     through the launcher, accepts a clean exit 0 without a reason-15 session only on a
     database whose history has none.
  8. The BRAN insert and four project cascade/wide-pipe fixtures PASS with their catalogues
     mounted on both stand-in copies; no live E3D is started.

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
function Get-CaseDirs([string]$family) {
    foreach ($dir in @(Get-ChildItem -LiteralPath $family -Directory)) {
        # A directory with its own family.json (text\format0) holds cases rather than being one.
        if (Test-Path -LiteralPath (Join-Path $dir.FullName 'family.json')) { Get-CaseDirs $dir.FullName } else { $dir }
    }
}
foreach ($case in @(Get-ChildItem -LiteralPath $caseRoot -Directory | ForEach-Object { Get-CaseDirs $_.FullName })) {
    Assert (Test-Path -LiteralPath (Join-Path $case.FullName 'e3d.pml')) "$($case.Name) has no e3d.pml"
    $ops = Get-Content -LiteralPath (Join-Path $case.FullName 'ops.json') -Raw | ConvertFrom-Json
    Assert ($null -ne $ops.ops) "$($case.Name)/ops.json has no ops array"
}

function Invoke-Matrix([string]$cases, [string]$scratch, [string[]]$only = @()) {
    $selection = @()
    if ($only) { $selection = @('-Only', ($only -join ',')) }
    $out = & pwsh -NoProfile -File $runner -StandIn -Cases $cases -Scratch $scratch @selection 2>&1 | Out-String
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

# These BRAN inserts need the case's catalogues on the stand-in apply, not just on setup and dry-run.
$cataloguedCases = [ordered]@{
    create = @('bran')
    project = @('a-pipe-cascade-e3d-set', 'a-pipe-cascade-observe', 'a-wide-pipe-1-member', 'a-wide-pipe-20-members')
}
foreach ($family in $cataloguedCases.Keys) {
    $names = $cataloguedCases[$family]
    $familyScratch = Join-Path $Scratch "catalogued-$family"
    $run = Invoke-Matrix (Join-Path $caseRoot $family) $familyScratch $names
    Assert ($run.ExitCode -eq 0) ("stand-in catalogued $family exits $($run.ExitCode):" + [Environment]::NewLine + $run.Output)
    Assert ($run.Results.mode -eq 'standin' -and @($run.Results.cases).Count -eq $names.Count) "stand-in catalogued $family ran the requested fixtures"
    Assert ($run.Results.source_sha256_before -and $run.Results.source_sha256_before -eq $run.Results.source_sha256_after) "stand-in catalogued $family left the source unchanged"
    foreach ($name in $names) {
        $row = @($run.Results.cases | Where-Object case -eq $name)[0]
        Assert ($row -and $row.result -eq 'PASS') "stand-in $family/$name did not pass: $($row.result) $($row.error)"
        # Each report records the mounted catalogue paths and their session numbers in order.
        $standInMounts = (Get-Content -LiteralPath (Join-Path $familyScratch "$name\standin.report.json") -Raw | ConvertFrom-Json).catalogues
        $ioMounts = (Get-Content -LiteralPath (Join-Path $familyScratch "$name\apply.report.json") -Raw | ConvertFrom-Json).catalogues
        Assert ($standInMounts.Count -gt 0 -and (ConvertTo-Json -Compress -InputObject $standInMounts) -ceq (ConvertTo-Json -Compress -InputObject $ioMounts)) "$family/$name compared the same nonempty catalogue mounts"
    }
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

# The live shutdown check never runs offline either; its verdict function does.
$verdictAst = @($ast.FindAll({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Get-ShutdownVerdict' }, $true))[0]
Assert ($null -ne $verdictAst) 'parity_matrix.ps1 defines Get-ShutdownVerdict'
. ([scriptblock]::Create($verdictAst.Extent.Text))
function New-Session([int]$sesno, [int]$reason, [int]$runum) { [pscustomobject]@{ sesno = $sesno; tail = [pscustomobject]@{ reason = $reason; runum = $runum } } }
function New-Attempt([bool]$forced, [bool]$timedOut) { [pscustomobject]@{ forced_after_done = $forced; timed_out = $timedOut; tail_markers = 0 } }
$withExit = @((New-Session 1216 15 13), (New-Session 1215 0 7), (New-Session 1214 0 3))
$noExit = @((New-Session 1215 0 7), (New-Session 1214 15 2))
$clean = Get-ShutdownVerdict ([pscustomobject]@{ attempts = @(New-Attempt $false $false) }) $withExit 1215 120
Assert ($null -eq $clean.problem -and $clean.exit_session -eq 1216 -and $clean.exit_runum -eq 13 -and -not $clean.forced) "a clean quit with exit session 1216 is valid: $($clean.problem)"
$retried = Get-ShutdownVerdict ([pscustomobject]@{ attempts = @((New-Attempt $true $false), (New-Attempt $false $false)) }) $withExit 1215 120
Assert ($null -eq $retried.problem) "the last driver attempt is the one judged: $($retried.problem)"
$killed = Get-ShutdownVerdict ([pscustomobject]@{ attempts = @(New-Attempt $true $false) }) $withExit 1215 120
Assert ($killed.forced -and $killed.problem -match 'killed') 'a killed E3D is invalid even when its exit session landed'
Assert ((Get-ShutdownVerdict ([pscustomobject]@{ attempts = @(New-Attempt $false $true) }) $withExit 1215 120).problem -match 'timed out') 'a timed-out E3D is invalid'
Assert ((Get-ShutdownVerdict ([pscustomobject]@{ attempts = @(New-Attempt $false $false) }) $noExit 1215 120).problem -match 'no reason-15') 'an exit with no reason-15 session after the SAVEWORK session is invalid'
Assert ([bool](Get-ShutdownVerdict $null $withExit 1215 120).problem) 'a run with no driver evidence is invalid'

# A family.json names the project and macro encoding its cases run on; the text families run
# stand-in on both their databases, their refused cases included, and write a BOM'd macro.
foreach ($familyFile in @(Get-ChildItem -LiteralPath $caseRoot -Recurse -File -Filter 'family.json')) {
    $family = [IO.File]::ReadAllText($familyFile.FullName) | ConvertFrom-Json
    Assert ($null -eq $family.macro_encoding -or $family.macro_encoding -in 'ascii', 'utf8', 'utf8bom', 'gbk') "$($familyFile.FullName) macro_encoding is one the runner knows"
}
foreach ($family in @('text', 'text\format0')) {
    $familyScratch = Join-Path $Scratch ($family -replace '\\', '-')
    $run = Invoke-Matrix (Join-Path $caseRoot $family) $familyScratch
    Assert ($run.ExitCode -eq 0) ("stand-in $family run exits 0, not $($run.ExitCode):" + [Environment]::NewLine + $run.Output)
    foreach ($case in @(Get-ChildItem -LiteralPath (Join-Path $caseRoot $family) -Directory | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'ops.json') })) {
        $row = @($run.Results.cases | Where-Object case -eq $case.Name)[0]
        $expected = if (Test-Path -LiteralPath (Join-Path $case.FullName 'expect.json')) { 'REFUSED' } else { 'PASS' }
        Assert ($row.result -eq $expected) "stand-in $family/$($case.Name) is $expected, not $($row.result): $($row.error)"
        $bytes = [IO.File]::ReadAllBytes((Join-Path $familyScratch "$($case.Name)\e3d_macro.mac"))
        Assert ($bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) "$family/$($case.Name) macro starts with a UTF-8 BOM"
    }
}

# Write-Macro: a macro E3D would read wrong is refused, not written.
$writeMacroAst = @($ast.FindAll({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Write-Macro' }, $true))[0]
Assert ($null -ne $writeMacroAst) 'parity_matrix.ps1 defines Write-Macro'
. ([scriptblock]::Create($writeMacroAst.Extent.Text))
$utf8 = [Text.UTF8Encoding]::new($false)
New-Item -ItemType Directory -Force $Scratch | Out-Null
$macroProbe = Join-Path $Scratch 'write-macro.mac'
$MacroEncoding = 'ascii'
$asciiRefused = $false
try { Write-Macro $macroProbe "DESC '$([char]0x53CD)'" } catch { $asciiRefused = $_.Exception.Message -match 'non-ASCII' }
Assert $asciiRefused 'an ascii macro with Chinese in it is refused'
$MacroEncoding = 'utf8bom'
Write-Macro $macroProbe "DESC '$([char]0x53CD)'"
$probeBytes = [IO.File]::ReadAllBytes($macroProbe)
Assert ((($probeBytes[0..2] | ForEach-Object { '{0:X2}' -f $_ }) -join '') -eq 'EFBBBF' -and (($probeBytes[9..11] | ForEach-Object { '{0:X2}' -f $_ }) -join '') -eq 'E58F8D') 'utf8bom writes the BOM, then the UTF-8 bytes'

# The launcher's shutdown verdict.
$launcherAst = @($ast.FindAll({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Get-LauncherShutdownVerdict' }, $true))[0]
Assert ($null -ne $launcherAst) 'parity_matrix.ps1 defines Get-LauncherShutdownVerdict'
. ([scriptblock]::Create($launcherAst.Extent.Text))
$TimeoutSeconds = 300
function New-Launch([int]$code, [bool]$alive, [bool]$done) { [pscustomobject]@{ exit_code = $code; alive = $alive; done = $done } }
$tes = @((New-Session 110 0 2), (New-Session 109 0 4))
$plain = Get-LauncherShutdownVerdict (New-Launch 0 $true $true) $tes 110 109
Assert ($null -eq $plain.problem -and -not $plain.writes_exit_session) "a clean exit 0 on a database that never takes a reason-15 session is valid: $($plain.problem)"
Assert ((Get-LauncherShutdownVerdict (New-Launch 0 $true $true) $noExit 1215 1214).problem -match 'no reason-15') 'a database whose history has a reason-15 session needs one after the SAVEWORK session'
Assert ($null -eq (Get-LauncherShutdownVerdict (New-Launch 0 $true $true) (@(New-Session 1216 15 9) + $noExit) 1215 1214).problem) 'and is valid with it'
Assert ((Get-LauncherShutdownVerdict (New-Launch 124 $true $true) $tes 110 109).problem -match 'killed') 'a launcher timeout is invalid'
Assert ((Get-LauncherShutdownVerdict (New-Launch 1 $true $true) $tes 110 109).problem -match 'non-zero') 'a non-zero des.exe exit is invalid'
Assert ((Get-LauncherShutdownVerdict (New-Launch 0 $true $false) $tes 110 109).problem -match 'L3-DONE') 'a macro not run through is invalid'
Assert ((Get-LauncherShutdownVerdict (New-Launch 0 $false $false) $tes 110 109).problem -match 'L3-ALIVE') 'a session that never reached its command loop is invalid'
Write-Output "PASS parity-matrix offline ($count assertions)"
