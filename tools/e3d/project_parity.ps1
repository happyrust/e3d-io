<#
.SYNOPSIS
  Project-level parity probe (docs/plans/2026-12-07-ams-project-write-branch-plan.md, stage 1,
  prototype D): one operation that writes more than one database, done by E3D 3.1 on one
  sandbox copy of the project and by e3d-write project-apply on another, then compared
  database by database with e3d-descriptor session-diff.

.DESCRIPTION
  A case directory holds
    e3d.pml       what E3D runs before SAVEWORK; lines starting with -- are comments;
    project.json  {"target": "<owner refno>", "ops": { ...e3d-write project-apply ops... }};
    dbs.txt       the databases the operation writes, relative to the project, one per line;
                  # starts a comment.
  The two sandboxes are copies of -Project under -Scratch\e3d and -Scratch\io, made once
  without the picture folders. Before each run the listed databases and the project's system
  and comms databases are copied back from -Project on both sides, so both start from the
  frozen sample. E3D runs through gen-model's run_ams_c_entrymacro.bat, as
  project_write_gate.ps1 does; e3d-io then runs under the USER and comment of E3D's session
  in the first listed database. project-apply gets -Scratch\io as its only root, so it
  cannot resolve the project anywhere else.
  Writes -Scratch\<case>\: the macro, E3D's log, e3d-io's report and one diff_<db>.json per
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
    [string]$Login = 'SYSTEM/XXXXXX'
)
$ErrorActionPreference = 'Stop'

$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$caseDir = (Resolve-Path $Case).Path
$name = Split-Path $caseDir -Leaf
$leaf = Split-Path $Project -Leaf
$code = $ProjectCode.ToLowerInvariant()
foreach ($required in @($Project, $Runner, (Join-Path $InstallDir 'des.exe'), $ExemptFile, (Join-Path $caseDir 'e3d.pml'), (Join-Path $caseDir 'project.json'), (Join-Path $caseDir 'dbs.txt'))) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}
$dbs = @(Get-Content (Join-Path $caseDir 'dbs.txt') | ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('#') })
if (-not $dbs) { throw 'dbs.txt lists no database' }
$spec = Get-Content -Raw (Join-Path $caseDir 'project.json') | ConvertFrom-Json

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
    cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path $manifest
    if ($LASTEXITCODE) { throw 'cargo build failed' }
}
$cargoExe = if ($env:FORGE_CARGO -and (Test-Path $env:FORGE_CARGO)) { $env:FORGE_CARGO } else { 'cargo' }
$targetDir = (& $cargoExe metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
$writer = Join-Path $targetDir 'debug\e3d-write.exe'
$descriptor = Join-Path $targetDir 'debug\e3d-descriptor.exe'

$out = Join-Path $Scratch $name
New-Item -ItemType Directory -Force $out | Out-Null
$copies = @{}
foreach ($side in 'e3d', 'io') {
    $copy = Join-Path (Join-Path $Scratch $side) $leaf
    if (-not (Test-Path (Join-Path $copy "$($code)000\$($code)sys"))) {
        New-Item -ItemType Directory -Force $copy | Out-Null
        robocopy $Project $copy /E /XD "$($code)pic" "$($code)drg" /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "robocopy to $copy failed with $LASTEXITCODE" }
        Write-Output "project copied to $copy"
    }
    $copies[$side] = $copy
}
$frozen = @{}
$folder = Split-Path $dbs[0] -Parent
foreach ($relative in ($dbs + @((Join-Path $folder "$($code)sys"), (Join-Path $folder "$($code)com")))) {
    $source = Join-Path $Project $relative
    $frozen[$relative] = (Get-FileHash -LiteralPath $source).Hash
    foreach ($side in 'e3d', 'io') { Copy-Item -LiteralPath $source (Join-Path $copies[$side] $relative) -Force }
}

function Get-Sessions([string]$db) { (& $descriptor sessions --db $db | ConvertFrom-Json).sessions }
$before = @{}
foreach ($db in $dbs) { $before[$db] = [int]((Get-Sessions (Join-Path $copies.e3d $db)) | Measure-Object sesno -Maximum).Maximum }

# E3D's half.
$log = (Join-Path $out 'e3d.log') -replace '\\', '/'
$macro = @('ONERROR CONTINUE', "ALPHA LOG `"$log`" OVER", '$P PARITY-BEGIN')
$number = 0
foreach ($line in Get-Content (Join-Path $caseDir 'e3d.pml')) {
    $number++
    if (-not $line.Trim() -or $line.TrimStart().StartsWith('--')) { continue }
    $macro += @($line, 'handle any', "  `$P PML-ERR line $number `$!!error.text", 'endhandle')
}
$macro += @('SAVEWORK', 'handle any', '  $P PML-ERR savework $!!error.text', 'endhandle', '$P PARITY-END', 'ALPHA LOG END', 'FINISH')
$macroPath = Join-Path $out 'e3d.mac'
Set-Content -Path $macroPath -Value $macro -Encoding ASCII
$env:L3_E3D_INSTALL_DIR = $InstallDir
$env:L3_E3D_PROJECTS_DIR = Join-Path $Scratch 'e3d'
$env:L3_E3D_PROJECT = $ProjectCode
$env:L3_E3D_PROJECT_NAME = $leaf
$env:L3_E3D_LOGIN = $Login
$env:L3_E3D_MDB = $Mdb
$env:L3_E3D_PROJECT_EVAR = Join-Path $copies.e3d "evars$leaf.bat"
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
$unjudged = $pmlErrors.Count -gt 0 -or ($dbs | Where-Object { -not $e3dSession[$_] })

# e3d-io's half.
$applyExit = $null
if (-not $unjudged) {
    $opsPath = Join-Path $out 'project.ops.json'
    [IO.File]::WriteAllText($opsPath, ($spec.ops | ConvertTo-Json -Depth 12))
    $first = $e3dSession[$dbs[0]]
    & $writer project-apply --root (Join-Path $Scratch 'io') --project $ProjectCode --mdb $Mdb --schema (Join-Path $crate 'schema\e3d31') --target $spec.target --ops $opsPath --user $first.user --comment $first.comment --report (Join-Path $out 'project.report.json') *> (Join-Path $out 'project.apply.txt')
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
        $content = (Get-Content -Raw $diffPath | ConvertFrom-Json).content
        $scopes = foreach ($scope in 'base', 'elements', 'record', 'table', 'page1') { "$scope $($content.$scope.diff_count)/$($content.$scope.unexempted_count)" }
        Write-Output "$(Split-Path $db -Leaf): session-diff exit $diffExit  sessions $($e3dSession[$db].sesno)/$ioSesno  $($scopes -join '  ')  (differences/unexempted)"
        if ($diffExit -eq 1) { $failed = $true } elseif ($diffExit) { $unjudged = $true }
    }
}
foreach ($relative in $frozen.Keys) {
    if ((Get-FileHash -LiteralPath (Join-Path $Project $relative)).Hash -ne $frozen[$relative]) { throw "the frozen sample changed: $relative" }
}
Write-Output "outputs: $out"
if ($unjudged) { exit 2 }
if ($failed) { exit 1 }
exit 0