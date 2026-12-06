<#
.SYNOPSIS
  B3 create gate (docs/plans/2026-12-03-full-database-write-out-plan.md §4 B3): ADMIN makes
  an empty DESI database on a project copy, e3d-io's `e3d-write create` file of the same
  DBNO replaces it, and a real E3D 3.1 Design session enters the MDB, sees the WORLD,
  creates a SITE under it and SAVEWORKs; e3d-io then reads E3D's session back.

.DESCRIPTION
  Not yet run: written while ADMIN's CREATE TEAM / CREATE DB fail on this machine with
  (47,15) (docs/evidence/2026-12-06-core-dll-db-create.md, "ADMIN 探针"). Take the build
  lock, then the live lock (setup-notes/e3d-io-write-coordination.md), before running it.

  1. $Scratch\project\<project> is reset from -Project (robocopy /MIR, without amspic and
     amsdrg); -Project is only read, and tools/mission/check-samples.ps1 runs before and
     after.
  2. ADMIN (adm.exe -batch -tty through gen-model's scripts/e3d/run_admin_entrymacro.bat,
     the way create_probe.ps1 starts it; the macro is called with $M from the entry macro
     and the session ends with FINISH): CREATE TEAM, CREATE DB <team>/<name> DESI ACCESS
     Multiwrite CLAIM IMPLICIT DBNO <n>, CREATE MDB, SET MDB, ADD, CURRENT. The macro log
     must say B3-CREATED and B3-DONE and no B3-ERROR, and <code>000\<code><nnnn>_0001 must
     be new.
  3. ADMIN's file is kept as $Scratch\out\admin-made\, and `e3d-write create --dbno <n>
     --sub-type <s>` writes the stand-in, which is copied over it.
  4. Design (gen-model's l3_suite --check-driver, --e3d-mdb /<mdb>): Q MEM at the WORLD,
     NEW SITE /E3DIO-B3-GATE, SAVEWORK. The log must hold B3-WORLD, B3-MEMBERS, B3-SAVED and
     no B3-ERROR.
  5. `e3d-descriptor sessions` on the stand-in must list a session after 2 that is not a
     reason-15 meta session, and no line of the session's logs may carry an E3D error
     code "(n,m)".

  Exit 0 when all five hold. $Scratch\results.json records the hashes and the verdicts.

.EXAMPLE
  pwsh -NoProfile -File tools/e3d/create_gate.ps1
  pwsh -NoProfile -File tools/e3d/create_gate.ps1 -Dbno 6902 -Keep
#>
[CmdletBinding()]
param(
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$ProjectCode = 'AMS',
    [string]$Scratch = 'D:\e3dio-b3',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$AdminDir = 'E:\reverse\e3d\admin180_runtime\Administration1.8',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [int]$Dbno = 6901,
    # SUBTYP: 1 in a Marine project such as AvevaMarineSample.
    [int]$SubType = 1,
    [string]$Team = 'B3GATE',
    [string]$DbName = 'DESIA',
    [string]$Mdb = 'B3GATE',
    [int]$TimeoutSeconds = 300,
    # Keep the project copy afterwards (it is removed by default; D: is short of room).
    [switch]$Keep
)

$ErrorActionPreference = 'Stop'
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$utf8 = [Text.UTF8Encoding]::new($false)
$projectName = Split-Path $Project -Leaf
$projectsDir = Join-Path $Scratch 'project'
$copy = Join-Path $projectsDir $projectName
$outDir = Join-Path $Scratch 'out'
$launcher = Join-Path $GenModel 'scripts\e3d\run_admin_entrymacro.bat'
$dbFile = '{0}{1:D4}_0001' -f $ProjectCode.ToLowerInvariant(), $Dbno
$worldWord0 = ($Dbno -band 0x1FFF) -bor ((($Dbno -band 0x3E000) -bor 1) -shl 13)
$forward = { param([string]$p) $p.Replace('\', '/') }
$verdict = [ordered]@{ admin = $null; replaced = $null; design = $null; readback = $null; errors = $null }

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

function Get-Listing([string]$dir) {
    $map = @{}
    foreach ($f in Get-ChildItem -LiteralPath $dir -File) { $map[$f.Name] = "$($f.Length)/$($f.LastWriteTimeUtc.Ticks)" }
    $map
}

$adminMacro = @"
-- B3 create gate, ADMIN half (tools/e3d/create_gate.ps1): the empty database the
-- e3d-io file stands in for.
ALPHA LOG "{{LOG}}" OVER
`$P B3-ALIVE
CREATE TEAM $Team
handle any
  `$P B3-INFO team `$!!error.text
endhandle
CREATE DB $Team/$DbName DESI ACCESS Multiwrite CLAIM IMPLICIT DBNO $Dbno
handle any
  `$P B3-ERROR create db `$!!error.text
elsehandle none
  `$P B3-CREATED $Dbno
endhandle
CREATE MDB /$Mdb DESCRIPTION |e3d-io B3 create gate|
handle any
  `$P B3-ERROR create mdb `$!!error.text
endhandle
SET MDB /$Mdb
handle any
  `$P B3-ERROR set mdb `$!!error.text
endhandle
ADD $Team/$DbName
handle any
  `$P B3-ERROR add `$!!error.text
endhandle
CURRENT $Team/$DbName 1
handle any
  `$P B3-ERROR current `$!!error.text
endhandle
`$P B3-DONE
ALPHA LOG END
"@

$designMacro = @"
-- B3 create gate, Design half (tools/e3d/create_gate.ps1): the WORLD of the database
-- e3d-io wrote, a SITE under it, SAVEWORK.
ALPHA LOG "{{LOG}}" OVER
`$P B3-DESIGN-BEGIN
=$worldWord0/0
handle any
  `$P B3-ERROR nav world `$!!error.text
elsehandle none
  `$P B3-WORLD `$!!ce.refno `$!!ce.type
  `$P B3-MEMBERS `$!!ce.members.size()
  Q MEM
  NEW SITE /E3DIO-B3-GATE
  handle any
    `$P B3-ERROR new site `$!!error.text
  elsehandle none
    SAVEWORK
    handle any
      `$P B3-ERROR savework `$!!error.text
    elsehandle none
      `$P B3-SAVED
      Q SESSION
    endhandle
  endhandle
endhandle
`$P B3-DESIGN-END
ALPHA LOG END
ALPHA LOG "{{MACROLOG}}" OVER
`$P E3DIO-GATE-DONE create gate, see {{LOG}}
ALPHA LOG END
"@

foreach ($required in @($Project, $launcher, (Join-Path $AdminDir 'adm.exe'), (Join-Path $InstallDir 'des.exe'))) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}
if (-not (Test-Path -LiteralPath $L3Exe)) {
    $fallback = @('D:\Rust\target-l3\debug\l3_suite.exe', 'D:\Rust\target\release\l3_suite.exe', (Join-Path $GenModel 'target\debug\l3_suite.exe')) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $fallback) { throw "missing: $L3Exe" }
    $L3Exe = $fallback
}
$busy = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
if ($busy) { throw ('an AVEVA process is running: ' + (($busy | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
# cmd.exe expands no variable longer than 8191 characters (parity_matrix.ps1).
$seen = @{}
$env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
if ($env:PATH.Length -gt 7000) { throw "PATH is still $($env:PATH.Length) characters after de-duplication" }

$build = & cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path (Join-Path $crate 'Cargo.toml') 2>&1 | Out-String
if ($LASTEXITCODE) { throw "cargo build failed:`n$build" }
$writeExe = Join-Path $crate 'target\debug\e3d-write.exe'
$descriptorExe = Join-Path $crate 'target\debug\e3d-descriptor.exe'
if (-not (Test-Path $writeExe)) { $writeExe = 'D:\Rust\target\debug\e3d-write.exe'; $descriptorExe = 'D:\Rust\target\debug\e3d-descriptor.exe' }

Invoke-SampleGuard 'before the gate'
try {
    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Force $outDir, $copy | Out-Null

    # 1. The project copy.
    robocopy $Project $copy /MIR /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    $db000 = Join-Path $copy ('{0}000' -f $ProjectCode.ToLowerInvariant())
    $target = Join-Path $db000 $dbFile
    if (Test-Path -LiteralPath $target) { throw "$target is already in the project; pick another -Dbno" }
    $before = Get-Listing $db000

    # 2. ADMIN makes the empty database.
    $adminOut = Join-Path $outDir 'admin'
    New-Item -ItemType Directory -Force $adminOut | Out-Null
    $adminLog = Join-Path $adminOut 'admin_pml.log'
    $rendered = Join-Path $adminOut 'create_gate_admin.mac'
    Set-Content -LiteralPath $rendered -Encoding ASCII -Value $adminMacro.Replace('{{LOG}}', (& $forward $adminLog))
    $entry = Join-Path $adminOut 'entry.mac'
    Set-Content -LiteralPath $entry -Encoding ASCII -Value @(('$M "' + (& $forward $rendered) + '"'), 'FINISH')
    $saved = @{}
    $names = @('L3_E3D_INSTALL_DIR', 'L3_E3D_PROJECTS_DIR', 'L3_E3D_PROJECT', 'L3_E3D_PROJECT_NAME', 'L3_E3D_PID_FILE', 'L3_E3D_TIMEOUT_SECONDS', 'AVEVA_LICENSE_SERVER_LIST', 'AVEVA_CONNECT_LOGIN', 'AVEVA_CONNECT_ACCESS_TOKEN', 'AVEVA_CONNECT_REFRESH_TOKEN')
    foreach ($name in $names) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    try {
        $env:L3_E3D_INSTALL_DIR = $AdminDir
        $env:L3_E3D_PROJECTS_DIR = $projectsDir
        $env:L3_E3D_PROJECT = $ProjectCode
        $env:L3_E3D_PROJECT_NAME = $projectName
        $env:L3_E3D_PID_FILE = Join-Path $adminOut 'adm.pid'
        $env:L3_E3D_TIMEOUT_SECONDS = [string]$TimeoutSeconds
        foreach ($name in $names[6..9]) { [Environment]::SetEnvironmentVariable($name, $null) }
        $console = & cmd.exe /c "`"$launcher`" `"$(& $forward $entry)`"" 2>&1 | Out-String
    } finally {
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }
    [IO.File]::WriteAllText((Join-Path $adminOut 'launcher.txt'), $console, $utf8)
    $adminText = if (Test-Path -LiteralPath $adminLog) { Get-Content -LiteralPath $adminLog -Raw } else { '' }
    $adminErrors = @($adminText -split '\r?\n' | Where-Object { $_ -match 'B3-ERROR' })
    $new = @((Get-Listing $db000).Keys | Where-Object { -not $before.ContainsKey($_) })
    $verdict.admin = if (-not $adminText) { 'the ADMIN macro wrote no log' }
        elseif ($adminErrors) { $adminErrors -join ' | ' }
        elseif ($adminText -notmatch "B3-CREATED $Dbno" -or $adminText -notmatch 'B3-DONE') { 'no B3-CREATED / B3-DONE in the ADMIN log' }
        elseif ($new -notcontains $dbFile) { "ADMIN made no $dbFile (new: $($new -join ', '))" }
        else { 'ok' }
    Write-Output "ADMIN: $($verdict.admin)"
    if ($verdict.admin -ne 'ok') { throw "ADMIN half failed: $($verdict.admin)" }

    # 3. e3d-io's file takes the place of ADMIN's.
    $adminMade = Join-Path $outDir "admin-made\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $adminMade) | Out-Null
    Copy-Item -LiteralPath $target $adminMade
    $standIn = Join-Path $outDir "e3d-io\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $standIn) | Out-Null
    $created = & $writeExe create --db $standIn --dbno $Dbno --sub-type $SubType 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write create failed:`n$created" }
    Copy-Item -LiteralPath $standIn $target -Force
    $verdict.replaced = [ordered]@{
        admin_made = (Get-FileHash -LiteralPath $adminMade).Hash
        e3d_io = (Get-FileHash -LiteralPath $standIn).Hash
        in_project = (Get-FileHash -LiteralPath $target).Hash
    }
    Write-Output "replaced $dbFile`n$created"

    # 4. Design enters the MDB, sees the WORLD, makes a SITE and saves.
    $designOut = Join-Path $outDir 'design'
    New-Item -ItemType Directory -Force $designOut | Out-Null
    $designLog = Join-Path $designOut 'create_gate_design.log'
    $designMac = Join-Path $designOut 'create_gate_design.mac'
    Set-Content -LiteralPath $designMac -Encoding ASCII -Value $designMacro.Replace('{{LOG}}', (& $forward $designLog)).Replace('{{MACROLOG}}', (& $forward ([IO.Path]::ChangeExtension($designMac, '.log.summary'))))
    if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
    $previous = $env:L3_ALLOW_EXISTING_E3D_SESSION
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        # The shadow install dies dirty in DLL_PROCESS_DETACH and says so on stderr
        # (parity_gate.ps1); the logs and the database are the verdict.
        $ErrorActionPreference = 'Continue'
        $driverArgs = @('--check-driver', $designMac, '--project-dir', $copy, '--e3d-mdb', "/$Mdb", '--output', $designOut,
            '--target-db-file', $target, '--target-dbnum', $Dbno, '--aios-project', 'e3dio-create-gate')
        & $L3Exe @driverArgs 2>&1 | Tee-Object -FilePath (Join-Path $designOut 'l3_suite.stdout.txt') | Select-Object -First 5
        $driverExit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
        if ($null -eq $previous) { Remove-Item Env:\L3_ALLOW_EXISTING_E3D_SESSION -ErrorAction SilentlyContinue } else { $env:L3_ALLOW_EXISTING_E3D_SESSION = $previous }
    }
    $designText = if (Test-Path -LiteralPath $designLog) { Get-Content -LiteralPath $designLog -Raw } else { '' }
    $designErrors = @($designText -split '\r?\n' | Where-Object { $_ -match 'B3-ERROR' })
    $verdict.design = if (-not $designText) { "the Design macro wrote no log (driver exit $driverExit)" }
        elseif ($designErrors) { $designErrors -join ' | ' }
        elseif ($designText -notmatch 'B3-WORLD' -or $designText -notmatch 'B3-MEMBERS' -or $designText -notmatch 'B3-SAVED') { 'no B3-WORLD / B3-MEMBERS / B3-SAVED in the Design log' }
        else { 'ok' }
    Write-Output "Design: $($verdict.design)"

    # 5. e3d-io reads E3D's session back; no E3D error in the session's logs.
    $sessions = (& $descriptorExe sessions --db $target | ConvertFrom-Json).sessions
    $e3dSession = @($sessions | Where-Object { $_.sesno -gt 2 -and $_.tail.reason -ne 15 } | Select-Object -First 1)
    $verdict.readback = if ($e3dSession) { "session $($e3dSession.sesno) by '$($e3dSession.user)': '$($e3dSession.comment)'" } else { $null }
    Write-Output "read back: $(if ($verdict.readback) { $verdict.readback } else { 'no E3D session after 2' })"
    $errorLines = @(Get-ChildItem -LiteralPath $outDir -Recurse -File -Include *.log, *.txt |
        ForEach-Object { Select-String -LiteralPath $_.FullName -Pattern '\(\d+,\d+\)' -ErrorAction SilentlyContinue } |
        Where-Object { $_.Line -notmatch 'B3-INFO' } | ForEach-Object { "$($_.Path | Split-Path -Leaf):$($_.LineNumber): $($_.Line.Trim())" })
    $verdict.errors = $errorLines
    foreach ($line in $errorLines) { Write-Output "  E3D error: $line" }
} finally {
    $summary = [ordered]@{
        schema = 'e3dio-create-gate/v1'
        finished_at = [DateTimeOffset]::Now.ToString('o')
        project = $Project; dbno = $Dbno; file = $dbFile; mdb = "/$Mdb"; world = "$worldWord0/0"
        verdict = $verdict
    }
    New-Item -ItemType Directory -Force $Scratch | Out-Null
    [IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 6), $utf8)
    $leftover = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($leftover) { Write-Output ('left running: ' + (($leftover | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
    if (-not $Keep -and (Test-Path -LiteralPath $projectsDir)) { Remove-Item -LiteralPath $projectsDir -Recurse -Force }
    Invoke-SampleGuard 'after the gate'
}

$pass = $verdict.admin -eq 'ok' -and $verdict.design -eq 'ok' -and $verdict.readback -and -not $verdict.errors
Write-Output $(if ($pass) { "PASS create gate: E3D entered /$Mdb, saw WORLD $worldWord0/0, saved a SITE, and e3d-io read the session back" } else { 'FAIL create gate; see results.json' })
exit $(if ($pass) { 0 } else { 1 })
