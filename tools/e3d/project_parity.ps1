<#
.SYNOPSIS
  Project-level parity probe (docs/plans/2026-12-07-ams-project-write-branch-plan.md, stage 1,
  prototypes A/B/D): one operation on one or more databases, done by E3D 3.1 on one
  sandbox copy of the project and by e3d-write project-apply on another, then compared
  database by database with e3d-descriptor session-diff.

.DESCRIPTION
  -WaitForIdleSeconds optionally waits at each live check for other design sessions to exit.
  The default (0) refuses immediately. The script never closes another session.
  A case directory holds
    e3d.pml       what E3D runs before SAVEWORK; lines starting with -- are comments;
    project.json  {"target": "<owner refno>", "ops": { ...e3d-write project-apply ops... }};
    dbs.txt       the databases the operation writes, relative to the project, one per line;
                  # starts a comment.
    setup.json    optional project batch: materialize a common baseline, then bind the
                  insert refnos as {{SETUP0}}, ... in project.json, ops.json and e3d.pml.
    catalogues.txt optional expected catalogue files in the copied project (project-apply
                  resolves catalogues through the MDB, not explicit --catalogue flags).
    project.json may contain "ops_file": "ops.json" instead of "ops" for an ordered batch.
  -PrepareOnly uses only the io sandbox, exercises the real project-apply --dry-run against
  that baseline and exits. It does not run E3D, produce a session diff, or establish parity.
  -Bin selects existing e3d-write and e3d-descriptor executables for a pinned run.
  Use a new empty -Scratch (or one initialized by this version against the same sample).
  This script does not delete older results or trust populated, unmarked workspaces.
  The two sandboxes are copies of -Project under -Scratch\e3d and -Scratch\io, made once
  without the picture folders. Before each run the listed databases and the project's system
  and comms databases are copied back from -Project on both sides, so both start from the
  frozen sample. E3D runs through gen-model's run_ams_c_entrymacro.bat, as
  project_write_gate.ps1 does; e3d-io then runs under the USER and comment of E3D's session
  in the first listed database. project-apply gets -Scratch\io as its only root, so it
  cannot resolve the project anywhere else.
  Writes under -Scratch\<case>\ (run-<id>\ on reruns). With -PrepareOnly, add -PassThru
  to return this run's directory, resolved target, ops file and binaries for replay.
  A live run writes the macro, E3D's log, e3d-io's report and one diff_<db>.json per
  database, and prints one row per database. Exit 0 when every database compares equal,
  1 when one differs, 2 when the run could not be judged. -Project is only read; its
  listed databases are hashed before and after.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Case,
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$Scratch = 'D:\e3dio-project-parity',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$Runner = 'D:\work\plant-code\old\gen-model\scripts\e3d\run_ams_c_entrymacro.bat',
    [string]$ExemptFile = (Join-Path $PSScriptRoot 'parity_exempt.tsv'),
    [string]$ProjectCode = 'AMS',
    [string]$Mdb = '/ALL',
    [string]$Bin,
    [switch]$PrepareOnly,
    [string]$Login = 'SYSTEM/XXXXXX',
    [switch]$PassThru,
    [ValidateRange(0, 3600)][int]$WaitForIdleSeconds = 0
)
$ErrorActionPreference = 'Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message)"); exit 2 }
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')
. (Join-Path $PSScriptRoot 'project_runtime.ps1')
. (Join-Path $PSScriptRoot 'write_output.ps1')
if ($PassThru -and -not $PrepareOnly) { throw '-PassThru requires -PrepareOnly' }
$utf8 = [Text.UTF8Encoding]::new($false, $true)
function Confirm-Frozen {
    foreach ($relative in $frozen.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $Project $relative)).Hash -ne $frozen[$relative]) { throw "the frozen sample changed: $relative" }
    }
}

$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$caseDir = (Resolve-Path $Case).Path
$name = Split-Path $caseDir -Leaf
$leaf = Split-Path $Project -Leaf
$code = $ProjectCode.ToLowerInvariant()
$Project = (Resolve-Path -LiteralPath $Project).ProviderPath
$Scratch = [IO.Path]::GetFullPath($Scratch)
if ((Test-PathOverlap $Project $Scratch) -or (Test-PathOverlap $crate $Scratch)) { throw 'Scratch must be separate from the sample and checkout' }
Assert-NoReparse $Scratch
Assert-NoReparse $Project
$required = @($ExemptFile, (Join-Path $caseDir 'e3d.pml'), (Join-Path $caseDir 'project.json'), (Join-Path $caseDir 'dbs.txt'))
if (-not $PrepareOnly) {
    $required += $Runner
    Assert-ProjectWriteRuntime $InstallDir
    Wait-ProjectDesignIdle $WaitForIdleSeconds
}
foreach ($path in $required) { if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "missing: $path" } }
$dbs = @(Get-ProjectParityRelativePaths (Join-Path $caseDir 'dbs.txt'))
if (-not $dbs.Count) { throw 'dbs.txt lists no database' }
$catalogueList = Join-Path $caseDir 'catalogues.txt'
$catalogues = @(if (Test-Path -LiteralPath $catalogueList) { Get-ProjectParityRelativePaths $catalogueList })
foreach ($rel in ($dbs + $catalogues)) {
    if (-not (Test-Path -LiteralPath (Join-Path $Project $rel) -PathType Leaf)) { throw "missing fixture file in frozen sample: $rel" }
}
$marker = Join-Path $Scratch '.e3dio-project-parity'
Assert-NoReparse $marker
$owner = "project-parity-v1|$($ProjectCode.ToUpperInvariant())|$Project"
if (Test-Path -LiteralPath $marker -PathType Leaf) {
    if ([IO.File]::ReadAllText($marker) -cne $owner) { throw "Scratch belongs to a different sample: $Scratch" }
} else {
    if ((Test-Path -LiteralPath $Scratch) -and @(Get-ChildItem -LiteralPath $Scratch -Force | Select-Object -First 1).Count) {
        throw "Scratch is already populated and not owned by this harness; use a new directory: $Scratch"
    }
    $null = [IO.Directory]::CreateDirectory($Scratch)
    [IO.File]::WriteAllText($marker, $owner, $utf8)
}

# A repeat run can pin a single already-built pair of executables.
if ($Bin) {
    $Bin = (Resolve-Path -LiteralPath $Bin).ProviderPath
    $writer = Join-Path $Bin 'e3d-write.exe'
    $descriptor = Join-Path $Bin 'e3d-descriptor.exe'
    foreach ($exe in $writer, $descriptor) {
        if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing $exe" }
    }
} else {
    $manifest = Join-Path $crate 'Cargo.toml'
    $forgeExe = if (Get-Command forge.exe -ErrorAction SilentlyContinue) {
        'forge.exe'
    } elseif (Test-Path 'E:\Rust\.forge\bin\forge.exe') {
        'E:\Rust\.forge\bin\forge.exe'
    } else {
        $null
    }
    if ($forgeExe) {
        if (-not $env:FORGE_HOME -and (Test-Path 'E:\Rust\.forge')) { $env:FORGE_HOME = 'E:\Rust\.forge' }
        if (-not $env:FORGE_EXPERIMENTAL_WINDOWS) { $env:FORGE_EXPERIMENTAL_WINDOWS = '1' }
        if (-not $env:FORGE_CARGO -and (Test-Path 'D:\Rust\.cargo\bin\cargo.exe')) { $env:FORGE_CARGO = 'D:\Rust\.cargo\bin\cargo.exe' }
        if (-not $env:CARGO_SHARED_DEPS) { $env:CARGO_SHARED_DEPS = '1' }
        if (-not $env:CARGO_DEV_CRANELIFT) { $env:CARGO_DEV_CRANELIFT = '0' }
        if (-not $env:CARGO_PROFILE_RELEASE_PANIC) { $env:CARGO_PROFILE_RELEASE_PANIC = 'abort' }
        foreach ($dir in @('E:\Rust\.forge\bin', 'D:\LLVM\bin')) {
            if ((Test-Path $dir) -and -not (($env:PATH -split ';') -contains $dir)) { $env:PATH = "$dir;$env:PATH" }
        }
        & $forgeExe build --bin e3d-write --bin e3d-descriptor --manifest-path $manifest | Out-Host
        if ($LASTEXITCODE) { throw 'forge build failed' }
    } else {
        cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path $manifest | Out-Host
        if ($LASTEXITCODE) { throw 'cargo build failed' }
    }
    $cargoExe = if ($env:FORGE_CARGO -and (Test-Path $env:FORGE_CARGO)) { $env:FORGE_CARGO } else { 'cargo' }
    $targetDir = (& $cargoExe metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
    if ($LASTEXITCODE -or -not $targetDir) { throw 'Cannot locate the binaries just built from this worktree' }
    $writer = Join-Path $targetDir 'debug\e3d-write.exe'
    $descriptor = Join-Path $targetDir 'debug\e3d-descriptor.exe'
}

$out = Join-Path $Scratch $name
Assert-NoReparse $out
$out = New-E3dRunDirectory $out
$copies = @{}
[string[]]$sides = if ($PrepareOnly) { 'io' } else { 'e3d', 'io' }
foreach ($side in $sides) {
    $copy = Join-Path (Join-Path $Scratch $side) $leaf
    Assert-NoReparse $copy
    $ready = Join-Path (Join-Path $Scratch $side) '.copy-complete'
    Assert-NoReparse $ready
    if (Test-Path -LiteralPath $ready -PathType Leaf) {
        if ([IO.File]::ReadAllText($ready) -cne $owner) { throw "Copy belongs to a different sample: $copy" }
        if (-not (Test-Path -LiteralPath $copy -PathType Container)) { throw "Missing project copy: $copy" }
    } else {
        if (Test-Path -LiteralPath $copy) { throw "Refusing an incomplete copy. Use a new Scratch: $copy" }
        New-Item -ItemType Directory -Path $copy | Out-Null
        robocopy $Project $copy /E /XJ /XD "$($code)pic" "$($code)drg" /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "robocopy to $copy failed with $LASTEXITCODE" }
        [IO.File]::WriteAllText($ready, $owner, $utf8)
        if (-not $PassThru) { Write-Output "project copied to $copy" }
    }
    $copies[$side] = $copy
}
$frozen = @{}
$folder = Split-Path $dbs[0] -Parent
foreach ($relative in ($dbs + @((Join-Path $folder "$($code)sys"), (Join-Path $folder "$($code)com")))) {
    $source = Join-Path $Project $relative
    $frozen[$relative] = (Get-FileHash -LiteralPath $source).Hash
    foreach ($side in $sides) {
        $dest = Join-Path $copies[$side] $relative
        Copy-ProjectParityDatabase $source $dest $frozen[$relative]
    }
}

$ioRoot = Join-Path $Scratch 'io'
$schema = Join-Path $crate 'schema\e3d31'
$primary = Join-Path $copies.io $dbs[0]
foreach ($relative in $catalogues) {
    if (-not (Test-Path -LiteralPath (Join-Path $copies.io $relative) -PathType Leaf)) { throw "missing catalogue in sandbox: $relative" }
}
function Assert-Primary($report) {
    if (-not $report.primary_path -or [IO.Path]::GetFullPath(([string]$report.primary_path -replace '^\\\\\?\\','')) -ine [IO.Path]::GetFullPath($primary)) {
        throw 'project-apply did not route to the first listed database inside the IO sandbox'
    }
}
$fill = @{}
$setup = Join-Path $caseDir 'setup.json'
if (Test-Path -LiteralPath $setup) {
    # Apply the fixture exactly once; the live side receives the same starting bytes,
    # including the setup session and minted ids, not an independent recreation.
    # Check where the project resolver would write before committing fixture setup.
    $probePath = Join-Path $out 'setup.dry-run.json'
    & $writer project-apply --root $ioRoot --project $ProjectCode --mdb $Mdb --schema $schema --ops $setup --spatial skip --dry-run --user e3dio --comment "parity setup $name" --report $probePath *> (Join-Path $out 'setup.dry-run.txt')
    if ($LASTEXITCODE) { throw "project fixture preflight failed (exit $LASTEXITCODE); see $out\setup.dry-run.txt" }
    $probe = [IO.File]::ReadAllText($probePath) | ConvertFrom-Json
    Assert-Primary $probe
    if ($probe.dry_run -ne $true -or $probe.error) { throw 'invalid setup preflight' }
    $reportPath = Join-Path $out 'setup.report.json'
    & $writer project-apply --root $ioRoot --project $ProjectCode --mdb $Mdb --schema $schema --ops $setup --spatial skip --user e3dio --comment "parity setup $name" --report $reportPath *> (Join-Path $out 'setup.apply.txt')
    if ($LASTEXITCODE) { throw "project fixture setup failed (exit $LASTEXITCODE); see $out\setup.apply.txt" }
    $setupReport = [IO.File]::ReadAllText($reportPath) | ConvertFrom-Json
    Assert-Primary $setupReport
    if ($setupReport.dry_run -ne $false -or -not $setupReport.commit -or $setupReport.error) { throw 'project fixture setup produced no successful commit' }
    foreach ($op in $setupReport.ops) {
        if ($op.op -eq 'insert') { $fill["SETUP$($fill.Count)"] = [string]$op.refno }
    }
    if (-not $PrepareOnly) {
        $peer = Join-Path $copies.e3d $dbs[0]
        Copy-ProjectParityDatabase $primary $peer (Get-FileHash -LiteralPath $primary).Hash
    }
}
$fixture = Resolve-ProjectParityFixture $caseDir $fill
$opsPath = Join-Path $out 'project.ops.json'
[IO.File]::WriteAllText($opsPath, $fixture.Ops, $utf8)
if ($name -ceq 'x5-v2') { Assert-V2Operations $opsPath }
$dryReport = Join-Path $out 'project.dry-run.json'
$beforeDry = @{}
foreach ($db in $dbs) { $beforeDry[$db] = (Get-FileHash -LiteralPath (Join-Path $copies.io $db)).Hash }
& $writer project-apply --root $ioRoot --project $ProjectCode --mdb $Mdb --schema $schema --target $fixture.Target --ops $opsPath --dry-run --report $dryReport *> (Join-Path $out 'project.dry-run.txt')
if ($LASTEXITCODE) { throw "project dry-run refused (exit $LASTEXITCODE); see $out\project.dry-run.txt" }
$dry = [IO.File]::ReadAllText($dryReport) | ConvertFrom-Json
Assert-Primary $dry
if ($dry.dry_run -ne $true -or $dry.error) { throw 'missing successful dry-run report' }
foreach ($db in $dbs) {
    if ((Get-FileHash -LiteralPath (Join-Path $copies.io $db)).Hash -cne $beforeDry[$db]) { throw "dry-run modified sandbox bytes: $db" }
}
if ($PrepareOnly) {
    Confirm-Frozen
    if ($PassThru) {
        [pscustomobject]@{ Directory = $out; Target = $fixture.Target; OpsPath = $opsPath; Writer = $writer; Descriptor = $descriptor }
    } else {
        Write-Output "PREPARED $name (project-apply --dry-run; no E3D run or parity verdict); outputs: $out"
    }
    exit 0
}
function Get-CommitSession([string]$Path, [long]$Base, [switch]$E3d) {
    $history = & $descriptor sessions --db $Path | ConvertFrom-Json -NoEnumerate
    if ($LASTEXITCODE) { throw "session listing failed: $Path" }
    Get-ProjectParitySession $history $Path $Base -E3d:$E3d
}
$before = @{}
foreach ($db in $dbs) {
    $live = Join-Path $copies.e3d $db
    if ((Get-FileHash -LiteralPath $live).Hash -cne $beforeDry[$db]) { throw "different baselines: $db" }
    $before[$db] = Get-ProjectLatestSession $descriptor $live
}

# E3D's half.
$log = (Join-Path $out 'e3d.log') -replace '\\', '/'
$runToken = [Guid]::NewGuid().ToString('N')
$macro = New-ProjectParityMacro $fixture.Pml $log $runToken
$macroPath = Join-Path $out 'e3d.mac'
Set-Content -Path $macroPath -Value $macro -Encoding ASCII
$env:L3_E3D_INSTALL_DIR = $InstallDir
$env:L3_E3D_PROJECTS_DIR = Join-Path $Scratch 'e3d'
$env:L3_E3D_PROJECT = $ProjectCode
$env:L3_E3D_PROJECT_NAME = $leaf
$env:L3_E3D_LOGIN = $Login
$env:L3_E3D_MDB = $Mdb
$env:L3_E3D_PROJECT_EVAR = Join-Path $copies.e3d "evars$leaf.bat"
Wait-ProjectDesignIdle $WaitForIdleSeconds
Assert-NoReparse ($env:L3_E3D_PROJECT_EVAR)
Assert-NoReparse (Join-Path $copies.e3d 'ams000\amssys')
Assert-ProjectParityLiveEvars $copies.e3d $env:L3_E3D_PROJECTS_DIR $ProjectCode
$pidArtifact = Join-Path $out ("runner-$runToken.pid")
Assert-NoReparse $pidArtifact
if (Test-Path -LiteralPath $pidArtifact) { throw 'Refusing an existing PID artifact' }
$env:L3_E3D_PID_FILE = $pidArtifact
Assert-ProjectWriteRuntime $InstallDir
if (@(Get-Process -Name des -ErrorAction SilentlyContinue).Count) { throw 'An E3D session appeared during preparation; the runner was not launched.' }
Assert-GuardedWriteLaunch $InstallDir $Runner $copies.e3d
& cmd /c $Runner ($macroPath -replace '\\', '/') *> (Join-Path $out 'e3d.runner.txt')
$runnerExit = $LASTEXITCODE
$logText = if (Test-Path (Join-Path $out 'e3d.log')) { Get-Content -Raw (Join-Path $out 'e3d.log') } else { '' }
$pmlErrors = @([regex]::Matches($logText, 'PML-ERR[^\r\n]*') | ForEach-Object { $_.Value })
$e3dSession = @{}
$unjudged = $runnerExit -ne 0 -or $pmlErrors.Count -gt 0 -or -not (Test-ProjectParityMarkers $logText $runToken)
if (-not $unjudged) {
    foreach ($db in $dbs) {
        $e3dSession[$db] = Get-CommitSession (Join-Path $copies.e3d $db) $before[$db] -E3d
    }
}
Write-Output "E3D: runner exit $runnerExit, PML errors $($pmlErrors.Count), sessions $(($dbs | ForEach-Object { "$(Split-Path $_ -Leaf)=$($e3dSession[$_].sesno)" }) -join ' ')"
$pmlErrors | ForEach-Object { Write-Output "  $_" }

# e3d-io's half.
$applyExit = $null
if (-not $unjudged) {
    $first = $e3dSession[$dbs[0]]
    & $writer project-apply --root (Join-Path $Scratch 'io') --project $ProjectCode --mdb $Mdb --schema (Join-Path $crate 'schema\e3d31') --target $fixture.Target --ops $opsPath --user $first.user --comment $first.comment --report (Join-Path $out 'project.report.json') *> (Join-Path $out 'project.apply.txt')
    $applyExit = $LASTEXITCODE
    Write-Output "e3d-io: project-apply exit $applyExit"
    if ($applyExit) { Get-Content (Join-Path $out 'project.apply.txt') | Select-Object -Last 6 | ForEach-Object { Write-Output "  $_" }; $unjudged = $true }
}

# The comparison, one database at a time.
$failed = $false
if (-not $unjudged) {
    foreach ($db in $dbs) {
        $io = Join-Path $copies.io $db
        $ioSesno = (Get-CommitSession $io $before[$db]).sesno
        $diffPath = Join-Path $out "diff_$(Split-Path $db -Leaf).json"
        & $descriptor session-diff --input-a (Join-Path $copies.e3d $db) --session-a $e3dSession[$db].sesno --input-b $io --session-b $ioSesno --page0 --content --exempt-file $ExemptFile > $diffPath
        $diffExit = $LASTEXITCODE
        $diff = [IO.File]::ReadAllText($diffPath) | ConvertFrom-Json -NoEnumerate
        Assert-ProjectParityInputs $diff (Join-Path $copies.e3d $db) $io ($before[$db] + 1)
        $scopes = @(Get-ProjectParityScopes $diff $diffExit)
        # Save both records even on an exact match. The working databases are reused.
        if ($name -ceq 'x5-v2' -and $db -ceq $dbs[0]) {
            Assert-V2Operations $opsPath
            if (!(Test-ProjectCount $diff.content.record.compared) -or $diff.content.record.compared -ne 2) {
                throw 'Incomplete V2 record comparison'
            }
            $report = Get-Content -Raw -LiteralPath (Join-Path $out 'project.report.json') | ConvertFrom-Json -NoEnumerate
            if ($report -isnot [pscustomobject] -or $report.dry_run -isnot [bool] -or $report.dry_run -or
                $report.error -or $report.ops -isnot [array] -or $report.ops.Count -ne 1 -or
                $report.ops[0].op -cne 'insert' -or $report.ops[0].noun -cne 'BRAN' -or
                $report.commit.written.sesno -ne $ioSesno) { throw 'Invalid V2 commit report' }
            $branch = $report.ops[0].refno
            if ($branch -isnot [string] -or $branch -cnotmatch '\A[0-9]+/[0-9]+\z') { throw 'Missing V2 branch reference' }
            foreach ($side in 'e3d','io') {
                $recordPath = Join-Path $out "$side-v2-branch.json"
                $selected = if ($side -eq 'e3d') { $diff.session_a } else { $diff.session_b }
                & $descriptor extract --db (Join-Path $copies[$side] $db) --schema $schema --refno $branch --session $selected > $recordPath
                if ($LASTEXITCODE) { throw "Cannot extract $side V2 BRAN $branch" }
                $record = Get-Content -Raw -LiteralPath $recordPath | ConvertFrom-Json -NoEnumerate
                Assert-V2ExtractSession $record $selected
                $cache = Get-V2BranchCache $record $branch
                Assert-V2BranchGeometry $record
                Write-Output "$side V2 BRAN $branch CACHID $($cache.value) ($($cache.status.kind))"
            }
        }
        Write-Output "$(Split-Path $db -Leaf): session-diff exit $diffExit  sessions $($e3dSession[$db].sesno)/$ioSesno  $($scopes -join '  ')  (differences/unexempted)"
        if ($diffExit -eq 1) { $failed = $true } elseif ($diffExit) { $unjudged = $true }
    }
}
Confirm-Frozen
Write-Output "outputs: $out"
if ($unjudged) { exit 2 }
if ($failed) { exit 1 }
exit 0
