<#
.SYNOPSIS
  Project-level parity probe (docs/plans/2026-12-07-ams-project-write-branch-plan.md, stage 1,
  prototypes A/B/D): one operation on one or more databases, done by E3D 3.1 on one
  sandbox copy of the project and by e3d-write project-apply on another, then compared
  database by database with e3d-descriptor session-diff.

.DESCRIPTION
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
    [switch]$PrepareOnly,
    [string]$Login = 'SYSTEM/XXXXXX',
    [switch]$PassThru
)
$ErrorActionPreference = 'Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message)"); exit 2 }
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')
. (Join-Path $PSScriptRoot 'write_output.ps1')
if ($PassThru -and -not $PrepareOnly) { throw '-PassThru requires -PrepareOnly' }
$utf8 = [Text.UTF8Encoding]::new($false, $true)
function Assert-NoReparse([string]$path) {
    for ($p = [IO.Path]::GetFullPath($path); $p; $p = Split-Path -Path $p -Parent) {
        if ((Test-Path -LiteralPath $p) -and ((Get-Item -Force -LiteralPath $p).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Reparse point not permitted: $p" }
    }
}
function Test-PathOverlap([string]$a, [string]$b) {
    $a = [IO.Path]::GetFullPath($a).TrimEnd('\') + '\'
    $b = [IO.Path]::GetFullPath($b).TrimEnd('\') + '\'
    $a.StartsWith($b, [StringComparison]::OrdinalIgnoreCase) -or $b.StartsWith($a, [StringComparison]::OrdinalIgnoreCase)
}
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
$required = @($ExemptFile, (Join-Path $caseDir 'e3d.pml'), (Join-Path $caseDir 'project.json'), (Join-Path $caseDir 'dbs.txt'))
function Assert-VendorRuntime {
    foreach ($vendorFile in 'des.exe', 'core.dll') {
        $path = Join-Path $InstallDir $vendorFile
        $signature = Get-AuthenticodeSignature -FilePath $path
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(?i)\b(?:CN|O)=AVEVA\b') {
            throw "Live E3D requires verified AVEVA binaries: $vendorFile ($($signature.Status)). Use -InstallDir with a verified installation, or -PrepareOnly."
        }
    }
}
if (-not $PrepareOnly) {
    $required += $Runner
    Assert-VendorRuntime
    if (@(Get-Process -Name des -ErrorAction SilentlyContinue).Count) { throw 'An E3D design session is already running; no process was started or stopped.' }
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

$out = Join-Path $Scratch $name
Assert-NoReparse $out
$out = New-E3dRunDirectory $out
$copies = @{}
[string[]]$sides = if ($PrepareOnly) { 'io' } else { 'e3d', 'io' }
foreach ($side in $sides) {
    $copy = Join-Path (Join-Path $Scratch $side) $leaf
    Assert-NoReparse $copy
    $ready = Join-Path (Join-Path $Scratch $side) '.copy-complete'
    if (-not (Test-Path -LiteralPath $ready -PathType Leaf)) {
        New-Item -ItemType Directory -Force $copy | Out-Null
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
        Assert-NoReparse $dest
        Copy-Item -LiteralPath $source $dest -Force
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
        Copy-Item -LiteralPath $primary -Destination $peer -Force
        if ((Get-FileHash -LiteralPath $primary).Hash -cne (Get-FileHash -LiteralPath $peer).Hash) { throw 'setup baselines differ' }
    }
}
$fixture = Resolve-ProjectParityFixture $caseDir $fill
$opsPath = Join-Path $out 'project.ops.json'
[IO.File]::WriteAllText($opsPath, $fixture.Ops, $utf8)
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
function Get-Sessions([string]$db) {
    $raw = & $descriptor sessions --db $db
    if ($LASTEXITCODE) { throw "session listing failed: $db" }
    $listed = ($raw | ConvertFrom-Json).sessions
    if (-not $listed) { throw "no sessions listed in $db" }
    $listed
}
$before = @{}
foreach ($db in $dbs) { $before[$db] = [int]((Get-Sessions (Join-Path $copies.e3d $db)) | Measure-Object sesno -Maximum).Maximum }

# E3D's half.
$log = (Join-Path $out 'e3d.log') -replace '\\', '/'
$runToken = [Guid]::NewGuid().ToString('N')
$macro = @('ONERROR CONTINUE', "ALPHA LOG `"$log`" OVER", ('$P PARITY-BEGIN ' + $runToken))
$number = 0
foreach ($line in $fixture.Pml) {
    $number++
    if (-not $line.Trim() -or $line.TrimStart().StartsWith('--')) { continue }
    $macro += @($line, 'handle any', "  `$P PML-ERR line $number `$!!error.text", 'endhandle')
}
$macro += @('SAVEWORK', 'handle any', '  $P PML-ERR savework $!!error.text', 'endhandle', ('$P PARITY-END ' + $runToken), 'ALPHA LOG END', 'FINISH')
$macroPath = Join-Path $out 'e3d.mac'
Set-Content -Path $macroPath -Value $macro -Encoding ASCII
$env:L3_E3D_INSTALL_DIR = $InstallDir
$env:L3_E3D_PROJECTS_DIR = Join-Path $Scratch 'e3d'
$env:L3_E3D_PROJECT = $ProjectCode
$env:L3_E3D_PROJECT_NAME = $leaf
$env:L3_E3D_LOGIN = $Login
$env:L3_E3D_MDB = $Mdb
$env:L3_E3D_PROJECT_EVAR = Join-Path $copies.e3d "evars$leaf.bat"
Assert-NoReparse ($env:L3_E3D_PROJECT_EVAR)
Assert-NoReparse (Join-Path $copies.e3d 'ams000\amssys')
Assert-ProjectParityLiveEvars $copies.e3d $env:L3_E3D_PROJECTS_DIR $ProjectCode
$pidArtifact = Join-Path $out ("runner-$runToken.pid")
Assert-NoReparse $pidArtifact
if (Test-Path -LiteralPath $pidArtifact) { throw 'Refusing an existing PID artifact' }
$env:L3_E3D_PID_FILE = $pidArtifact
Assert-VendorRuntime
if (@(Get-Process -Name des -ErrorAction SilentlyContinue).Count) { throw 'An E3D session appeared during preparation; the runner was not launched.' }
& cmd /c $Runner ($macroPath -replace '\\', '/') *> (Join-Path $out 'e3d.runner.txt')
$runnerExit = $LASTEXITCODE
$logText = if (Test-Path (Join-Path $out 'e3d.log')) { Get-Content -Raw (Join-Path $out 'e3d.log') } else { '' }
$pmlErrors = @([regex]::Matches($logText, 'PML-ERR[^\r\n]*') | ForEach-Object { $_.Value })
$e3dSession = @{}
foreach ($db in $dbs) {
    $e3dSession[$db] = Get-Sessions (Join-Path $copies.e3d $db) | Where-Object { $_.sesno -gt $before[$db] -and $_.tail.reason -ne 15 } | Sort-Object sesno | Select-Object -Last 1
}
Write-Output "E3D: runner exit $runnerExit, PML errors $($pmlErrors.Count), sessions $(($dbs | ForEach-Object { "$(Split-Path $_ -Leaf)=$($e3dSession[$_].sesno)" }) -join ' ')"
$pmlErrors | ForEach-Object { Write-Output "  $_" }
$unjudged = $runnerExit -ne 0 -or $pmlErrors.Count -gt 0 -or -not $logText.Contains("PARITY-BEGIN $runToken") -or -not $logText.Contains("PARITY-END $runToken") -or ($dbs | Where-Object { -not $e3dSession[$_] })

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
        $ioSesno = [int]((Get-Sessions $io) | Measure-Object sesno -Maximum).Maximum
        if ($ioSesno -le $before[$db]) { Write-Output "$(Split-Path $db -Leaf): e3d-io wrote no session"; $failed = $true; continue }
        $diffPath = Join-Path $out "diff_$(Split-Path $db -Leaf).json"
        & $descriptor session-diff --input-a (Join-Path $copies.e3d $db) --session-a $e3dSession[$db].sesno --input-b $io --session-b $ioSesno --page0 --content --exempt-file $ExemptFile > $diffPath
        $diffExit = $LASTEXITCODE
        $diff = [IO.File]::ReadAllText($diffPath) | ConvertFrom-Json
        $scopes = @(Get-ProjectParityScopes $diff $diffExit)
        Write-Output "$(Split-Path $db -Leaf): session-diff exit $diffExit  sessions $($e3dSession[$db].sesno)/$ioSesno  $($scopes -join '  ')  (differences/unexempted)"
        if ($diffExit -eq 1) { $failed = $true } elseif ($diffExit) { $unjudged = $true }
    }
}
Confirm-Frozen
Write-Output "outputs: $out"
if ($unjudged) { exit 2 }
if ($failed) { exit 1 }
exit 0
