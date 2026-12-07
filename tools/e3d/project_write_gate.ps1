[CmdletBinding()]
param(
    [string]$OriginalProject = "D:\AVEVA\Projects\E3D3.1\AvevaMarineSample",
    [string]$OriginalRoot = "D:\AVEVA\Projects\E3D3.1",
    [string]$WorkRoot = "D:\e3dio-ams-gate",
    [string]$E3dInstallDir = "E:\reverse\e3d\shadow_e3d31_gen_model_test",
    [string]$E3dRunner = "D:\work\plant-code\old\gen-model\scripts\e3d\run_ams_c_entrymacro.bat"
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$studioRoot = (Resolve-Path (Join-Path $repoRoot "..\e3d-studio")).Path
$e3dWriteExe = Join-Path $repoRoot "target\debug\e3d-write.exe"
$e3dDescExe = Join-Path $repoRoot "target\debug\e3d-descriptor.exe"
$e3dStudioExe = Join-Path $studioRoot "target\debug\e3d-studio.exe"
$schemaDir = Join-Path $repoRoot "schema\e3d31"

foreach ($exe in @($e3dWriteExe, $e3dDescExe, $e3dStudioExe, $E3dRunner)) {
    if (-not (Test-Path $exe)) {
        throw "Required binary/script missing: $exe"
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
if (Test-Path $WorkRoot) {
    Remove-Item -Recurse -Force $WorkRoot
}
New-Item -ItemType Directory -Path $sandboxProject -Force | Out-Null
$robocopyArgs = @($OriginalProject, $sandboxProject, "/E", "/XD", "amspic", "amsdrg", "/NFL", "/NDL", "/NJH", "/NJS", "/NC", "/NS", "/NP")
& robocopy @robocopyArgs | Out-Null
if ($LASTEXITCODE -ge 8) {
    throw "robocopy sandbox failed with exit code $LASTEXITCODE"
}
$gateTemp = Join-Path $WorkRoot "gate_artifacts"
New-Item -ItemType Directory -Path $gateTemp -Force | Out-Null

$db8000 = Join-Path $sandboxProject "ams000\ams8000_0001"
$db7999 = Join-Path $sandboxProject "ams000\ams7999_0001"
$db7997 = Join-Path $sandboxProject "ams000\ams7997_0001"

function Invoke-ProjectApply {
    param(
        [string]$Name,
        [string]$Target,
        [object]$OpsObj,
        [string[]]$ExtraArgs = @()
    )
    $opsFile = Join-Path $gateTemp "$Name.ops.json"
    $repFile = Join-Path $gateTemp "$Name.report.json"
    ($OpsObj | ConvertTo-Json -Depth 10) | Set-Content -Path $opsFile -Encoding UTF8
    $args = @(
        "project-apply",
        "--root", $WorkRoot,
        "--root", $OriginalRoot,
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
    & $e3dWriteExe @args
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        throw "project-apply [$Name] failed with exit code $code (see $repFile)"
    }
    return (Get-Content -Raw $repFile | ConvertFrom-Json)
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

$hdr7999Before = & $e3dDescExe header --schema $schemaDir --db $db7999 | ConvertFrom-Json
$base7999 = [int]$hdr7999Before.selected_session_number

Write-Host "[gate] Step 2: CLI fitted SPEC BRAN + cross-DB NOZZ connection (7999 <-> 7997)"
$repConn = Invoke-ProjectApply -Name "cli_conn" -Target "24383/66458" -OpsObj @{
    kind = "create_branch"
    name = "/GATE-CLI-CONN"
    head = @{ mode = "connect_to"; target = "24381/57710"; ppoint = 1; write_peer_cref = $true }
    tail = @{ mode = "explicit"; pos = @(12000.0, 9341.29, -4004.8); dir = @(-1.0, 0.0, 0.0); bore = 65.0; con = "FBD" }
    members = @(
        @{
            noun = "ELBO"
            pos = @(10800.0, 9341.29, -4004.8)
            ori = @(0.0, 0.0, 0.0)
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
if ($null -eq $repMerged.commit.merged_onto) {
    throw "Expected old-base merge to record merged_onto"
}
$cliMergedBran = $repMerged.branch

Write-Host "[gate] Step 4: GUI e3d-studio --headless-commit on ams8000_0001"
$guiSpec = Join-Path $gateTemp "gui.spec.json"
$guiReport = Join-Path $gateTemp "gui.report.json"
(@{
    roots = @($WorkRoot, $OriginalRoot)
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
& $e3dStudioExe --headless-commit $guiSpec --report $guiReport
if ($LASTEXITCODE -ne 0) {
    throw "e3d-studio --headless-commit failed with exit code $LASTEXITCODE"
}
$repGui = Get-Content -Raw $guiReport | ConvertFrom-Json
$guiBran = $repGui.branch

Write-Host "[gate] Step 5: Verify sentinel lock refusal (0x7FFFFFF6FFFFFFFF)"
$hash8000BeforeLock = (Get-FileHash -Algorithm SHA256 $db8000).Hash
$lockStream = [System.IO.File]::Open($db8000, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::ReadWrite)
$lockOffset = [Int64]0x7FFFFFF6FFFFFFFF
$lockStream.Lock($lockOffset, 1)
try {
    $lockOps = Join-Path $gateTemp "locked.ops.json"
    (@{ kind = "create_branch"; name = "/GATE-LOCK-SHOULD-FAIL" } | ConvertTo-Json) | Set-Content -Path $lockOps -Encoding UTF8
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $lockOut = & $e3dWriteExe project-apply --root $WorkRoot --root $OriginalRoot --project AMS --mdb /ALL --schema $schemaDir --target 24384/2516 --ops $lockOps 2>&1 | Out-String
    $lockCode = $LASTEXITCODE
    $ErrorActionPreference = $prevPref
    if ($lockCode -eq 0) {
        throw "Locked DB write unexpectedly succeeded"
    }
    if ($lockOut -notmatch "sentinel lock|Locked") {
        throw "Locked DB failure did not report sentinel lock: $lockOut"
    }
}
finally {
    $lockStream.Unlock($lockOffset, 1)
    $lockStream.Dispose()
}
$hash8000AfterLock = (Get-FileHash -Algorithm SHA256 $db8000).Hash
if ($hash8000BeforeLock -ne $hash8000AfterLock) {
    throw "Locked DB refusal modified ams8000_0001 bytes"
}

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
    "CHECK CE",
    "handle any",
    "  `$P CHECK-CONN-ERR `$!!error.text",
    "endhandle",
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
    "CHECK CE",
    "handle any",
    "  `$P CHECK-NOZZ-ERR `$!!error.text",
    "endhandle",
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
    "ALPHA LOG END",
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
    "ALPHA LOG END",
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

$env:L3_E3D_INSTALL_DIR = $E3dInstallDir
$env:L3_E3D_PROJECTS_DIR = $WorkRoot
$env:L3_E3D_PROJECT = "AMS"
$env:L3_E3D_PROJECT_NAME = "AvevaMarineSample"
$env:L3_E3D_LOGIN = "SYSTEM/XXXXXX"
$env:L3_E3D_MDB = "/ALL"
$env:L3_E3D_PROJECT_EVAR = (Join-Path $sandboxProject "evarsAvevaMarineSample.bat")
& cmd /c $E3dRunner ($macroPath -replace '\\', '/')
if ($LASTEXITCODE -ne 0) {
    throw "Real E3D TTY exited with code $LASTEXITCODE"
}

$t1 = Get-Content -Raw (Join-Path $gateTemp "tty_empty.log")
$t2 = Get-Content -Raw (Join-Path $gateTemp "tty_conn.log")
$t3 = Get-Content -Raw (Join-Path $gateTemp "tty_merged.log")
$t4 = Get-Content -Raw (Join-Path $gateTemp "tty_gui.log")
$t5 = Get-Content -Raw (Join-Path $gateTemp "tty_savework.log")
Write-Host "=== E3D TTY Readback Samples ==="
Write-Host $t1
Write-Host $t2
Write-Host $t3
Write-Host $t4
Write-Host $t5

foreach ($logText in @($t1, $t2, $t3, $t4, $t5)) {
    if ($logText -match "NAV-.*-ERR|CHECK-.*-ERR") {
        throw "E3D TTY log reported navigation or CHECK error: $logText"
    }
}
foreach ($pair in @(
    @($t1, "/GATE-CLI-EMPTY"),
    @($t2, "/GATE-CLI-CONN"),
    @($t2, "Href NOZZLE 1"),
    @($t2, "Cref /GATE-CLI-CONN"),
    @($t2, "FBD"),
    @($t2, "ELBO"),
    @($t3, "/GATE-CLI-MERGED"),
    @($t4, "/GATE-GUI-BRAN"),
    @($t5, "E3D-GATE-TOUCHED")
)) {
    if ($pair[0] -notmatch [regex]::Escape($pair[1])) {
        throw "E3D TTY log missing expected text '$($pair[1])'"
    }
}
if ($t1 -notmatch "65(\.00)?mm" -or $t2 -notmatch "true") {
    throw "E3D TTY log failed bore/LHEA check"
}
if ($t5 -match "not saved|Database locked") {
    throw "E3D SAVEWORK log contains error: $t5"
}

Write-Host "[gate] Step 7: spamap-check --rules confirmed on all created BRANs"
$catArgs = @(
    "--catalogue", (Join-Path $sandboxProject "ams000\ams5052_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams5053_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams5054_0001"),
    "--catalogue", (Join-Path $sandboxProject "ams000\ams7000_0001")
)
foreach ($pair in @(
    @($db8000, $cliEmptyBran),
    @($db8000, $guiBran),
    @($db7999, $cliConnBran),
    @($db7999, $cliMergedBran)
)) {
    $args = @("spamap-check", "--input", $pair[0], "--refno", $pair[1], "--schema", $schemaDir, "--rules", "confirmed") + $catArgs
    $scOut = & $e3dDescExe @args | Out-String
    if ($LASTEXITCODE -ne 0) {
        throw "spamap-check failed on $($pair[1]): $scOut"
    }
    $scJson = $scOut | ConvertFrom-Json
    if ([int]$scJson.counterexamples -ne 0) {
        throw "spamap-check reported $($scJson.counterexamples) counterexamples on $($pair[1])"
    }
}

foreach ($rel in $protectedFiles) {
    $full = Join-Path $OriginalProject $rel
    $after = (Get-FileHash -Algorithm SHA256 $full).Hash
    if ($after -ne $hashesBefore[$rel]) {
        throw "PROTECTED ORIGINAL SAMPLE MODIFIED: $rel"
    }
}
Write-Host "[gate] PASS: CLI + GUI + E3D 3.1 readback/CHECK/SAVEWORK + SPAMAP + Lock + Original SHA-256 unchanged"
