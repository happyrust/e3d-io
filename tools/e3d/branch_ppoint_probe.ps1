<#
.SYNOPSIS
  Real E3D 3.1 Design TTY P-point position verification across Corpus Branch_Members
  (.kiro/specs/write-path-phase-4-branch-spamap, task 4.10; requirement 2.8).

.DESCRIPTION
  1. Copies the AMS project to Scratch\AvevaMarineSample (if needed) and resets
     ams8000_0001 and ams7999_0001 from the pinned phase3 snapshots so the E3D
     session reads the exact frozen Corpus bytes without touching live or pinned files.
  2. Uses `e3d-descriptor branch-members` across ams8000_0001 and ams7999_0001
     (with ams5052, ams5053, ams5054, ams6890, ams7000, ams7351 mounted) to select
     >= 20 E3D_Authored_Element Branch_Members covering every occurring reachable
     Branch_Member noun.
  3. Runs a read-only E3D 3.1 TTY macro (`PREC 4 DP`, `=<refno>`, `Q P<n> POS WRT /*`)
     via l3_suite `--check-driver`.
  4. Compares every P-point's world [E, N, U] in millimetres against
     `e3d-descriptor branch-geometry`'s `position_mm`, asserting |dx|, |dy|, |dz| <= 0.1 mm.
  5. Verifies SHA-256 of pinned snapshots and catalogue files is unchanged and writes
     Scratch\probe\branch_ppoint\result.json.
#>
[CmdletBinding()]
param(
    # The frozen copy of the sample project and the pinned write fixtures
    # (tools/mission/sample-freeze.json records both); both are only read.
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$FixturesDir = $(if ($env:E3DIO_WRITE_FIXTURES) { $env:E3DIO_WRITE_FIXTURES } else { 'D:\work\plant-code\e3d-io-samples\phase3' }),
    [string]$Scratch = 'D:\e3dio-gate',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [int]$PerNoun = 2,
    [double]$ToleranceMm = 0.1,
    [int]$QuitGraceSeconds = 20,
    [string[]]$ExtraCatalogues = @(
        'D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000\acp7320_0001',
        'D:\AVEVA\Projects\E3D3.1\ZDJ\ZDJ000\zdj7600_0001'
    )
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $L3Exe)) {
    $fallback = @(
        'D:\Rust\target-l3\debug\l3_suite.exe',
        'D:\Rust\target\release\l3_suite.exe',
        'D:\work\plant-code\old\gen-model\target\debug\l3_suite.exe',
        'D:\work\plant-code\old\gen-model\target\release\l3_suite.exe'
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($fallback) { $L3Exe = $fallback }
}
if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }

$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$copyLeaf = if (Test-Path (Join-Path $Project 'evarsAvevaMarineSample.bat')) { 'AvevaMarineSample' } else { Split-Path $Project -Leaf }
$copy = Join-Path $Scratch $copyLeaf
$runDir = Join-Path $Scratch 'probe\branch_ppoint'
$utf8 = New-Object Text.UTF8Encoding($false)
$forward = { param([string]$p) $p -replace '\\', '/' }

foreach ($req in @($Project, $FixturesDir, $GenModel, $L3Exe, (Join-Path $env:L3_E3D_INSTALL_DIR 'des.exe'))) {
    if (-not (Test-Path $req)) { throw "missing dependency: $req" }
}

if (-not (Test-Path (Join-Path $copy 'ams000\amssys'))) {
    New-Item -ItemType Directory -Force $copy | Out-Null
    robocopy $Project $copy /E /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
}

$pinnedDbs = @('ams8000_0001', 'ams7999_0001')
$beforeHashes = [ordered]@{}
foreach ($dbName in $pinnedDbs) {
    $src = Join-Path $FixturesDir $dbName
    if (-not (Test-Path $src)) { $src = Join-Path $Project "ams000\$dbName" }
    $beforeHashes[$src] = (Get-FileHash $src -Algorithm SHA256).Hash
    Copy-Item $src (Join-Path $copy "ams000\$dbName") -Force
}

$catNames = @('ams5052_0001', 'ams5053_0001', 'ams5054_0001', 'ams6890_0001', 'ams7000_0001', 'ams7351_0001')
$catArgs = @()
foreach ($cn in $catNames) {
    $srcCat = Join-Path $Project "ams000\$cn"
    if (Test-Path $srcCat) { $beforeHashes[$srcCat] = (Get-FileHash $srcCat -Algorithm SHA256).Hash }
    $cp = Join-Path $copy "ams000\$cn"
    $catArgs += @('--catalogue', $cp)
}
$extraEvars = New-Object Collections.Generic.List[string]
foreach ($extra in $ExtraCatalogues) {
    if (-not ($extra -and (Test-Path $extra))) { continue }
    $beforeHashes[$extra] = (Get-FileHash $extra -Algorithm SHA256).Hash
    $dbDir = Split-Path $extra -Parent
    $dbLeaf = Split-Path $dbDir -Leaf
    $projDir = Split-Path $dbDir -Parent
    $projLeaf = Split-Path $projDir -Leaf
    $dstProj = Join-Path $Scratch $projLeaf
    $dstDbDir = Join-Path $dstProj $dbLeaf
    New-Item -ItemType Directory -Force $dstDbDir | Out-Null
    $dbFile = Split-Path $extra -Leaf
    $dstDb = Join-Path $dstDbDir $dbFile
    if (-not (Test-Path $dstDb) -or (Get-Item $dstDb).Length -ne (Get-Item $extra).Length) {
        Copy-Item $extra $dstDb -Force
    }
    foreach ($ctrl in @(Get-ChildItem $dbDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '(com|sys)$' })) {
        $dstCtrl = Join-Path $dstDbDir $ctrl.Name
        if (-not (Test-Path $dstCtrl) -or (Get-Item $dstCtrl).Length -ne $ctrl.Length) {
            Copy-Item $ctrl.FullName $dstCtrl -Force
        }
    }
    $srcEvar = Get-ChildItem $projDir -File -Filter 'evars*.bat' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($srcEvar) {
        $dstEvar = Join-Path $dstProj $srcEvar.Name
        Copy-Item $srcEvar.FullName $dstEvar -Force
        if (-not $extraEvars.Contains($dstEvar)) { $extraEvars.Add($dstEvar) }
    }
    $catArgs += @('--catalogue', $dstDb)
}

New-Item -ItemType Directory -Force $runDir | Out-Null
Remove-Item (Join-Path $runDir '*') -Recurse -Force -ErrorAction SilentlyContinue

function Invoke-Native([scriptblock]$command) {
    $eap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $lines = & $command 2>&1 | ForEach-Object { if ($_ -is [Management.Automation.ErrorRecord]) { $_.Exception.Message } else { [string]$_ } }
        $code = $LASTEXITCODE
    } finally { $ErrorActionPreference = $eap }
    [pscustomobject]@{ Output = (($lines | Where-Object { $_ -ne $null }) -join "`n"); ExitCode = $code }
}

Push-Location $crate
try {
    $build = Invoke-Native { cargo build --quiet --release --bin e3d-descriptor }
    if ($build.ExitCode) { Write-Output $build.Output; throw 'cargo build e3d-descriptor failed' }
    $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    try { $metaJson = & cargo metadata --format-version 1 --no-deps 2>$null | Out-String } finally { $ErrorActionPreference = $eap }
    $targetDir = ($metaJson | ConvertFrom-Json).target_directory
} finally { Pop-Location }
$descriptor = Join-Path $targetDir 'release\e3d-descriptor.exe'

# 1. Discover E3D-authored Branch_Members across ams8000_0001 and ams7999_0001.
$selected = New-Object Collections.Generic.List[object]
$seenRefnos = @{}
$nounCoverage = [ordered]@{}

foreach ($dbName in $pinnedDbs) {
    $dbPath = Join-Path $copy "ams000\$dbName"
    $scan = Invoke-Native { & $descriptor branch-members --db $dbPath @catArgs --per-noun $PerNoun }
    if ($scan.ExitCode) { Write-Output $scan.Output; throw "branch-members failed on $dbName" }
    $parsed = $scan.Output | ConvertFrom-Json
    foreach ($prop in $parsed.nouns.PSObject.Properties) {
        $noun = $prop.Name
        $info = $prop.Value
        if (-not $nounCoverage.Contains($noun)) {
            $nounCoverage[$noun] = [ordered]@{ total_e3d = 0; with_points = 0; unreachable = 0; sampled = 0 }
        }
        $nounCoverage[$noun].total_e3d += [int]$info.total_e3d
        $nounCoverage[$noun].with_points += [int]$info.with_points
        $nounCoverage[$noun].unreachable += [int]$info.unreachable
        foreach ($s in @($info.samples)) {
            $refStr = [string]$s.refno
            if ($seenRefnos.ContainsKey($refStr)) { continue }
            # Verify via canonical `branch-geometry` CLI command (requirement 2.8).
            $bg = Invoke-Native { & $descriptor branch-geometry --db $dbPath --refno $refStr @catArgs --rules confirmed }
            if ($bg.ExitCode) { throw "branch-geometry failed on $refStr ($dbName): $($bg.Output)" }
            $bgJson = $bg.Output | ConvertFrom-Json
            $seenRefnos[$refStr] = $true
            $nounCoverage[$noun].sampled += 1
            $selected.Add([pscustomobject]@{
                db = $dbName
                sesno = [int]$bgJson.sesno
                refno = $refStr
                noun = [string]$bgJson.noun
                p_points = @($bgJson.p_points)
            })
        }
    }
}

if ($selected.Count -lt 20) {
    throw "expected at least 20 sampled Branch_Members, got $($selected.Count)"
}

# Every noun that has at least 1 reachable element with P-points must be covered!
foreach ($noun in $nounCoverage.Keys) {
    if ($nounCoverage[$noun].with_points -gt 0 -and $nounCoverage[$noun].sampled -eq 0) {
        throw "noun $noun has $($nounCoverage[$noun].with_points) reachable elements with P-points but 0 sampled"
    }
}

# 2. Build read-only E3D TTY macro querying Q P<n> POS WRT /* at PREC 4 DP.
$bodyLog = Join-Path $runDir 'ppoint_body.log'
$macroPath = Join-Path $runDir 'branch_ppoint.mac'
$macroLog = Join-Path $runDir 'branch_ppoint.log'
$sb = New-Object Text.StringBuilder
[void]$sb.AppendLine("ALPHA LOG `"$(& $forward $bodyLog)`" OVER")
[void]$sb.AppendLine('PREC 4 DP')
[void]$sb.AppendLine('$P PPOINT-PROBE-BEGIN')
for ($idx = 0; $idx -lt $selected.Count; $idx++) {
    $item = $selected[$idx]
    [void]$sb.AppendLine("`$P [ELEM-$idx-BEGIN] $($item.refno) $($item.noun)")
    [void]$sb.AppendLine("=$($item.refno)")
    [void]$sb.AppendLine('handle any')
    [void]$sb.AppendLine("  `$P [ELEM-$idx-NAV-ERR] `$!!error.text")
    [void]$sb.AppendLine('endhandle')
    foreach ($pt in $item.p_points) {
        $n = [int]$pt.number
        [void]$sb.AppendLine("`$P [PT-$idx-$n-BEGIN]")
        [void]$sb.AppendLine("Q P$n POS WRT /*")
        [void]$sb.AppendLine('handle any')
        [void]$sb.AppendLine("  `$P [PT-$idx-$n-ERR] `$!!error.text")
        [void]$sb.AppendLine('endhandle')
        [void]$sb.AppendLine("`$P [PT-$idx-$n-END]")
    }
    [void]$sb.AppendLine("`$P [ELEM-$idx-END]")
}
[void]$sb.AppendLine('$P PPOINT-PROBE-END')
[void]$sb.AppendLine('ALPHA LOG END')
[void]$sb.AppendLine("ALPHA LOG `"$(& $forward $macroLog)`" OVER")
[void]$sb.AppendLine('$P PPOINT-PROBE-DONE')
[void]$sb.AppendLine('ALPHA LOG END')
Set-Content -Path $macroPath -Value $sb.ToString() -Encoding ASCII

# 3. Run through l3_suite --check-driver (read-only session).
$driverOut = Join-Path $runDir 'driver-out'
New-Item -ItemType Directory -Force $driverOut | Out-Null
$targetDb = Join-Path $copy 'ams000\ams8000_0001'
$driverArgs = @('--check-driver', $macroPath, '--project-dir', $copy, '--output', $driverOut, '--target-db-file', $targetDb, '--aios-project', 'e3dio-ppoint-probe')
if ($extraEvars.Count -gt 0) {
    $probeEvars = Join-Path $runDir 'probe_evars.bat'
    $evLines = @("call `"$(Join-Path $copy "evars$copyLeaf.bat")`"")
    foreach ($ev in $extraEvars) { $evLines += "call `"$ev`"" }
    Set-Content -Path $probeEvars -Value ($evLines -join "`r`n") -Encoding ASCII
    $driverArgs += @('--project-evar', $probeEvars)
}
$driverStdout = Join-Path $runDir 'driver.stdout.txt'
$driverStderr = Join-Path $runDir 'driver.stderr.txt'
$prevAllow = $env:L3_ALLOW_EXISTING_E3D_SESSION
$env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
try {
    $driver = Start-Process -FilePath $L3Exe -ArgumentList ($driverArgs | ForEach-Object { "`"$_`"" }) -WorkingDirectory $GenModel -NoNewWindow -PassThru -RedirectStandardOutput $driverStdout -RedirectStandardError $driverStderr
} finally {
    if ($null -eq $prevAllow) { Remove-Item Env:\L3_ALLOW_EXISTING_E3D_SESSION -ErrorAction SilentlyContinue } else { $env:L3_ALLOW_EXISTING_E3D_SESSION = $prevAllow }
}
$null = $driver.Handle
$wrappers = Join-Path $GenModel 'output\l3-suite'
function Get-Wrappers { @(Get-ChildItem $wrappers -Directory -Filter "driver-$($driver.Id)-*" -ErrorAction SilentlyContinue) }
function Read-Marker([IO.DirectoryInfo]$dir, [string]$file) { [string](Get-Content (Join-Path $dir.FullName $file) -Raw -ErrorAction SilentlyContinue) }
function Stop-E3dSession([IO.DirectoryInfo]$dir) {
    $desPid = 0
    if (-not [int]::TryParse((Read-Marker $dir 'driver.pid').Trim(), [ref]$desPid)) { return $false }
    if ((Get-Process -Id $desPid -ErrorAction SilentlyContinue).ProcessName -ne 'des') { return $false }
    Get-CimInstance Win32_Process -Filter "ParentProcessId=$desPid" | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Stop-Process -Id $desPid -Force -ErrorAction SilentlyContinue
    $true
}
$doneSince = @{}
$stoppedE3d = @()
try {
    while (-not $driver.HasExited) {
        foreach ($dir in Get-Wrappers) {
            if ($stoppedE3d -contains $dir.Name -or (Read-Marker $dir 'driver-done.log') -notmatch 'L3-DONE') { continue }
            if (-not $doneSince.ContainsKey($dir.Name)) { $doneSince[$dir.Name] = Get-Date }
            if (((Get-Date) - $doneSince[$dir.Name]).TotalSeconds -ge $QuitGraceSeconds -and (Stop-E3dSession $dir)) { $stoppedE3d += $dir.Name }
        }
        Start-Sleep -Milliseconds 500
    }
} finally {
    if (-not $driver.HasExited) {
        foreach ($dir in Get-Wrappers) { [void](Stop-E3dSession $dir) }
        Stop-Process -Id $driver.Id -Force -ErrorAction SilentlyContinue
    }
}
$driver.WaitForExit()

if (-not (Test-Path $bodyLog)) {
    throw "E3D did not write $bodyLog (driver exit $($driver.ExitCode))"
}
$logText = [IO.File]::ReadAllText($bodyLog)

function Parse-E3dWorldPos([string]$block) {
    $m = [regex]::Match($block, '([EW])\s*(-?\d+(?:\.\d+)?)\s*(?:mm)?\s+([NS])\s*(-?\d+(?:\.\d+)?)\s*(?:mm)?\s+([UD])\s*(-?\d+(?:\.\d+)?)')
    if (-not $m.Success) { return $null }
    $x = [double]::Parse($m.Groups[2].Value, [Globalization.CultureInfo]::InvariantCulture)
    if ($m.Groups[1].Value -eq 'W') { $x = -$x }
    $y = [double]::Parse($m.Groups[4].Value, [Globalization.CultureInfo]::InvariantCulture)
    if ($m.Groups[3].Value -eq 'S') { $y = -$y }
    $z = [double]::Parse($m.Groups[6].Value, [Globalization.CultureInfo]::InvariantCulture)
    if ($m.Groups[5].Value -eq 'D') { $z = -$z }
    @($x, $y, $z)
}

# 4. Compare every P-point and enforce <= ToleranceMm per axis.
$comparisons = @()
$failures = @()
$maxAbsDelta = 0.0
$totalPoints = 0

for ($idx = 0; $idx -lt $selected.Count; $idx++) {
    $item = $selected[$idx]
    $ptRows = @()
    foreach ($pt in $item.p_points) {
        $n = [int]$pt.number
        $pat = "(?s)\[PT-$idx-$n-BEGIN\](.*?)\[PT-$idx-$n-END\]"
        $sec = [regex]::Match($logText, $pat)
        if (-not $sec.Success) {
            $failures += "$($item.refno) ($($item.noun)) P$n missing log block"
            continue
        }
        $block = $sec.Groups[1].Value
        if ($block -match "\[PT-$idx-$n-ERR\]") {
            $failures += "$($item.refno) ($($item.noun)) P$n E3D error: $($block.Trim())"
            continue
        }
        $e3dPos = Parse-E3dWorldPos $block
        if ($null -eq $e3dPos) {
            $failures += "$($item.refno) ($($item.noun)) P$n unparseable position: $($block.Trim())"
            continue
        }
        $ioPos = @([double]$pt.position_mm[0], [double]$pt.position_mm[1], [double]$pt.position_mm[2])
        $dx = [Math]::Abs($e3dPos[0] - $ioPos[0])
        $dy = [Math]::Abs($e3dPos[1] - $ioPos[1])
        $dz = [Math]::Abs($e3dPos[2] - $ioPos[2])
        $dMax = [Math]::Max($dx, [Math]::Max($dy, $dz))
        if ($dMax -gt $maxAbsDelta) { $maxAbsDelta = $dMax }
        $totalPoints += 1
        $ok = ($dx -le $ToleranceMm -and $dy -le $ToleranceMm -and $dz -le $ToleranceMm)
        if (-not $ok) {
            $failures += "$($item.refno) ($($item.noun)) P$n delta=($dx, $dy, $dz) mm exceeds $ToleranceMm mm (e3d=$($e3dPos -join ',') io=$($ioPos -join ','))"
        }
        $ptRows += [ordered]@{
            number = $n
            catalogue = [string]$pt.catalogue
            e3d_mm = $e3dPos
            e3dio_mm = $ioPos
            abs_delta_mm = @([Math]::Round($dx, 6), [Math]::Round($dy, 6), [Math]::Round($dz, 6))
            max_abs_delta_mm = [Math]::Round($dMax, 6)
            ok = $ok
        }
    }
    $comparisons += [ordered]@{
        db = $item.db
        sesno = $item.sesno
        refno = $item.refno
        noun = $item.noun
        points = $ptRows
    }
}

foreach ($src in $beforeHashes.Keys) {
    $afterHash = (Get-FileHash $src -Algorithm SHA256).Hash
    if ($afterHash -ne $beforeHashes[$src]) {
        $failures += "source file mutated: $src"
    }
}

$outJson = [ordered]@{
    elements_checked = $selected.Count
    points_checked = $totalPoints
    nouns_with_points_covered = @($nounCoverage.Keys | Where-Object { $nounCoverage[$_].sampled -gt 0 })
    nouns_summary = $nounCoverage
    tolerance_mm = $ToleranceMm
    max_abs_delta_mm = [Math]::Round($maxAbsDelta, 6)
    e3d_command = 'PREC 4 DP; =<refno>; Q P<n> POS WRT /*'
    failures = $failures
    elements = $comparisons
}
[IO.File]::WriteAllText((Join-Path $runDir 'result.json'), ($outJson | ConvertTo-Json -Depth 10), $utf8)

Write-Output ("branch_ppoint_probe: elements={0}, points={1}, nouns={2} ({3}), max_abs_delta={4} mm (limit {5} mm)" -f $selected.Count, $totalPoints, $outJson.nouns_with_points_covered.Count, ($outJson.nouns_with_points_covered -join ','), $outJson.max_abs_delta_mm, $ToleranceMm)
if ($failures.Count -gt 0) {
    foreach ($f in $failures) { Write-Output "FAIL $f" }
    exit 1
}
Write-Output 'PASS branch_ppoint_probe'
exit 0
