<#
.SYNOPSIS
  Verify project writes on a new AMS copy. By default, include live E3D readback.

.DESCRIPTION
  Copies -OriginalProject into -WorkRoot, checks frozen sample integrity, builds e3d-write
  and e3d-descriptor (via Forge when installed), executes CLI project-apply workflows
  (empty BRAN, fitted BRAN + cross-DB NOZZ connection, old-base SAVEWORK merge), verifies
  sentinel lock refusal, runs live E3D 3.1 TTY readback + CHECK CE + SAVEWORK, and verifies
  all created BRANs with e3d-descriptor spamap-check --rules confirmed.
  Each CLI commit is checked via verify-recovery before a later session can supersede it.
  -Offline runs the CLI, lock, SPAMAP and sample checks without launching E3D or the GUI.
  -IncludeGui adds the e3d-studio headless commit to a live run.
  -Bin selects existing CLI executables for a pinned run.
  -StudioExe selects an existing Studio binary built against this checkout.
  Without it, -IncludeGui builds the sibling e3d-studio project.
  -WaitForIdleSeconds optionally waits at each live check for other design sessions to exit.
  The default (0) refuses immediately. The script never closes another session.
#>
[CmdletBinding()]
param(
    [string]$OriginalProject = "D:\work\plant-code\e3d-io-samples\AvevaMarineSample",
    [string]$WorkRoot = "D:\e3dio-ams-gate",
    [string]$E3dInstallDir = "E:\reverse\e3d\shadow_e3d31_gen_model_test",
    [string]$E3dRunner = "D:\work\plant-code\old\gen-model\scripts\e3d\run_ams_c_entrymacro.bat",
    [switch]$IncludeGui,
    [switch]$Offline,
    [ValidateRange(0, 3600)][int]$WaitForIdleSeconds = 0,
    [string]$Bin,
    [string]$StudioExe
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot 'project_runtime.ps1')
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$manifest = Join-Path $repoRoot "Cargo.toml"
$schemaDir = Join-Path $repoRoot "schema\e3d31"
$checkSamplesScript = Join-Path $repoRoot "tools\mission\check-samples.ps1"
$normalizedOriginal = [System.IO.Path]::GetFullPath($OriginalProject).TrimEnd('\')
$usesFrozenSamples = $normalizedOriginal.StartsWith("D:\work\plant-code\e3d-io-samples", [System.StringComparison]::OrdinalIgnoreCase)

$WorkRoot = [IO.Path]::GetFullPath($WorkRoot)
Assert-NoReparse $WorkRoot
Assert-NoReparse $normalizedOriginal
foreach ($protected in @($normalizedOriginal, $repoRoot)) {
    if (Test-PathOverlap $WorkRoot $protected) {
        throw "WorkRoot overlaps a protected directory; refusing to delete: WorkRoot=$WorkRoot protected=$protected"
    }
}
if ((Test-Path -LiteralPath $WorkRoot) -and @(Get-ChildItem -LiteralPath $WorkRoot -Force | Select-Object -First 1).Count) {
    throw "WorkRoot is not empty; refusing to delete it. Use a new empty directory: $WorkRoot"
}
if (-not (Test-Path -LiteralPath $OriginalProject)) {
    throw "Original project missing: $OriginalProject"
}
if ($Offline -and $IncludeGui) { throw 'Use -IncludeGui only for a live run.' }
if ($StudioExe) {
    if (-not $IncludeGui) { throw 'Use -StudioExe with -IncludeGui.' }
    if (-not (Test-Path -LiteralPath $StudioExe -PathType Leaf)) { throw "Missing Studio executable: $StudioExe" }
    $StudioExe = (Resolve-Path -LiteralPath $StudioExe).ProviderPath
}
if (-not $Offline) {
    if (-not (Test-Path -LiteralPath $E3dRunner)) {
        throw "Required E3D runner script missing: $E3dRunner"
    }
    Assert-ProjectWriteRuntime $E3dInstallDir
    Wait-ProjectDesignIdle $WaitForIdleSeconds
}

if ($usesFrozenSamples -and -not (Test-Path -LiteralPath $checkSamplesScript)) {
    throw "Frozen sample integrity script missing: $checkSamplesScript"
}
if ($usesFrozenSamples) {
    Write-Host "[gate] Pre-check: verifying frozen samples via check-samples.ps1"
    & pwsh -NoProfile -File $checkSamplesScript
    if ($LASTEXITCODE -ne 0) {
        throw "Pre-check check-samples.ps1 failed with exit code $LASTEXITCODE"
    }
}

$forgeExe = if (Get-Command forge.exe -ErrorAction SilentlyContinue) {
    "forge.exe"
} elseif (Test-Path -LiteralPath "E:\Rust\.forge\bin\forge.exe") {
    "E:\Rust\.forge\bin\forge.exe"
} else {
    $null
}
$cargoExe = if ($env:FORGE_CARGO -and (Test-Path $env:FORGE_CARGO)) { $env:FORGE_CARGO } else { "cargo" }
if ($Bin) {
    $Bin = (Resolve-Path -LiteralPath $Bin).ProviderPath
    $e3dWriteExe = Join-Path $Bin "e3d-write.exe"
    $e3dDescExe = Join-Path $Bin "e3d-descriptor.exe"
} else {
    if ($forgeExe) {
        if (-not $env:FORGE_HOME -and (Test-Path "E:\Rust\.forge")) { $env:FORGE_HOME = "E:\Rust\.forge" }
        if (-not $env:FORGE_EXPERIMENTAL_WINDOWS) { $env:FORGE_EXPERIMENTAL_WINDOWS = "1" }
        if (-not $env:FORGE_CARGO -and (Test-Path "D:\Rust\.cargo\bin\cargo.exe")) { $env:FORGE_CARGO = "D:\Rust\.cargo\bin\cargo.exe" }
        if (-not $env:CARGO_SHARED_DEPS) { $env:CARGO_SHARED_DEPS = "1" }
        if (-not $env:CARGO_DEV_CRANELIFT) { $env:CARGO_DEV_CRANELIFT = "0" }
        if (-not $env:CARGO_PROFILE_RELEASE_PANIC) { $env:CARGO_PROFILE_RELEASE_PANIC = "abort" }
        foreach ($dir in @("E:\Rust\.forge\bin", "D:\LLVM\bin")) {
            if ((Test-Path $dir) -and -not (($env:PATH -split ";") -contains $dir)) {
                $env:PATH = "$dir;$env:PATH"
            }
        }
        Write-Host "[gate] Building e3d-write and e3d-descriptor via Forge"
        & $forgeExe build --bin e3d-write --bin e3d-descriptor --manifest-path $manifest | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "forge build failed: $LASTEXITCODE" }
    } else {
        Write-Host "[gate] Building e3d-write and e3d-descriptor via cargo"
        & cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path $manifest
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed: $LASTEXITCODE" }
    }
    $targetDir = (& $cargoExe metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
    $e3dWriteExe = Join-Path $targetDir "debug\e3d-write.exe"
    $e3dDescExe = Join-Path $targetDir "debug\e3d-descriptor.exe"
}

foreach ($exe in @($e3dWriteExe, $e3dDescExe)) {
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "Required binary missing after build: $exe"
    }
}

$e3dStudioExe = $StudioExe
if ($IncludeGui -and -not $e3dStudioExe) {
    $studioRoot = (Resolve-Path (Join-Path $repoRoot "..\e3d-studio")).Path
    $studioManifest = Join-Path $studioRoot "Cargo.toml"
    if (-not (Test-Path -LiteralPath $studioManifest)) {
        throw "Required e3d-studio Cargo.toml missing: $studioManifest"
    }
    if ($forgeExe) {
        Write-Host "[gate] Building e3d-studio via Forge"
        & $forgeExe build --manifest-path $studioManifest | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "forge build e3d-studio failed: $LASTEXITCODE" }
    } else {
        Write-Host "[gate] Building e3d-studio via cargo"
        & $cargoExe build --quiet --manifest-path $studioManifest
        if ($LASTEXITCODE -ne 0) { throw "cargo build e3d-studio failed: $LASTEXITCODE" }
    }
    $studioTargetDir = (& $cargoExe metadata --format-version 1 --no-deps --manifest-path $studioManifest | ConvertFrom-Json).target_directory
    $e3dStudioExe = Join-Path $studioTargetDir "debug\e3d-studio.exe"
    if (-not (Test-Path -LiteralPath $e3dStudioExe)) {
        throw "Required GUI binary missing after build: $e3dStudioExe"
    }
}

$protectedFiles = @(
    "ams000\ams7997_0001",
    "ams000\ams7999_0001",
    "ams000\ams8000_0001",
    "ams000\ams5053_0001"
)
$hashesBefore = @{}
foreach ($rel in $protectedFiles) {
    $full = Join-Path $OriginalProject $rel
    $hashesBefore[$rel] = (Get-FileHash -Algorithm SHA256 $full).Hash
}
Write-Host "[gate] recorded original AMS SHA-256 baseline"

$sandboxProject = Join-Path $WorkRoot "AvevaMarineSample"

Assert-NoReparse $sandboxProject
New-Item -ItemType Directory -Path $sandboxProject | Out-Null
$robocopyArgs = @($OriginalProject, $sandboxProject, "/E", "/XJ", "/R:1", "/W:1", "/XD", "amspic", "amsdrg", "/NFL", "/NDL", "/NJH", "/NJS", "/NC", "/NS", "/NP")
& robocopy @robocopyArgs | Out-Null
if ($LASTEXITCODE -ge 8) {
    throw "robocopy sandbox failed with exit code $LASTEXITCODE"
}
$gateTemp = Join-Path $WorkRoot "gate_artifacts"
New-Item -ItemType Directory -Path $gateTemp | Out-Null

$db8000 = Join-Path $sandboxProject "ams000\ams8000_0001"
$db7999 = Join-Path $sandboxProject "ams000\ams7999_0001"

function Invoke-ProjectApply {
    param(
        [string]$Name,
        [string]$Target,
        [object]$OpsObj,
        [string[]]$ExtraArgs = @()
    )
    $run = "$Name.$([guid]::NewGuid().ToString('N'))"
    $opsFile = Join-Path $gateTemp "$run.ops.json"
    $repFile = Join-Path $gateTemp "$run.report.json"
    ($OpsObj | ConvertTo-Json -Depth 10) | Set-Content -LiteralPath $opsFile -Encoding UTF8
    $args = @(
        "project-apply",
        "--root", $WorkRoot,
        "--project", "AMS",
        "--mdb", "/ALL",
        "--schema", $schemaDir,
        "--ops", $opsFile,
        "--report", $repFile
    )
    if ($Target) {
        $args += @("--target", $Target)
    }
    $args += $ExtraArgs
    & $e3dWriteExe @args | Out-Host
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        throw "project-apply [$Name] failed with exit code $code (see $repFile)"
    }
    $report = Get-Content -Raw -LiteralPath $repFile | ConvertFrom-Json
    if ($report.error -or $report.dry_run -ne $false -or -not $report.branch -or
        $report.parent_pipe -ne $Target -or $report.ops_file -ne $opsFile) {
        throw "Unexpected project-apply result for $Name in $repFile"
    }
    $evidence = Join-Path $gateTemp "$run.verified.json"
    & $e3dDescExe verify-recovery --root $sandboxProject --schema $schemaDir --report $repFile > $evidence
    if ($LASTEXITCODE -ne 0 -or (Get-Content -Raw -LiteralPath $evidence | ConvertFrom-Json).status -ne 'verified') {
        throw "Could not verify $Name in this copy. Inspect $evidence before any further writes."
    }
    Write-Host "[gate] Verified $Name BRAN $($report.branch) session $($report.commit.written.sesno)"
    return $report
}

Write-Host "[gate] Step 1: CLI empty BRAN in ams8000_0001"
$repEmpty = Invoke-ProjectApply -Name "cli_empty" -Target "24384/2516" -OpsObj @{
    kind = "create_branch"
    name = "/GATE-CLI-EMPTY"
    pspe = "/UAC1"
    head = @{ mode = "explicit"; pos = @(50000.0, 50000.0, 50000.0); dir = @(1.0, 0.0, 0.0); bore = 65.0; con = "FBD" }
    tail = @{ mode = "explicit"; pos = @(54000.0, 50000.0, 50000.0); dir = @(-1.0, 0.0, 0.0); bore = 65.0; con = "FBD" }
}
$cliEmptyBran = $repEmpty.branch

$base7999 = Get-ProjectLatestSession $e3dDescExe $db7999

Write-Host "[gate] Step 2: CLI fitted SPEC BRAN + cross-DB NOZZ connection (7999 <-> 7997)"
$repConn = Invoke-ProjectApply -Name "cli_conn" -Target "24383/66458" -OpsObj @{
    kind = "create_branch"
    name = "/GATE-CLI-CONN"
    head = @{ mode = "connect_to"; target = "24381/57710"; ppoint = 1; write_peer_cref = $true }
    tail = @{ mode = "explicit"; pos = @(8377.119474397821, 9611.134977120256, -4004.8); dir = @(0.8290375725550416, 0.5591929034707469, 0.0); bore = 65.0; con = "FBD" }
    members = @(
        @{
            noun = "ELBO"
            pos = @(9206.157046952863, 10170.327880591003, -4004.8)
            ori = @(0.0, 0.0, 124.0)
            arrive = 1
            leave = 2
            spec_query = @{ type = "ELBO"; bore = 65.0; answers = @{ STYP = "ELA" } }
        }
    )
}
$peers = @($repConn.peer_commits)
if ($peers.Count -ne 1 -or [int]$peers[0].dbno -ne 7997) {
    throw "Expected peer commit on dbno 7997"
}
$cliConnBran = $repConn.branch
$cliConnElbo = @($repConn.members)[0].refno

Write-Host "[gate] Step 3: CLI old-base SAVEWORK merge on ams7999_0001 (base=$base7999)"
$repMerged = Invoke-ProjectApply -Name "cli_merged" -Target "24383/66458" -ExtraArgs @("--base", "$base7999") -OpsObj @{
    kind = "create_branch"
    name = "/GATE-CLI-MERGED"
    head = @{ mode = "explicit"; pos = @(42000.0, 42000.0, 1000.0); dir = @(1.0, 0.0, 0.0); bore = 65.0; con = "FBD" }
    tail = @{ mode = "explicit"; pos = @(45000.0, 42000.0, 1000.0); dir = @(-1.0, 0.0, 0.0); bore = 65.0; con = "FBD" }
}
if ($repMerged.commit.base_sesno -ne $base7999 -or
    $repMerged.commit.merged_onto -ne $repConn.commit.written.sesno -or
    $repMerged.commit.written.sesno -ne ($base7999 + 2)) {
    throw "Expected old-base merge to record merged_onto"
}
$cliMergedBran = $repMerged.branch

$guiBran = $null
if ($IncludeGui) {
    Write-Host "[gate] Step 4: GUI e3d-studio --headless-commit on ams8000_0001"
    $guiSpec = Join-Path $gateTemp "gui.spec.json"
    $guiReport = Join-Path $gateTemp "gui.report.json"
    (@{
        roots = @($WorkRoot)
        project = "AMS"
        mdb = "/ALL"
        schema = $schemaDir
        target = "24384/2516"
        draft = @{
            name = "/GATE-GUI-BRAN"
            pspe = "/UAC1"
            head = @{
                mode = "explicit"
                pos_mm = @(60000.0, 50000.0, 50000.0)
                dir = @(1.0, 0.0, 0.0)
                bore_mm = 65.0
                connection = "FBD"
                connect_target = ""
                ppoint = 1
                write_peer_cref = $true
            }
            tail = @{
                mode = "explicit"
                pos_mm = @(64000.0, 50000.0, 50000.0)
                dir = @(-1.0, 0.0, 0.0)
                bore_mm = 65.0
                connection = "FBD"
                connect_target = ""
                ppoint = 1
                write_peer_cref = $true
            }
            allow_one_way_peer = $false
            base_sesno = $null
            members = @()
        }
    } | ConvertTo-Json -Depth 10) | Set-Content -Path $guiSpec -Encoding UTF8
    Write-Host "[gate] Studio binary $e3dStudioExe"
    $beforeGui = Get-ProjectLatestSession $e3dDescExe $db8000
    & $e3dStudioExe --headless-commit $guiSpec --report $guiReport
    if ($LASTEXITCODE -ne 0) {
        throw "e3d-studio --headless-commit failed with exit code $LASTEXITCODE"
    }
    $repGui = Get-Content -Raw -LiteralPath $guiReport | ConvertFrom-Json -NoEnumerate
    $afterGui = Get-ProjectLatestSession $e3dDescExe $db8000
    Assert-StudioCommit $repGui $db8000 $beforeGui $afterGui
    $guiBran = $repGui.branch
    Write-Host "[gate] Verified Studio BRAN $guiBran session $afterGui"
} else {
    Write-Host "[gate] Step 4: GUI step skipped (-IncludeGui not set)"
}

Write-Host "[gate] Step 5: Verify sentinel lock refusal (0x7FFFFFF2FFFFFFFF)"
$hash8000BeforeLock = (Get-FileHash -Algorithm SHA256 $db8000).Hash
$lockStream = [System.IO.File]::Open($db8000, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::ReadWrite)
$lockOffset = [Int64]0x7FFFFFF2FFFFFFFF
$prevPref = $ErrorActionPreference
$lockHeld = $false
try {
    $lockStream.Lock($lockOffset, 1)
    $lockHeld = $true
    $lockOps = Join-Path $gateTemp "locked.ops.json"
    (@{ kind = "create_branch"; name = "/GATE-LOCK-SHOULD-FAIL" } | ConvertTo-Json) | Set-Content -Path $lockOps -Encoding UTF8
    $ErrorActionPreference = "Continue"
    $lockOut = & $e3dWriteExe project-apply --root $WorkRoot --project AMS --mdb /ALL --schema $schemaDir --target 24384/2516 --ops $lockOps 2>&1 | Out-String
    $lockCode = $LASTEXITCODE
}
finally {
    $ErrorActionPreference = $prevPref
    try { if ($lockHeld) { $lockStream.Unlock($lockOffset, 1) } } finally { $lockStream.Dispose() }
}
$hash8000AfterLock = (Get-FileHash -Algorithm SHA256 $db8000).Hash
if ($hash8000BeforeLock -ne $hash8000AfterLock) {
    throw "Locked DB refusal modified ams8000_0001 bytes"
}

Assert-ProjectLockRefusal $lockCode $lockOut $db8000

if ($Offline) {
    Write-Host "[gate] Step 6 skipped (-Offline). No E3D readback, CHECK CE or SAVEWORK."
} else {
    Write-Host "[gate] Step 6: Real E3D 3.1 TTY des.exe readback, CHECK, and SAVEWORK"
    $log1 = ($gateTemp -replace '\\', '/') + "/tty_empty.log"
    $log2 = ($gateTemp -replace '\\', '/') + "/tty_conn.log"
    $log3 = ($gateTemp -replace '\\', '/') + "/tty_merged.log"
    $log4 = ($gateTemp -replace '\\', '/') + "/tty_gui.log"
    $log5 = ($gateTemp -replace '\\', '/') + "/tty_savework.log"
    $macroPath = Join-Path $gateTemp "gate_verify.mac"
    $macroLines = @(
        "ONERROR CONTINUE",
        "ALPHA LOG `"$log1`" OVER",
        "`$P GATE-EMPTY-BEGIN",
        "=${cliEmptyBran}",
        "handle any",
        "  `$P NAV-EMPTY-ERR `$!!error.text",
        "endhandle",
        "Q NAME",
        "Q PSPE",
        "Q HSTU",
        "Q HBOR",
        "Q HPOS",
        "Q TPOS",
        "Q LHEA",
        "CHECK CE",
        "handle any",
        "  `$P CHECK-EMPTY-ERR `$!!error.text",
        "endhandle",
        "`$P GATE-EMPTY-END",
        "ALPHA LOG END",
        "",
        "ALPHA LOG `"$log2`" OVER",
        "`$P GATE-CONN-BEGIN",
        "=${cliConnBran}",
        "handle any",
        "  `$P NAV-CONN-ERR `$!!error.text",
        "endhandle",
        "Q NAME",
        "Q PSPE",
        "Q HSTU",
        "Q HREF",
        "Q HBOR",
        "Q HCON",
        "Q LHEA",
        "`$P GATE-CHECK-CONN-BEGIN",
        "CHECK CE",
        "handle any",
        "  `$P CHECK-CONN-ERR `$!!error.text",
        "endhandle",
        "`$P GATE-CHECK-CONN-END",
        "=${cliConnElbo}",
        "handle any",
        "  `$P NAV-ELBO-ERR `$!!error.text",
        "endhandle",
        "Q TYPE",
        "Q SPRE",
        "Q LSTU",
        "=24381/57710",
        "handle any",
        "  `$P NAV-NOZZ-ERR `$!!error.text",
        "endhandle",
        "Q CREF",
        "`$P GATE-CHECK-NOZZ-BEGIN",
        "CHECK CE",
        "handle any",
        "  `$P CHECK-NOZZ-ERR `$!!error.text",
        "endhandle",
        "`$P GATE-CHECK-NOZZ-END",
        "`$P GATE-CONN-END",
        "ALPHA LOG END",
        "",
        "ALPHA LOG `"$log3`" OVER",
        "`$P GATE-MERGED-BEGIN",
        "=${cliMergedBran}",
        "handle any",
        "  `$P NAV-MERGED-ERR `$!!error.text",
        "endhandle",
        "Q NAME",
        "Q HSTU",
        "CHECK CE",
        "handle any",
        "  `$P CHECK-MERGED-ERR `$!!error.text",
        "endhandle",
        "`$P GATE-MERGED-END",
        "ALPHA LOG END"
    )
    if ($IncludeGui) {
        $macroLines += @(
            "",
            "ALPHA LOG `"$log4`" OVER",
            "`$P GATE-GUI-BEGIN",
            "=${guiBran}",
            "handle any",
            "  `$P NAV-GUI-ERR `$!!error.text",
            "endhandle",
            "Q NAME",
            "Q PSPE",
            "Q HSTU",
            "CHECK CE",
            "handle any",
            "  `$P CHECK-GUI-ERR `$!!error.text",
            "endhandle",
            "`$P GATE-GUI-END",
            "ALPHA LOG END"
        )
    }
    $macroLines += @(
        "",
        "ALPHA LOG `"$log5`" OVER",
        "`$P GATE-SAVE-BEGIN",
        "=${cliEmptyBran}",
        "DESC 'E3D-GATE-TOUCHED'",
        "SAVEWORK",
        "Q DESC",
        "`$P GATE-SAVE-END",
        "ALPHA LOG END",
        "FINISH"
    )
    Set-Content -Path $macroPath -Value $macroLines -Encoding ASCII

    # Keep PATH under cmd.exe's 8191-char limit so E3D's batch wrapper succeeds cleanly.
    $seenPath = @{}
    $env:PATH = (@($env:PATH -split ";") | ForEach-Object { $_.Trim().Trim('"') } | Where-Object { $_ -and -not $seenPath.ContainsKey($_.TrimEnd("\").ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seenPath[$_.TrimEnd("\").ToLowerInvariant()] = $true; $_ }) -join ";"

    $env:L3_E3D_INSTALL_DIR = $E3dInstallDir
    $env:L3_E3D_PROJECTS_DIR = $WorkRoot
    $env:L3_E3D_PROJECT = "AMS"
    $env:L3_E3D_PROJECT_NAME = "AvevaMarineSample"
    $env:L3_E3D_LOGIN = "SYSTEM/XXXXXX"
    $env:L3_E3D_MDB = "/ALL"
    $env:L3_E3D_PROJECT_EVAR = (Join-Path $sandboxProject "evarsAvevaMarineSample.bat")
    $beforeSave = Get-ProjectLatestSession $e3dDescExe $db8000
    Wait-ProjectDesignIdle $WaitForIdleSeconds
    Assert-ProjectParityLiveEvars $sandboxProject $WorkRoot 'AMS'
    Assert-ProjectWriteRuntime $E3dInstallDir
    if (Get-Process -Name des -ErrorAction SilentlyContinue) { throw 'An E3D session appeared during preparation.' }
    $env:L3_E3D_PID_FILE = Join-Path $gateTemp 'runner.pid'
    Assert-GuardedWriteLaunch $E3dInstallDir $E3dRunner $sandboxProject
    & cmd /c $E3dRunner ($macroPath -replace '\\', '/')
    if ($LASTEXITCODE -ne 0) {
        throw "Real E3D TTY exited with code $LASTEXITCODE"
    }

    $ttyLogs = @{
        Empty = Get-Content -Raw -LiteralPath $log1
        Conn = Get-Content -Raw -LiteralPath $log2
        Merged = Get-Content -Raw -LiteralPath $log3
        Save = Get-Content -Raw -LiteralPath $log5
    }
    if ($IncludeGui) { $ttyLogs.Gui = Get-Content -Raw -LiteralPath $log4 }
    Write-Host "=== E3D TTY Readback Samples ==="
    foreach ($name in 'Empty', 'Conn', 'Merged', 'Gui', 'Save') {
        if ($ttyLogs.ContainsKey($name)) { Write-Host $ttyLogs[$name] }
    }
    Assert-ProjectWriteLogs $ttyLogs

    $historyPath = Join-Path $gateTemp 'savework.sessions.json'
    & $e3dDescExe sessions --db $db8000 > $historyPath
    if ($LASTEXITCODE) { throw "Cannot read SAVEWORK history in $db8000" }
    $history = Get-Content -Raw -LiteralPath $historyPath | ConvertFrom-Json -NoEnumerate
    $saved = Get-ProjectParitySession $history $db8000 $beforeSave -E3d
    $readback = Join-Path $gateTemp 'savework.branch.json'
    & $e3dDescExe extract --db $db8000 --schema $schemaDir --refno $cliEmptyBran > $readback
    if ($LASTEXITCODE) { throw "Cannot read BRAN $cliEmptyBran after SAVEWORK" }
    Assert-ProjectSavedBranch (Get-Content -Raw -LiteralPath $readback | ConvertFrom-Json -NoEnumerate) $cliEmptyBran
    Write-Host "[gate] Verified SAVEWORK session $($saved.sesno) and persisted BRAN $cliEmptyBran DESC and CACHID"
    if ($IncludeGui) {
        $guiReadback = Join-Path $gateTemp 'savework.studio.json'
        & $e3dDescExe extract --db $db8000 --schema $schemaDir --refno $guiBran > $guiReadback
        if ($LASTEXITCODE) { throw "Cannot read Studio BRAN $guiBran after SAVEWORK" }
        Assert-ProjectSavedBranch (Get-Content -Raw -LiteralPath $guiReadback | ConvertFrom-Json -NoEnumerate) $guiBran -Studio
        Write-Host "[gate] Verified persisted Studio BRAN $guiBran NAME and CACHID"
    }
}

Write-Host "[gate] Step 7: spamap-check --rules confirmed on all created BRANs"
$catArgs = @(
    "--catalogue", (Join-Path $sandboxProject "ams000\ams5052_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams5053_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams5054_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams6890_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams7000_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams7351_0001")
)
$spamapTargets = @(
    @($db8000, $cliEmptyBran),
    @($db7999, $cliConnBran),
    @($db7999, $cliMergedBran)
)
if ($IncludeGui) {
    $spamapTargets += ,@($db8000, $guiBran)
}
foreach ($pair in $spamapTargets) {
    $args = @("spamap-check", "--input", $pair[0], "--refno", $pair[1], "--schema", $schemaDir, "--rules", "confirmed") + $catArgs
    $scOut = & $e3dDescExe @args | Out-String
    if ($LASTEXITCODE -ne 0) {
        throw "spamap-check failed on $($pair[1]): $scOut"
    }
    $scOut | Set-Content -LiteralPath (Join-Path $gateTemp ("spamap-" + $pair[1].Replace('/', '-') + '.json')) -Encoding utf8
    $scJson = $scOut | ConvertFrom-Json -NoEnumerate
    $minEntries = if ($pair[1] -eq $cliConnBran) { 2 } else { 1 }
    # The merge and live SAVEWORK may have advanced the database since this BRAN was created.
    $session = Get-ProjectLatestSession $e3dDescExe $pair[0]
    Assert-ProjectSpamap $scJson $pair[0] $pair[1] $session $minEntries
}

foreach ($rel in $protectedFiles) {
    $full = Join-Path $OriginalProject $rel
    $after = (Get-FileHash -Algorithm SHA256 $full).Hash
    if ($after -ne $hashesBefore[$rel]) {
        throw "PROTECTED ORIGINAL SAMPLE MODIFIED: $rel"
    }
}
if ($usesFrozenSamples -and -not (Test-Path -LiteralPath $checkSamplesScript)) {
    throw "Frozen sample integrity script missing: $checkSamplesScript"
}
if ($usesFrozenSamples) {
    Write-Host "[gate] Post-check: verifying frozen samples via check-samples.ps1"
    & pwsh -NoProfile -File $checkSamplesScript
    if ($LASTEXITCODE -ne 0) {
        throw "Post-check check-samples.ps1 failed with exit code $LASTEXITCODE"
    }
}

$modeLabel = if ($Offline) { "OFFLINE CLI (E3D and GUI skipped)" } elseif ($IncludeGui) {
    "CLI + headless Studio + E3D 3.1 readback/CHECK/SAVEWORK"
} else {
    "CLI + E3D 3.1 readback/CHECK/SAVEWORK"
}
Write-Host "[gate] PASS: $modeLabel + verify-recovery + SPAMAP + Lock + Original SHA-256 unchanged"
