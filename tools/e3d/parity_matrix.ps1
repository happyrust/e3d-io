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
    expect.json optional: {"refused": {"e3d": <regex>, "e3dio": <regex>}} marks an
                operation E3D refuses. The case is REFUSED (a pass) when e3d-io's dry-run
                fails matching "e3dio", E3D logs a PML error matching "e3d" and writes no
                session; e3d-io accepting it, or E3D saving it, is an ERROR.
  A family directory may hold family.json, whose keys stand in for parameters not given on
  the command line: project (a project directory beside -Project's), project_code, db
  (-DbRelative), mdb, login and macro_encoding. -MacroEncoding is how the macro file is
  written: E3D reads a macro as UTF-8 only when it starts with a BOM (utf8bom) and decodes
  each byte of one without a BOM as a character of its own; l3_suite cannot read a GBK one;
  ascii refuses any non-ASCII text (docs/evidence/2026-12-06-a8-text.md).
  A project other than AMS runs through gen-model's run_ams_c_entrymacro.bat in l3_suite's
  wrapper (L3-ALIVE, the macro, L3-DONE, QUIT), as format0_gate.ps1 does, because
  l3_suite --check-driver insists on the AMS layout; its system and comms databases are
  reset with the database before each case.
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
  Each case row records its artifacts directory for both databases, the macro, logs,
  reports and diff. The first run uses $Scratch\<case>\ and reruns use run-<id>\ under it.
  Writes $Scratch\results.json and prints one row per case. Exit 0 when every case passed,
  1 when any failed, 2 when none failed but one could not be judged (ERROR or INVALID).

  -StandIn runs without E3D: its half is e3d-write apply of the case's standin.json (or
  ops.json) under the user 'standin', with the same catalogue mounts as the compared apply.
  This checks the runner, setup, diff and verdicts offline, not parity with a live E3D.

  -RediffOnly <dir> runs step 5 alone on the outputs of an earlier run. Each case's
  e3d_db and e3dio_db are compared again with the current e3d-descriptor, at the
  sessions <dir>\results.json recorded (or each copy's newest). The copies are only read;
  diff.json and results.json go to $Scratch. No E3D and no frozen sample are needed.

  $Project is only read.

.EXAMPLE
  pwsh -File tools/e3d/parity_matrix.ps1
  pwsh -File tools/e3d/parity_matrix.ps1 -Only new-box,rename
  pwsh -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/text/format0 -Scratch D:\e3dio-parity-text0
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
    [string]$ExemptFile = (Join-Path $PSScriptRoot 'parity_exempt.tsv'),
    [ValidateSet('ascii', 'utf8', 'utf8bom', 'gbk')]
    [string]$MacroEncoding = 'ascii',
    [string]$ProjectCode = 'AMS',
    [string]$Mdb = '/ALL',
    [string]$Login = 'SYSTEM/XXXXXX',
    [int]$TimeoutSeconds = 300
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'write_output.ps1')
# A family directory may carry family.json: the project, database, MDB and macro encoding its
# cases run on. A parameter given on the command line wins over the file.
$familyFile = Join-Path $Cases 'family.json'
if (-not $RediffOnly -and (Test-Path -LiteralPath $familyFile)) {
    $family = [IO.File]::ReadAllText($familyFile) | ConvertFrom-Json
    $fromFamily = [ordered]@{ project = 'Project'; project_code = 'ProjectCode'; db = 'DbRelative'; mdb = 'Mdb'; login = 'Login'; macro_encoding = 'MacroEncoding' }
    foreach ($key in $fromFamily.Keys) {
        $param = $fromFamily[$key]
        $value = $family.$key
        if ($null -eq $value -or $PSBoundParameters.ContainsKey($param)) { continue }
        # 'project' names a project directory beside the default one, under the samples root.
        if ($key -eq 'project') { $value = Join-Path (Split-Path $Project -Parent) $value }
        if ($key -eq 'macro_encoding' -and $value -notin 'ascii', 'utf8', 'utf8bom', 'gbk') { throw "$familyFile macro_encoding '$value' is not ascii, utf8, utf8bom or gbk" }
        Set-Variable -Name $param -Value ([string]$value)
    }
}
# l3_suite --check-driver insists on the AMS layout; any other project goes through the
# launcher behind it (format0_gate.ps1 does the same).
$viaLauncher = $ProjectCode -ne 'AMS'
$codeLower = $ProjectCode.ToLowerInvariant()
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
    $launcher = Join-Path $GenModel 'scripts\e3d\run_ams_c_entrymacro.bat'
    foreach ($required in @($GenModel, $(if ($viaLauncher) { $launcher } else { $L3Exe }), (Join-Path $env:L3_E3D_INSTALL_DIR 'des.exe'))) {
        if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
    }
    if ($viaLauncher) {
        # The launcher binds projects_dir to $Scratch, so E3D opens the copy only if the
        # project's evars roots every folder at %projects_dir%.
        $evars = Join-Path $Project "evars$(Split-Path $Project -Leaf).bat"
        if (-not (Test-Path -LiteralPath $evars)) { throw "missing: $evars" }
        $outside = @(foreach ($line in Get-Content -LiteralPath $evars) {
            if ($line -notmatch '^\s*set\s+"?\w+=([^"]*)') { continue }
            $value = $Matches[1]
            if ($value -match '[\\/:]' -and $value -notmatch '^%projects_dir%') { $line.Trim() }
        })
        if ($outside) { throw "$evars sets a folder outside %projects_dir%, so E3D would open the original project: $($outside -join ' | ')" }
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
    $savedResults = Join-Path $RediffOnly 'results.json'
    $savedRows = @(if (Test-Path -LiteralPath $savedResults) { (Get-Content -LiteralPath $savedResults -Raw | ConvertFrom-Json).cases })
    $caseDirs = @(foreach ($folder in Get-ChildItem -LiteralPath $RediffOnly -Directory | Sort-Object Name) {
        if ($Only -and $Only -notcontains $folder.Name) { continue }
        $saved = @($savedRows | Where-Object case -eq $folder.Name)[0]
        if ($savedRows.Count -and -not $saved) { continue }
        $source = $folder.FullName
        # A saved run may have been moved. Only accept its generated subdirectory name.
        if ($saved.artifacts) {
            $leaf = Split-Path $saved.artifacts -Leaf
            if ($leaf -ne $folder.Name) {
                if ($leaf -notmatch '^run-[0-9a-f]{32}$') { throw "Invalid saved run for $($folder.Name)" }
                $source = Join-Path $source $leaf
            }
        }
        if ((Test-Path -LiteralPath (Join-Path $source 'e3d_db') -PathType Leaf) -and (Test-Path -LiteralPath (Join-Path $source 'e3dio_db') -PathType Leaf)) {
            [pscustomobject]@{ Name = $folder.Name; FullName = $source; Saved = $saved }
        } elseif ($saved) { throw "Missing saved database pair in $source" }
    })
    if (-not $caseDirs) { throw "no case directory with an e3d_db and an e3dio_db under $RediffOnly$(if ($Only) { ' named ' + ($Only -join ', ') })" }
} else {
    $caseDirs = @(Get-ChildItem -LiteralPath $Cases -Directory | Where-Object { (Test-Path -LiteralPath (Join-Path $_.FullName 'ops.json')) -and (-not $Only -or $Only -contains $_.Name) } | Sort-Object Name)
    if (-not $caseDirs) { throw "no case directory with an ops.json under $Cases$(if ($Only) { ' named ' + ($Only -join ', ') })" }
}

if (-not $StandIn -and -not $RediffOnly -and -not (Test-Path (Join-Path $projectCopy "$($codeLower)000\$($codeLower)sys"))) {
    New-Item -ItemType Directory -Force $projectCopy | Out-Null
    robocopy $Project $projectCopy /E /XD "$($codeLower)pic" "$($codeLower)drg" /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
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

function Write-Macro([string]$path, [string]$text) {
    if ($MacroEncoding -eq 'ascii' -and $text -match '[^\x00-\x7F]') { throw "the macro holds non-ASCII text ('$($Matches[0])'); give -MacroEncoding" }
    $encoding = switch ($MacroEncoding) {
        'ascii' { [Text.Encoding]::ASCII }
        'utf8' { $utf8 }
        'utf8bom' { [Text.UTF8Encoding]::new($true) }
        'gbk' { [Text.Encoding]::GetEncoding(936) }
    }
    # Set-Content ended the file with a newline; E3D may skip an unterminated last line.
    [IO.File]::WriteAllText($path, $text + [Environment]::NewLine, $encoding)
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

# One E3D session through the launcher behind l3_suite, in the wrapper l3_suite writes
# (L3-ALIVE, the macro, L3-DONE, QUIT), for a project l3_suite cannot open.
function Invoke-LauncherSession([string]$macroPath, [string]$out) {
    $alive = Join-Path $out 'alive.log'
    $done = Join-Path $out 'done.log'
    $wrapper = Join-Path $out 'wrapper.mac'
    $lines = @("ALPHA LOG `"$(& $forward $alive)`" OVER", '$P L3-ALIVE', 'ALPHA LOG END', "`$M `"$(& $forward $macroPath)`"", "ALPHA LOG `"$(& $forward $done)`" OVER", '$P L3-DONE', 'ALPHA LOG END', 'QUIT')
    [IO.File]::WriteAllText($wrapper, ($lines -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)
    $leaf = Split-Path $projectCopy -Leaf
    $driverEnv = [ordered]@{
        L3_E3D_PROJECTS_DIR    = $Scratch
        L3_E3D_PROJECT_NAME    = $leaf
        L3_E3D_PROJECT_EVAR    = (Join-Path $projectCopy "evars$leaf.bat")
        L3_E3D_PROJECT         = $ProjectCode
        L3_E3D_LOGIN           = $Login
        L3_E3D_MDB             = $Mdb
        L3_E3D_TIMEOUT_SECONDS = [string]$TimeoutSeconds
        L3_E3D_PID_FILE        = (Join-Path $out 'e3d.pid')
    }
    $saved = @{}
    foreach ($key in $driverEnv.Keys) {
        $saved[$key] = [Environment]::GetEnvironmentVariable($key)
        [Environment]::SetEnvironmentVariable($key, $driverEnv[$key])
    }
    $prevEap = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        $run = Invoke-Native { cmd /d /c $launcher (& $forward $wrapper) }
    } finally {
        $ErrorActionPreference = $prevEap
        foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key]) }
    }
    [IO.File]::WriteAllText((Join-Path $out 'launcher.stdout.txt'), [string]$run.Output, $utf8)
    [pscustomobject]@{
        exit_code = $run.ExitCode
        alive = [bool]((Test-Path -LiteralPath $alive) -and ((Get-Content -LiteralPath $alive -Raw) -match 'L3-ALIVE'))
        done = [bool]((Test-Path -LiteralPath $done) -and ((Get-Content -LiteralPath $done -Raw) -match 'L3-DONE'))
    }
}

# The launcher's counterpart of Get-ShutdownVerdict: it leaves no check-driver evidence, so the
# markers, its exit code (124 is its timeout kill, 1 a non-zero des.exe exit) and the database
# decide. E3D writes its reason-15 exit session only into a database whose history has one:
# none of TES023's 18 sessions is one, and E3D left it after a clean exit 0 without writing one.
function Get-LauncherShutdownVerdict($launch, $sessions, [int]$saveSesno, [int]$baseSesno) {
    $exit = @($sessions | Where-Object { $_ -and $_.tail.reason -eq 15 -and [int]$_.sesno -gt $saveSesno } | Sort-Object { [int]$_.sesno } | Select-Object -First 1)[0]
    $writesExitSession = [bool]@($sessions | Where-Object { $_ -and $_.tail.reason -eq 15 -and [int]$_.sesno -le $baseSesno }).Count
    $problem = if (-not $launch) {
        'the launcher was never run'
    } elseif ($launch.exit_code -eq 124) {
        "the launcher killed E3D after $TimeoutSeconds s"
    } elseif (-not $launch.alive) {
        'E3D never reached its command loop (no L3-ALIVE)'
    } elseif (-not $launch.done) {
        'E3D did not run the macro through (no L3-DONE)'
    } elseif ($launch.exit_code -ne 0) {
        "E3D exited with a non-zero code (launcher exit $($launch.exit_code))"
    } elseif ($writesExitSession -and -not $exit) {
        "E3D exited but wrote no reason-15 exit session after session $saveSesno"
    } else {
        $null
    }
    [pscustomobject]@{
        exit_session = $(if ($exit) { [int]$exit.sesno } else { $null })
        exit_runum = $(if ($exit) { [int]$exit.tail.runum } else { $null })
        writes_exit_session = $writesExitSession
        forced = [bool]($launch -and $launch.exit_code -eq 124)
        tail_markers = $null
        launcher_exit = $(if ($launch) { $launch.exit_code } else { $null })
        problem = $problem
    }
}

# E3D's half. With -ExpectRefusal a logged PML error and a missing session are the expected
# answer, returned rather than thrown.
function Invoke-E3dHalf([string]$name, [string]$dir, [string]$db, [int]$preRunSes, [string]$macroPath, [string]$caseLog, [bool]$ExpectRefusal = $false) {
    $session = $null
    $launch = $null
    foreach ($attempt in 1..3) {
        $out = Join-Path $dir "driver-$attempt"
        New-Item -ItemType Directory -Force $out | Out-Null
        if ($viaLauncher) {
            $launch = Invoke-LauncherSession $macroPath $out
        } else {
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
        }
        $newest = Get-NewestSession $db
        if ($newest -and $newest.sesno -gt $preRunSes) { $session = $newest; break }
        # A logged PML error is an answer, not flake: retrying cannot change it.
        if ((Test-Path $caseLog) -and ((Get-Content $caseLog -Raw) -match 'PARITY-MATRIX-(ERROR|SAVE-ERROR|SAVED)')) { break }
        # Write-Host: anything written to the output stream would become part of the return value.
        Write-Host "     ($($name) attempt $($attempt): no session newer than $preRunSes - retrying)"
    }
    $errors = @(if (Test-Path $caseLog) { Get-Content $caseLog | Where-Object { $_ -match 'PARITY-MATRIX-(ERROR|SAVE-ERROR)' } })
    if (-not $ExpectRefusal) {
        if ($errors) { throw ('E3D reported: ' + ($errors -join ' | ')) }
        if (-not $session) { throw "E3D wrote no session newer than $preRunSes after 3 attempts; see $dir" }
    }
    $saveSesno = if ($session) { [int]$session.sesno } else { $preRunSes }
    $shutdown = if ($viaLauncher) {
        Get-LauncherShutdownVerdict $launch (Get-Sessions $db) $saveSesno $preRunSes
    } else {
        $evidencePath = Join-Path $out 'check-driver-evidence.json'
        $evidence = if (Test-Path -LiteralPath $evidencePath) { Get-Content -LiteralPath $evidencePath -Raw | ConvertFrom-Json } else { $null }
        Get-ShutdownVerdict $evidence (Get-Sessions $db) $saveSesno $QuitGraceSeconds
    }
    [pscustomobject]@{ session = $session; shutdown = $shutdown; errors = $errors }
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
    $row = [ordered]@{ case = $name; result = 'ERROR'; seconds = $null; e3d_session = $null; e3dio_session = $null; e3d_shutdown = $null; scopes = $null; unexempted = @(); classified = @(); refused = $null; diff = $null; error = $null }
    Write-Output "=== $name"
    $refusal = $null
    $e3dioRefusal = $null
    try {
        $dir = New-E3dRunDirectory $dir
        $row.artifacts = $dir
        if ($RediffOnly) {
            # The saved copies are only read; the diff goes to $dir.
            $source = $caseDir.FullName
            $caseE3d = Join-Path $source 'e3d_db'
            $caseIo = Join-Path $source 'e3dio_db'
            $saved = $caseDir.Saved
            $row.e3d_session = if ($saved -and $saved.e3d_session) { [int]$saved.e3d_session } else { [int](Get-NewestSession $caseE3d).sesno }
            $row.e3dio_session = if ($saved -and $saved.e3dio_session) { [int]$saved.e3dio_session } else { [int](Get-NewestSession $caseIo).sesno }
            if ($saved -and $saved.result -eq 'INVALID') { $row.result = 'INVALID'; $row.error = [string]$saved.error; $row.e3d_shutdown = $saved.e3d_shutdown }
        } else {
            $caseE3d = Join-Path $dir 'e3d_db'
            $caseIo = Join-Path $dir 'e3dio_db'
            $e3dWork = if ($StandIn) { $caseE3d } else { Join-Path $projectCopy $DbRelative }

            # expect.json: {"refused": {"e3d": regex, "e3dio": regex}} marks an operation E3D
            # refuses; the case passes as REFUSED only if e3d-io refuses it too.
            $expectFile = Join-Path $caseDir.FullName 'expect.json'
            $refusal = if (Test-Path -LiteralPath $expectFile) { ([IO.File]::ReadAllText($expectFile, $utf8) | ConvertFrom-Json).refused } else { $null }
            if ($refusal -and (-not $refusal.e3d -or -not $refusal.e3dio)) { throw "$name/expect.json: refused needs both an e3d and an e3dio pattern" }

            # 1. One start for both sides, setup session included.
            Copy-Item -LiteralPath $sourceDb $e3dWork -Force
            if ((Get-FileHash -LiteralPath $e3dWork).Hash -ne $sourceHash) { throw 'the reset copy differs from the frozen sample' }
            if ($viaLauncher -and -not $StandIn) {
                # The system and comms databases E3D's last session wrote go back too.
                $dbFolder = Split-Path $DbRelative -Parent
                foreach ($relative in @((Join-Path $dbFolder "$($codeLower)sys"), (Join-Path $dbFolder "$($codeLower)com"))) {
                    Copy-Item -LiteralPath (Join-Path $Project $relative) (Join-Path $projectCopy $relative) -Force
                }
            }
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
            [IO.File]::WriteAllText($ops, (Expand-Placeholders ([IO.File]::ReadAllText((Join-Path $caseDir.FullName 'ops.json'), $utf8)) $fill "$name/ops.json"), $utf8)
            $pml = Expand-Placeholders ([IO.File]::ReadAllText((Join-Path $caseDir.FullName 'e3d.pml'), $utf8)) $fill "$name/e3d.pml"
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
            Write-Macro $macroPath $macro

            # 2. A case whose ops e3d-io refuses never reaches E3D, unless E3D is to refuse them too.
            if ($refusal) {
                $accepted = $false
                try {
                    Invoke-Apply $caseIo $ops (Join-Path $dir 'dry-run.report.json') (@('--dry-run') + $catArgs)
                    $accepted = $true
                } catch {
                    if ($_.Exception.Message -notmatch $refusal.e3dio) { throw "e3d-io refused, but not as expect.json says (/$($refusal.e3dio)/): $($_.Exception.Message)" }
                    $e3dioRefusal = $_.Exception.Message
                }
                if ($accepted) { throw 'e3d-io accepts an operation expect.json says E3D refuses' }
            } else {
                Invoke-Apply $caseIo $ops (Join-Path $dir 'dry-run.report.json') (@('--dry-run') + $catArgs)
            }

            # 3. E3D's half first: e3d-io writes the USER and comment E3D recorded.
            if ($refusal -and $StandIn) {
                $row.result = 'REFUSED'
                $row.refused = [ordered]@{ e3d = 'stand-in: not run'; e3dio = $e3dioRefusal }
            } elseif ($refusal) {
                $half = Invoke-E3dHalf $name $dir $e3dWork $preRunSes $macroPath $caseLog $true
                $row.e3d_shutdown = $half.shutdown
                Copy-Item -LiteralPath $e3dWork $caseE3d -Force
                $e3dRefusal = @($half.errors | Where-Object { $_ -match $refusal.e3d })
                if ($half.session) { throw "E3D wrote session $($half.session.sesno), but expect.json says it refuses the operation" }
                if (-not $e3dRefusal) { throw "E3D did not refuse as expect.json says (/$($refusal.e3d)/); it reported: $(if ($half.errors) { $half.errors -join ' | ' } else { 'nothing' })" }
                $row.refused = [ordered]@{ e3d = ($e3dRefusal -join ' | '); e3dio = $e3dioRefusal }
                if ($half.shutdown.problem) {
                    $row.result = 'INVALID'
                    $row.error = "invalid run: $($half.shutdown.problem)"
                } else {
                    $row.result = 'REFUSED'
                }
            } elseif ($StandIn) {
                $standInOps = Join-Path $caseDir.FullName 'standin.json'
                if (-not (Test-Path -LiteralPath $standInOps)) { $standInOps = Join-Path $caseDir.FullName 'ops.json' }
                $standInRendered = Join-Path $dir 'standin.json'
                [IO.File]::WriteAllText($standInRendered, (Expand-Placeholders ([IO.File]::ReadAllText($standInOps, $utf8)) $fill "$name/standin.json"), $utf8)
                Invoke-Apply $e3dWork $standInRendered (Join-Path $dir 'standin.report.json') (@('--user', 'standin', '--comment', "parity stand-in $name") + $catArgs)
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
                    if ($half.shutdown.exit_session) {
                        Write-Output "    E3D quit cleanly: exit session $($half.shutdown.exit_session) (reason 15, runum $($half.shutdown.exit_runum)), tail markers $($half.shutdown.tail_markers)"
                    } else {
                        Write-Output "    E3D quit cleanly: exit 0, and this database takes no reason-15 exit session"
                    }
                }
            }
            if (-not $refusal) { $row.e3d_session = [int]$e3dSes.sesno }

            # 4. e3d-io's half.
            if ($row.result -notin 'INVALID', 'REFUSED') {
                Invoke-Apply $caseIo $ops (Join-Path $dir 'apply.report.json') (@('--user', [string]$e3dSes.user, '--comment', [string]$e3dSes.comment) + $catArgs)
                $row.e3dio_session = [int](Get-NewestSession $caseIo).sesno
            }

        }
        if ($row.result -notin 'INVALID', 'REFUSED') { Invoke-Diff $row $caseE3d $caseIo $dir }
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
foreach ($row in @($results | Where-Object { $_.result -notin 'PASS', 'REFUSED' })) {
    Write-Output "--- $($row.case) $($row.result)$(if ($row.error) { ': ' + $row.error })"
    foreach ($line in $row.unexempted) { Write-Output "  $line" }
}
foreach ($row in @($results | Where-Object result -eq 'REFUSED')) {
    Write-Output "--- $($row.case) REFUSED by both, as expect.json says"
    Write-Output "  E3D:    $($row.refused.e3d)"
    Write-Output "  e3d-io: $($row.refused.e3dio)"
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
