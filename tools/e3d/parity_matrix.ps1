<#
.SYNOPSIS
  Parity matrix (docs/plans/2026-12-03-full-database-write-out-plan.md, A2): runs every
  case directory under -Cases on its own pair of byte-identical copies of the frozen
  ams8000_0001 and compares E3D 3.1's SAVEWORK session with e3d-io's commit of the same
  operation by e3d-descriptor session-diff --page0 --content.

.DESCRIPTION
  A case is a directory:
    e3d.pml     the PML E3D runs before SAVEWORK. Lines starting with -- are comments;
                every other line gets a handler that logs its line number on error.
    ops.json    the same operation as e3d-write apply instructions.
    setup.json  optional: e3d-write apply instructions written first, as e3d-io's own
                session, before the two copies part. The refnos it mints fill
                {{SETUP0}}, {{SETUP1}}, ... in e3d.pml and ops.json (the convention of
                spamap_probe.ps1).
    catalogues.txt  optional: catalogue databases e3d-io's setup, dry run and apply
                mount (--catalogue), one per line, relative to -Project; # starts a
                comment. E3D reaches the same databases through the project's MDB.
  For each case:
  1. resets E3D's copy from the frozen sample, writes the setup on it and copies the
     file to e3d-io's copy, so both start byte-identical, setup session included;
  2. dry-runs ops.json on e3d-io's copy, so a broken case stops before E3D is started;
  3. E3D's half: the rendered macro runs through l3_suite --check-driver, up to three
     attempts against the shadow install's dirty exit; the database is the verdict
     (E3D's newest session whose tail reason is not 15 must be newer than the start).
     The driver's wrapper QUITs after the macro and l3_suite waits -QuitGraceSeconds
     for E3D to exit. The run is valid only if E3D left on its own and wrote its
     "Saving Meta Data." session (tail reason 15) after the SAVEWORK session;
     otherwise the case is INVALID and is not compared;
  4. e3d-io's half: e3d-write apply of ops.json under the USER and comment E3D recorded;
  5. session-diff with tools/e3d/parity_exempt.tsv. PASS is exit 0, FAIL exit 1; a case
     stopped before a verdict (PML error, no session, failed apply) is ERROR, and one whose
     E3D did not shut down cleanly is INVALID.
  Writes $Scratch\<case>\ (macro and logs, both databases, diff.json) and
  $Scratch\results.json, and prints one row per case. Exit 0 when every case passed,
  1 when any failed, 2 when none failed but one could not be judged (ERROR or INVALID).

  -StandIn runs without E3D: its half is e3d-write apply of the case's standin.json (or
  ops.json) under the user 'standin'. That proves the runner, the setup, the diff and the
  verdicts offline; parity_matrix_selfcheck.ps1 uses it.

  -RediffOnly <dir> runs step 5 alone on the outputs of an earlier run: every <dir>\<case>\
  that holds e3d_db and e3dio_db is compared again with the current e3d-descriptor, at the
  sessions <dir>\results.json recorded (or each copy's newest). The copies are only read;
  diff.json and results.json go to $Scratch. No E3D and no frozen sample are needed.

  $Project is only read.

.EXAMPLE
  pwsh -File tools/e3d/parity_matrix.ps1
  pwsh -File tools/e3d/parity_matrix.ps1 -Only new-box,rename
  pwsh -File tools/e3d/parity_matrix.ps1 -RediffOnly D:\e3dio-parity-matrix -Scratch D:\e3dio-rediff
#>
[CmdletBinding()]
param(
    [string]$Cases = (Join-Path $PSScriptRoot 'parity_cases\smoke'),
    [string[]]$Only = @(),
    [switch]$StandIn,
    [string]$RediffOnly,
    [string]$Project = $(if (Test-Path -LiteralPath 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000') { 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample' } else { 'D:\AVEVA\Projects\E3D3.1\AvevaMarineSample' }),
    [string]$Scratch = 'D:\e3dio-parity-matrix',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [int]$QuitGraceSeconds = 30,
    [string]$DbRelative = 'ams000\ams8000_0001',
    [string]$ExemptFile = (Join-Path $PSScriptRoot 'parity_exempt.tsv')
)

$ErrorActionPreference = 'Stop'
$scopes = @('session', 'page0', 'base', 'elements', 'record', 'table', 'page1')
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$sourceDb = Join-Path $Project $DbRelative
# The copy keeps the project's own directory name: l3_suite looks for
# evars<dirname>.bat inside it.
$projectCopy = Join-Path $Scratch (Split-Path $Project -Leaf)
$utf8 = [Text.UTF8Encoding]::new($false)
$forward = { param([string]$p) $p.Replace('\', '/') }

function Invoke-Native([scriptblock]$command) {
    $out = & $command 2>&1 | Out-String
    [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = $out }
}

if ($StandIn -and $RediffOnly) { throw '-StandIn and -RediffOnly are two ways to run without E3D; give one' }
if (-not $StandIn -and -not $RediffOnly) {
    # cmd.exe expands no variable longer than 8191 characters, and E3D's launcher batch
    # then cannot find powershell (measured: exit 9009 with an 8443-character PATH).
    $seen = @{}
    $env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
    if ($env:PATH.Length -gt 7000) { throw ('PATH is still ' + $env:PATH.Length + ' characters after de-duplication; cmd.exe in the E3D launcher would see it empty') }
    if (-not (Test-Path $L3Exe)) {
        $fallback = @(
            'D:\Rust\target-l3\debug\l3_suite.exe',
            'D:\Rust\target\release\l3_suite.exe',
            (Join-Path $GenModel 'target\debug\l3_suite.exe'),
            (Join-Path $GenModel 'target\release\l3_suite.exe')
        ) | Where-Object { Test-Path $_ } | Select-Object -First 1
        if ($fallback) { Write-Output "l3_suite not at $L3Exe; using $fallback"; $L3Exe = $fallback }
    }
    if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
    foreach ($required in @($GenModel, $L3Exe, (Join-Path $env:L3_E3D_INSTALL_DIR 'des.exe'))) {
        if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
    }
}
foreach ($required in $(if ($RediffOnly) { @($RediffOnly, $ExemptFile) } else { @($Cases, $sourceDb, $ExemptFile) })) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}

$manifest = Join-Path $crate 'Cargo.toml'
$build = Invoke-Native { cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path $manifest }
if ($build.ExitCode) { throw ('cargo build failed:' + [Environment]::NewLine + $build.Output) }
$targetDir = (& cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
$writer = Join-Path $targetDir 'debug\e3d-write.exe'
$descriptor = Join-Path $targetDir 'debug\e3d-descriptor.exe'

# pwsh -File passes -Only a,b as the single string 'a,b'.
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
if ($RediffOnly) {
    $caseDirs = @(Get-ChildItem -LiteralPath $RediffOnly -Directory | Where-Object { (Test-Path -LiteralPath (Join-Path $_.FullName 'e3d_db')) -and (Test-Path -LiteralPath (Join-Path $_.FullName 'e3dio_db')) -and (-not $Only -or $Only -contains $_.Name) } | Sort-Object Name)
    if (-not $caseDirs) { throw "no case directory with an e3d_db and an e3dio_db under $RediffOnly$(if ($Only) { ' named ' + ($Only -join ', ') })" }
    $savedResults = Join-Path $RediffOnly 'results.json'
    $savedRows = @(if (Test-Path -LiteralPath $savedResults) { (Get-Content -LiteralPath $savedResults -Raw | ConvertFrom-Json).cases })
} else {
    $caseDirs = @(Get-ChildItem -LiteralPath $Cases -Directory | Where-Object { (Test-Path -LiteralPath (Join-Path $_.FullName 'ops.json')) -and (-not $Only -or $Only -contains $_.Name) } | Sort-Object Name)
    if (-not $caseDirs) { throw "no case directory with an ops.json under $Cases$(if ($Only) { ' named ' + ($Only -join ', ') })" }
}

if (-not $StandIn -and -not $RediffOnly -and -not (Test-Path (Join-Path $projectCopy 'ams000\amssys'))) {
    New-Item -ItemType Directory -Force $projectCopy | Out-Null
    robocopy $Project $projectCopy /E /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    Write-Output "project copied to $projectCopy"
}
New-Item -ItemType Directory -Force $Scratch | Out-Null
$sourceHash = if ($RediffOnly) { $null } else { (Get-FileHash -LiteralPath $sourceDb).Hash }

$macroTemplate = @'
-- e3d-io parity matrix, E3D half: one case's PML, then SAVEWORK. Rendered by
-- tools/e3d/parity_matrix.ps1; the verdict is read off the database, not this log.
ALPHA LOG "{{CASELOG}}" OVER
$P PARITY-MATRIX-BEGIN {{NAME}}
{{BODY}}
SAVEWORK
handle any
  $P PARITY-MATRIX-SAVE-ERROR $!!error.text
elsehandle none
  $P PARITY-MATRIX-SAVED
  Q SESSION
endhandle
$P PARITY-MATRIX-END
ALPHA LOG END

-- The driver reads <macro>.log as the scenario log: a summary marker.
ALPHA LOG "{{MACROLOG}}" OVER
$P E3DIO-GATE-DONE parity matrix {{NAME}}, see {{CASELOG}}
ALPHA LOG END
'@

function Expand-Placeholders([string]$text, [hashtable]$fill, [string]$what) {
    foreach ($key in $fill.Keys) { $text = $text.Replace("{{$key}}", $fill[$key]) }
    if ($text -match '\{\{[A-Z0-9]+\}\}') { throw "$what still has a placeholder: $($Matches[0])" }
    $text
}

function Get-Sessions([string]$db) {
    $listed = & $descriptor sessions --db $db | ConvertFrom-Json
    if ($LASTEXITCODE) { throw "e3d-descriptor sessions --db $db failed ($LASTEXITCODE)" }
    @($listed.sessions)
}

function Get-NewestSession([string]$db) {
    @(Get-Sessions $db | Where-Object { $_.tail.reason -ne 15 } | Select-Object -First 1)[0]
}

function Invoke-Apply([string]$db, [string]$ops, [string]$report, [string[]]$extra) {
    $run = Invoke-Native { & $writer apply --db $db --ops $ops --report $report @extra }
    [IO.File]::WriteAllText([IO.Path]::ChangeExtension($report, '.out.txt'), $run.Output, $utf8)
    if ($run.ExitCode) { throw "e3d-write apply $(Split-Path $ops -Leaf) $($extra -join ' ') failed ($($run.ExitCode)):" + [Environment]::NewLine + $run.Output.Trim() }
}

# E3D writes its "Saving Meta Data." session (tail reason 15) while the wrapper's QUIT
# runs, and only then gives up the writer claim it keeps in page 1. A session killed
# before that leaves file state no clean E3D exit leaves, so comparing it would measure
# the kill (page 1 word 5 kept E3D's RUNUM on 2026-12-04).
function Get-ShutdownVerdict($evidence, $sessions, [int]$saveSesno, [int]$graceSeconds) {
    $attempt = @($evidence.attempts)[-1]
    $exit = @($sessions | Where-Object { $_ -and $_.tail.reason -eq 15 -and [int]$_.sesno -gt $saveSesno } | Sort-Object { [int]$_.sesno } | Select-Object -First 1)[0]
    $problem = if (-not $attempt) {
        'l3_suite left no check-driver evidence of the session'
    } elseif ($attempt.timed_out) {
        'l3_suite timed out the E3D session'
    } elseif ($attempt.forced_after_done) {
        "E3D had not exited $graceSeconds s after L3-DONE and l3_suite killed it (tail markers reached: $($attempt.tail_markers))"
    } elseif (-not $exit) {
        "E3D exited but wrote no reason-15 exit session after its SAVEWORK session $saveSesno"
    } else {
        $null
    }
    [pscustomobject]@{
        exit_session = $(if ($exit) { [int]$exit.sesno } else { $null })
        exit_runum = $(if ($exit) { [int]$exit.tail.runum } else { $null })
        forced = [bool]($attempt -and $attempt.forced_after_done)
        tail_markers = $(if ($attempt) { [int]$attempt.tail_markers } else { $null })
        problem = $problem
    }
}

function Invoke-E3dHalf([string]$name, [string]$dir, [string]$db, [int]$preRunSes, [string]$macroPath, [string]$caseLog) {
    $session = $null
    foreach ($attempt in 1..3) {
        $out = Join-Path $dir "driver-$attempt"
        New-Item -ItemType Directory -Force $out | Out-Null
        $driverArgs = @('--check-driver', $macroPath, '--project-dir', $projectCopy, '--output', $out, '--target-db-file', $db, '--aios-project', 'e3dio-parity-gate')
        $previous = $env:L3_ALLOW_EXISTING_E3D_SESSION
        $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
        # l3_suite's wrapper QUITs after L3-DONE and kills E3D once E3D_MCP_DONE_GRACE_SECS
        # (5 s by default) pass; E3D can take longer to write its exit session.
        $previousGrace = $env:E3D_MCP_DONE_GRACE_SECS
        $env:E3D_MCP_DONE_GRACE_SECS = [string]$QuitGraceSeconds
        Push-Location $GenModel
        $prevEap = $ErrorActionPreference
        try {
            # The shadow install dies dirty during DLL_PROCESS_DETACH and says so on
            # stderr; the database is the verdict (parity_gate.ps1).
            $ErrorActionPreference = 'Continue'
            & $L3Exe @driverArgs 2>&1 | Out-File -FilePath (Join-Path $out 'l3_suite.stdout.txt')
        } finally {
            $ErrorActionPreference = $prevEap
            Pop-Location
            if ($null -eq $previous) { Remove-Item Env:\L3_ALLOW_EXISTING_E3D_SESSION -ErrorAction SilentlyContinue } else { $env:L3_ALLOW_EXISTING_E3D_SESSION = $previous }
            if ($null -eq $previousGrace) { Remove-Item Env:\E3D_MCP_DONE_GRACE_SECS -ErrorAction SilentlyContinue } else { $env:E3D_MCP_DONE_GRACE_SECS = $previousGrace }
        }
        $newest = Get-NewestSession $db
        if ($newest -and $newest.sesno -gt $preRunSes) { $session = $newest; break }
        # A logged PML error is an answer, not flake: retrying cannot change it.
        if ((Test-Path $caseLog) -and ((Get-Content $caseLog -Raw) -match 'PARITY-MATRIX-(ERROR|SAVE-ERROR|SAVED)')) { break }
        Write-Output "     ($($name) attempt $($attempt): no session newer than $preRunSes - retrying)"
    }
    $errors = @(if (Test-Path $caseLog) { Get-Content $caseLog | Where-Object { $_ -match 'PARITY-MATRIX-(ERROR|SAVE-ERROR)' } })
    if ($errors) { throw ('E3D reported: ' + ($errors -join ' | ')) }
    if (-not $session) { throw "E3D wrote no session newer than $preRunSes after 3 attempts; see $dir" }
    $evidencePath = Join-Path $out 'check-driver-evidence.json'
    $evidence = if (Test-Path -LiteralPath $evidencePath) { Get-Content -LiteralPath $evidencePath -Raw | ConvertFrom-Json } else { $null }
    [pscustomobject]@{ session = $session; shutdown = (Get-ShutdownVerdict $evidence (Get-Sessions $db) ([int]$session.sesno) $QuitGraceSeconds) }
}

# 5. session-diff and its verdict. Exit 1 is an unexempted difference; 2 a comparison
# that could not be made.
function Invoke-Diff($row, [string]$caseE3d, [string]$caseIo, [string]$dir) {
    $diff = Invoke-Native { & $descriptor session-diff --input-a $caseE3d --session-a $row.e3d_session --input-b $caseIo --session-b $row.e3dio_session --page0 --content --exempt-file $ExemptFile }
    $row.diff = Join-Path $dir 'diff.json'
    [IO.File]::WriteAllText($row.diff, $diff.Output, $utf8)
    if ($diff.ExitCode -notin 0, 1) { throw "session-diff could not compare the two sessions (exit $($diff.ExitCode)): $($diff.Output.Trim())" }
    $report = $diff.Output | ConvertFrom-Json
    $row.scopes = [ordered]@{}
    foreach ($scope in $scopes) { $row.scopes[$scope] = [ordered]@{ diffs = [int]$report.summary.scopes.$scope.diffs; unexempted = [int]$report.summary.scopes.$scope.unexempted } }
    $row.unexempted = @(
        foreach ($scope in @('elements', 'record', 'table')) { foreach ($d in @($report.content.$scope.diffs | Where-Object { $_ -and -not $_.exempt })) { "$($scope): " + ($d | ConvertTo-Json -Depth 6 -Compress) } }
        foreach ($scope in @('session', 'page0')) { foreach ($w in @($report.$scope.unexempted)) { if ($null -ne $w) { "$($scope): word $w" } } }
        foreach ($w in @($report.content.page1.unexempted)) { if ($null -ne $w) { "page1: word $w" } }
        if ($report.content.base.unexempted_count) { "base: pages $($report.content.base.first_unexempted_pages -join ', ') differ between the two copies" }
    )
    # What the comparator names as the two writers' known ways apart, not as a failure.
    $row.classified = @(
        foreach ($claim in @($report.content.base.writer_claims)) { if ($claim) { "base_writer_claim: page $($claim.page) $($claim.kind) (" + (@($claim.words | ForEach-Object { "word $($_.word) $($_.a)/$($_.b)" }) -join ', ') + ')' } }
        foreach ($root in @($report.session.table_root_page)) { if ($root) { "table_root_page: session word $($root.word) roots $($root.table)" } }
    )
    $row.result = if ($diff.ExitCode -eq 0) { 'PASS' } else { 'FAIL' }
}

$results = @()
foreach ($caseDir in $caseDirs) {
    $name = $caseDir.Name
    $dir = Join-Path $Scratch $name
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $row = [ordered]@{ case = $name; result = 'ERROR'; seconds = $null; e3d_session = $null; e3dio_session = $null; e3d_shutdown = $null; scopes = $null; unexempted = @(); classified = @(); diff = $null; error = $null }
    Write-Output "=== $name"
    try {
        if ($RediffOnly) {
            # The saved copies are only read; the diff goes to $dir.
            $source = Join-Path $RediffOnly $name
            $caseE3d = Join-Path $source 'e3d_db'
            $caseIo = Join-Path $source 'e3dio_db'
            New-Item -ItemType Directory -Force $dir | Out-Null
            $saved = @($savedRows | Where-Object case -eq $name)[0]
            $row.e3d_session = if ($saved -and $saved.e3d_session) { [int]$saved.e3d_session } else { [int](Get-NewestSession $caseE3d).sesno }
            $row.e3dio_session = if ($saved -and $saved.e3dio_session) { [int]$saved.e3dio_session } else { [int](Get-NewestSession $caseIo).sesno }
            if ($saved -and $saved.result -eq 'INVALID') { $row.result = 'INVALID'; $row.error = [string]$saved.error; $row.e3d_shutdown = $saved.e3d_shutdown }
        } else {
            if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
            New-Item -ItemType Directory -Force $dir | Out-Null
            $caseE3d = Join-Path $dir 'e3d_db'
            $caseIo = Join-Path $dir 'e3dio_db'
            $e3dWork = if ($StandIn) { $caseE3d } else { Join-Path $projectCopy $DbRelative }

            # 1. One start for both sides, setup session included.
            Copy-Item -LiteralPath $sourceDb $e3dWork -Force
            if ((Get-FileHash -LiteralPath $e3dWork).Hash -ne $sourceHash) { throw 'the reset copy differs from the frozen sample' }
            $catArgs = @()
            $catalogueList = Join-Path $caseDir.FullName 'catalogues.txt'
            if (Test-Path -LiteralPath $catalogueList) {
                foreach ($line in Get-Content -LiteralPath $catalogueList) {
                    $entry = ($line -replace '#.*$', '').Trim()
                    if (-not $entry) { continue }
                    $catalogue = Join-Path $Project $entry
                    if (-not (Test-Path -LiteralPath $catalogue)) { throw "$name/catalogues.txt: missing $catalogue" }
                    $catArgs += @('--catalogue', $catalogue)
                }
            }
            $fill = @{}
            $setup = Join-Path $caseDir.FullName 'setup.json'
            if (Test-Path -LiteralPath $setup) {
                $setupReport = Join-Path $dir 'setup.report.json'
                # setup.json builds the shared starting database: --spatial skip still writes SPAMAP for confirmed nouns like BOX while allowing unconfirmed-flag fixtures like FIXING; compared ops.json stays on strict --spatial require.
                # The catalogues go to the setup too, so a branch tree it builds gets
                # the tube and head entries E3D would have given it.
                Invoke-Apply $e3dWork $setup $setupReport (@('--spatial', 'skip', '--user', 'e3dio', '--comment', "parity setup $name") + $catArgs)
                $minted = @(([IO.File]::ReadAllText($setupReport, $utf8) | ConvertFrom-Json).ops | ForEach-Object { $_.refno })
                for ($i = 0; $i -lt $minted.Count; $i++) { $fill["SETUP$i"] = [string]$minted[$i] }
            }
            Copy-Item -LiteralPath $e3dWork $caseIo -Force
            if ((Get-FileHash -LiteralPath $caseIo).Hash -ne (Get-FileHash -LiteralPath $e3dWork).Hash) { throw 'the two copies differ before the run' }
            $preRunSes = (Get-NewestSession $e3dWork).sesno

            $ops = Join-Path $dir 'ops.json'
            [IO.File]::WriteAllText($ops, (Expand-Placeholders (Get-Content -LiteralPath (Join-Path $caseDir.FullName 'ops.json') -Raw) $fill "$name/ops.json"), $utf8)
            $pml = Expand-Placeholders (Get-Content -LiteralPath (Join-Path $caseDir.FullName 'e3d.pml') -Raw) $fill "$name/e3d.pml"
            $pmlLines = @($pml -split '\r?\n')
            $body = for ($i = 0; $i -lt $pmlLines.Count; $i++) {
                $line = $pmlLines[$i].Trim()
                if (-not $line -or $line.StartsWith('--')) { continue }
                $line
                'handle any'
                ('  $P PARITY-MATRIX-ERROR line ' + ($i + 1) + ' $!!error.text')
                'endhandle'
            }
            if (-not $body) { throw "$name/e3d.pml has no command line" }
            $macroPath = Join-Path $dir 'e3d_macro.mac'
            $caseLog = Join-Path $dir 'e3d_pml.log'
            $macro = $macroTemplate.Replace('{{CASELOG}}', (& $forward $caseLog)).Replace('{{MACROLOG}}', (& $forward ([IO.Path]::ChangeExtension($macroPath, '.log'))))
            $macro = $macro.Replace('{{NAME}}', $name).Replace('{{BODY}}', ($body -join [Environment]::NewLine))
            Set-Content -Path $macroPath -Value $macro -Encoding ASCII

            # 2. A case whose ops e3d-io refuses never reaches E3D.
            Invoke-Apply $caseIo $ops (Join-Path $dir 'dry-run.report.json') (@('--dry-run') + $catArgs)

            # 3. E3D's half first: e3d-io writes the USER and comment E3D recorded.
            if ($StandIn) {
                $standInOps = Join-Path $caseDir.FullName 'standin.json'
                if (-not (Test-Path -LiteralPath $standInOps)) { $standInOps = Join-Path $caseDir.FullName 'ops.json' }
                $standInRendered = Join-Path $dir 'standin.json'
                [IO.File]::WriteAllText($standInRendered, (Expand-Placeholders (Get-Content -LiteralPath $standInOps -Raw) $fill "$name/standin.json"), $utf8)
                Invoke-Apply $e3dWork $standInRendered (Join-Path $dir 'standin.report.json') @('--user', 'standin', '--comment', "parity stand-in $name")
                $e3dSes = Get-NewestSession $e3dWork
            } else {
                $half = Invoke-E3dHalf $name $dir $e3dWork $preRunSes $macroPath $caseLog
                $e3dSes = $half.session
                $row.e3d_shutdown = $half.shutdown
                Copy-Item -LiteralPath $e3dWork $caseE3d -Force
                if ($half.shutdown.problem) {
                    $row.result = 'INVALID'
                    $row.error = "invalid run, not compared: $($half.shutdown.problem)"
                } else {
                    Write-Output "    E3D quit cleanly: exit session $($half.shutdown.exit_session) (reason 15, runum $($half.shutdown.exit_runum)), tail markers $($half.shutdown.tail_markers)"
                }
            }
            $row.e3d_session = [int]$e3dSes.sesno

            # 4. e3d-io's half.
            if ($row.result -ne 'INVALID') {
                Invoke-Apply $caseIo $ops (Join-Path $dir 'apply.report.json') (@('--user', [string]$e3dSes.user, '--comment', [string]$e3dSes.comment) + $catArgs)
                $row.e3dio_session = [int](Get-NewestSession $caseIo).sesno
            }

        }
        if ($row.result -ne 'INVALID') { Invoke-Diff $row $caseE3d $caseIo $dir }
    } catch {
        $row.error = $_.Exception.Message
    }
    $row.seconds = [Math]::Round($timer.Elapsed.TotalSeconds, 1)
    Write-Output "    $($row.result) in $($row.seconds) s$(if ($row.error) { ': ' + $row.error })"
    $results += [pscustomobject]$row
}

$sourceAfter = if ($RediffOnly) { $null } else { (Get-FileHash -LiteralPath $sourceDb).Hash }
$summary = [ordered]@{
    schema = 'e3dio-parity-matrix/v1'
    mode = $(if ($RediffOnly) { 'rediff' } elseif ($StandIn) { 'standin' } else { 'live' })
    cases_dir = $(if ($RediffOnly) { $RediffOnly } else { $Cases })
    source = $(if ($RediffOnly) { $null } else { $sourceDb })
    source_sha256_before = $sourceHash
    source_sha256_after = $sourceAfter
    finished_at = [DateTimeOffset]::Now.ToString('o')
    cases = $results
}
[IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 8), $utf8)

Write-Output ''
Write-Output (('{0,-16} {1,-6} {2,8}' -f 'case', 'result', 'seconds') + (($scopes | ForEach-Object { ' {0,9}' -f $_ }) -join ''))
foreach ($row in $results) {
    $cells = foreach ($scope in $scopes) { ' {0,9}' -f $(if ($row.scopes) { "$($row.scopes[$scope].diffs)/$($row.scopes[$scope].unexempted)" } else { '-' }) }
    Write-Output (('{0,-16} {1,-6} {2,8}' -f $row.case, $row.result, $row.seconds) + ($cells -join ''))
}
Write-Output '(each scope: differences/unexempted)'
foreach ($row in @($results | Where-Object { $_.result -ne 'PASS' })) {
    Write-Output "--- $($row.case) $($row.result)$(if ($row.error) { ': ' + $row.error })"
    foreach ($line in $row.unexempted) { Write-Output "  $line" }
}
foreach ($row in @($results | Where-Object { $_.classified })) {
    Write-Output "--- $($row.case) classified, not failed"
    foreach ($line in $row.classified) { Write-Output "  $line" }
}
Write-Output "results: $(Join-Path $Scratch 'results.json')"
if ($sourceAfter -ne $sourceHash) { throw "the frozen sample $sourceDb changed during the run: $sourceHash -> $sourceAfter" }
if (@($results | Where-Object result -eq 'FAIL').Count) { exit 1 }
if (@($results | Where-Object { $_.result -in 'ERROR', 'INVALID' }).Count) { exit 2 }
exit 0
