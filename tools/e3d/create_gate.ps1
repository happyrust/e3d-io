<#
.SYNOPSIS
  B3 create gate (docs/plans/2026-12-03-full-database-write-out-plan.md §4 B3): e3d-io's
  `e3d-write create` file takes the place of a DESI database a project copy already lists
  in an MDB, and a real E3D 3.1 Design session enters that MDB, sees the new WORLD, makes
  a SITE under it and SAVEWORKs; e3d-io then reads E3D's session back.

.DESCRIPTION
  No ADMIN step. ADMIN refuses CREATE DB, ADD and REVERT on this machine with (47,15)
  (docs/evidence/2026-12-06-core-dll-db-create.md), and the user chose (QB3, 2026-12-06)
  to stand the file in for a database the project already has: the system database keeps
  that database's name, DBNO, file number and MDB membership, and only the file changes.
  Take the build lock, then the live lock (setup-notes/e3d-io-write-coordination.md).

  1. $Scratch\project\<project> is reset from -Project (robocopy /MIR, without amspic and
     amsdrg); -Project is only read, and tools/mission/check-samples.ps1 runs before and
     after.
  2. `e3d-mdb declare` on the copy's system database must list -Dbno in -Mdb as a writable
     DESI; its file is <code>000\<code><file number>_0001.
  3. The file is kept as $Scratch\out\original\, `e3d-write create --dbno <n> --sub-type <s>`
     writes the stand-in, which is copied over it.
  4. Design (gen-model's l3_suite --check-driver, MDB -Mdb): navigate to the new WORLD,
     Q MEM, NEW SITE /E3DIO-B3-GATE, SAVEWORK. The log must hold B3-WORLD (a WORL),
     B3-MEMBERS, B3-SAVED and no B3-ERROR, and E3D must have left on its own and written
     its reason-15 exit session.
  5. `e3d-descriptor sessions` on the stand-in must list the session E3D saved after 2,
     `e3d-descriptor diff --from 2` must show exactly one inserted element, a SITE, and
     no line of the Design half's logs that names the database may carry an E3D error
     code "(n,m)". Error lines that name other databases (the MDB's databases of other
     projects the copy does not hold) are counted and listed, not failed.

  Exit 0 when all hold. $Scratch\results.json records the hashes and the verdicts.

.EXAMPLE
  pwsh -NoProfile -File tools/e3d/create_gate.ps1
  pwsh -NoProfile -File tools/e3d/create_gate.ps1 -Dbno 7998 -Keep
#>
[CmdletBinding()]
param(
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$ProjectCode = 'AMS',
    [string]$Scratch = 'D:\e3dio-b3',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    # *ACCOM/DESI: a writable DESI of /ALL in AvevaMarineSample.
    [int]$Dbno = 1112,
    [string]$Mdb = '/ALL',
    # SUBTYP: 1 in a Marine project such as AvevaMarineSample, as ADMIN would write it.
    [int]$SubType = 1,
    [int]$TimeoutSeconds = 300,
    [int]$QuitGraceSeconds = 30,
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
$worldWord0 = ($Dbno -band 0x1FFF) -bor ((($Dbno -band 0x3E000) -bor 1) -shl 13)
$forward = { param([string]$p) $p.Replace('\', '/') }
$verdict = [ordered]@{ mdb = $null; replaced = $null; design = $null; shutdown = $null; readback = $null; inserted = $null; errors = @(); other_errors = @() }

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

# PML1 substitution does not call methods ($!!ce.members.size() prints the text), so every
# value goes through a variable first.
$designMacro = @"
-- B3 create gate, Design half (tools/e3d/create_gate.ps1): the WORLD of the database
-- e3d-io wrote, a SITE under it, SAVEWORK.
ALPHA LOG "{{LOG}}" OVER
`$P B3-DESIGN-BEGIN
=$worldWord0/0
handle any
  `$P B3-ERROR nav world `$!!error.text
elsehandle none
  !b3type = !!ce.type
  !b3name = !!ce.name
  !b3count = !!ce.members.size()
  `$P B3-WORLD `$!!ce `$!b3type `$!b3name
  `$P B3-MEMBERS `$!b3count
  Q MEM
  NEW SITE /E3DIO-B3-GATE
  handle any
    `$P B3-ERROR new site `$!!error.text
  elsehandle none
    !b3site = !!ce.type
    `$P B3-NEW `$!!ce `$!b3site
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

-- The driver reads <macro>.log as the scenario log: a summary marker.
ALPHA LOG "{{MACROLOG}}" OVER
`$P E3DIO-GATE-DONE create gate, see {{LOG}}
ALPHA LOG END
"@

foreach ($required in @($Project, (Join-Path $InstallDir 'des.exe'))) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}
if (-not (Test-Path -LiteralPath $L3Exe)) {
    $fallback = @('D:\Rust\target-l3\debug\l3_suite.exe', 'D:\Rust\target\release\l3_suite.exe', (Join-Path $GenModel 'target\debug\l3_suite.exe'), (Join-Path $GenModel 'target\release\l3_suite.exe')) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $fallback) { throw "missing: $L3Exe" }
    Write-Output "l3_suite not at $L3Exe; using $fallback"
    $L3Exe = $fallback
}
$busy = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
if ($busy) { throw ('an AVEVA process is running: ' + (($busy | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
# cmd.exe expands no variable longer than 8191 characters (parity_matrix.ps1).
$seen = @{}
$env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
if ($env:PATH.Length -gt 7000) { throw "PATH is still $($env:PATH.Length) characters after de-duplication" }

$manifest = Join-Path $crate 'Cargo.toml'
$build = & cargo build --quiet --bin e3d-write --bin e3d-descriptor --bin e3d-mdb --manifest-path $manifest 2>&1 | Out-String
if ($LASTEXITCODE) { throw "cargo build failed:`n$build" }
$targetDir = (& cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
$writeExe = Join-Path $targetDir 'debug\e3d-write.exe'
$descriptorExe = Join-Path $targetDir 'debug\e3d-descriptor.exe'
$mdbExe = Join-Path $targetDir 'debug\e3d-mdb.exe'

Invoke-SampleGuard 'before the gate'
try {
    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Force $outDir, $copy | Out-Null

    # 1. The project copy.
    robocopy $Project $copy /MIR /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    $code = $ProjectCode.ToLowerInvariant()
    $db000 = Join-Path $copy "${code}000"

    # 2. The database the file stands in for: in the MDB, a DESI, writable.
    $declared = & $mdbExe declare --schema (Join-Path $crate 'schema\e3d31') --sys (Join-Path $db000 "${code}sys") $Mdb 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-mdb declare $Mdb failed:`n$declared" }
    $entry = @(($declared | ConvertFrom-Json).databases | Where-Object { $_.dbno -eq $Dbno }) | Select-Object -First 1
    $verdict.mdb = if (-not $entry) { "DBNO $Dbno is not in $Mdb" }
        elseif ($entry.styp -ne 1) { "DBNO $Dbno in $Mdb is of type $($entry.styp), not DESI (1)" }
        elseif (-not $entry.writable -or $entry.reference_only) { "DBNO $Dbno in $Mdb is not writable" }
        else { 'ok' }
    if ($verdict.mdb -ne 'ok') { throw $verdict.mdb }
    $dbFile = '{0}{1:D4}_0001' -f $code, [int]$entry.file_number
    $target = Join-Path $db000 $dbFile
    if (-not (Test-Path -LiteralPath $target)) { throw "$Mdb lists $($entry.name) (DBNO $Dbno) but $target is not in the copy" }
    Write-Output "stand-in for $($entry.name), DBNO $Dbno, $dbFile, entry $($entry.curd_index) of $Mdb"

    # 3. e3d-io's file takes the place of the database's.
    $original = Join-Path $outDir "original\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $original) | Out-Null
    Copy-Item -LiteralPath $target $original
    $standIn = Join-Path $outDir "e3d-io\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $standIn) | Out-Null
    $created = & $writeExe create --db $standIn --dbno $Dbno --sub-type $SubType 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write create failed:`n$created" }
    Copy-Item -LiteralPath $standIn $target -Force
    $verdict.replaced = [ordered]@{
        name = [string]$entry.name
        file = $dbFile
        original = [ordered]@{ bytes = (Get-Item -LiteralPath $original).Length; sha256 = (Get-FileHash -LiteralPath $original).Hash }
        e3d_io = [ordered]@{ bytes = (Get-Item -LiteralPath $standIn).Length; sha256 = (Get-FileHash -LiteralPath $standIn).Hash }
    }
    Write-Output "replaced $dbFile ($($verdict.replaced.original.bytes) B) by e3d-io's ($($verdict.replaced.e3d_io.bytes) B)"

    # 4. Design enters the MDB, sees the WORLD, makes a SITE and saves.
    $designOut = Join-Path $outDir 'design'
    New-Item -ItemType Directory -Force $designOut | Out-Null
    # Not <macro>.log: the driver's summary marker is written there.
    $designLog = Join-Path $designOut 'create_gate_design.pml.log'
    $designMac = Join-Path $designOut 'create_gate_design.mac'
    Set-Content -LiteralPath $designMac -Encoding ASCII -Value $designMacro.Replace('{{LOG}}', (& $forward $designLog)).Replace('{{MACROLOG}}', (& $forward ([IO.Path]::ChangeExtension($designMac, '.log'))))
    $saved = @{}
    foreach ($name in @('L3_E3D_INSTALL_DIR', 'L3_ALLOW_EXISTING_E3D_SESSION', 'E3D_MCP_DONE_GRACE_SECS')) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    # l3_suite's wrapper QUITs after L3-DONE and kills E3D once the grace passes; E3D
    # writes its exit session in that time (parity_matrix.ps1).
    $env:E3D_MCP_DONE_GRACE_SECS = [string]$QuitGraceSeconds
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        # The shadow install dies dirty in DLL_PROCESS_DETACH and says so on stderr
        # (parity_gate.ps1); the logs and the database are the verdict.
        $ErrorActionPreference = 'Continue'
        $driverArgs = @('--check-driver', $designMac, '--project-dir', $copy, '--e3d-mdb', $Mdb, '--output', $designOut,
            '--target-db-file', $target, '--aios-project', 'e3dio-create-gate')
        & $L3Exe @driverArgs 2>&1 | Out-File -FilePath (Join-Path $designOut 'l3_suite.stdout.txt')
        $driverExit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }
    $designText = if (Test-Path -LiteralPath $designLog) { Get-Content -LiteralPath $designLog -Raw } else { '' }
    $designErrors = @($designText -split '\r?\n' | Where-Object { $_ -match 'B3-ERROR' })
    $verdict.design = if (-not $designText) { "the Design macro wrote no log (driver exit $driverExit)" }
        elseif ($designErrors) { $designErrors -join ' | ' }
        elseif ($designText -notmatch 'B3-WORLD \S+ WORL' -or $designText -notmatch 'B3-MEMBERS' -or $designText -notmatch 'B3-NEW \S+ SITE' -or $designText -notmatch 'B3-SAVED') { 'no B3-WORLD (WORL) / B3-MEMBERS / B3-NEW (SITE) / B3-SAVED in the Design log' }
        else { 'ok' }
    Write-Output "Design: $($verdict.design)"
    foreach ($line in @($designText -split '\r?\n' | Where-Object { $_ -match '^B3-' })) { Write-Output "  $line" }

    # 5. e3d-io reads E3D's session back.
    $sessions = @((& $descriptorExe sessions --db $target | ConvertFrom-Json).sessions)
    $saveSession = @($sessions | Where-Object { [int]$_.sesno -gt 2 -and $_.tail.reason -ne 15 } | Sort-Object { [int]$_.sesno } | Select-Object -First 1)[0]
    $exitSession = if ($saveSession) { @($sessions | Where-Object { [int]$_.sesno -gt [int]$saveSession.sesno -and $_.tail.reason -eq 15 } | Select-Object -First 1)[0] } else { $null }
    $evidencePath = Get-ChildItem -LiteralPath $designOut -Recurse -Filter 'check-driver-evidence.json' -ErrorAction SilentlyContinue | Select-Object -First 1
    $attempt = if ($evidencePath) { @((Get-Content -LiteralPath $evidencePath.FullName -Raw | ConvertFrom-Json).attempts)[-1] } else { $null }
    $verdict.shutdown = if (-not $attempt) { 'l3_suite left no check-driver evidence' }
        elseif ($attempt.timed_out) { 'l3_suite timed out the E3D session' }
        elseif ($attempt.forced_after_done) { "E3D had not exited $QuitGraceSeconds s after L3-DONE and was killed" }
        elseif (-not $exitSession) { 'E3D wrote no reason-15 exit session after its SAVEWORK' }
        else { 'ok' }
    Write-Output "E3D shutdown: $($verdict.shutdown)"
    if ($saveSession) {
        $verdict.readback = [ordered]@{ sesno = [int]$saveSession.sesno; user = [string]$saveSession.user; comment = [string]$saveSession.comment; date = $saveSession.date; exit_session = $(if ($exitSession) { [int]$exitSession.sesno } else { $null }) }
        $diff = & $descriptorExe diff --db $target --from 2 --to $saveSession.sesno --content on 2>&1 | Out-String
        [IO.File]::WriteAllText((Join-Path $outDir 'diff.json'), $diff, $utf8)
        $changes = @(($diff | ConvertFrom-Json).changes)
        $inserted = @($changes | Where-Object { [string]$_.kind -match '(?i)insert' })
        $verdict.inserted = [ordered]@{ changes = $changes.Count; inserted = $inserted.Count; nouns = @($inserted | ForEach-Object { [string]$_.noun }) }
        Write-Output "read back: session $($saveSession.sesno) by '$($saveSession.user)' ('$($saveSession.comment)'); $($changes.Count) change(s), inserted: $($verdict.inserted.nouns -join ', ')"
    } else {
        Write-Output 'read back: no E3D session after 2'
    }

    # E3D error codes in the Design half's logs: the ones that name this database fail.
    $nameStem = ([string]$entry.name).TrimStart('*').Split('/')[0]
    foreach ($hit in @(Get-ChildItem -LiteralPath $designOut -Recurse -File -Include *.log, *.txt | ForEach-Object { Select-String -LiteralPath $_.FullName -Pattern '\(\d+,\d+\)' -ErrorAction SilentlyContinue })) {
        $line = "$(Split-Path $hit.Path -Leaf):$($hit.LineNumber): $($hit.Line.Trim())"
        if ($hit.Line -match [regex]::Escape($dbFile) -or $hit.Line -match "\b$Dbno\b" -or $hit.Line -match [regex]::Escape([string]$entry.name) -or $hit.Path -eq $designLog) { $verdict.errors += $line } else { $verdict.other_errors += $line }
    }
    foreach ($line in $verdict.errors) { Write-Output "  E3D error: $line" }
    if ($verdict.other_errors) { Write-Output "  $($verdict.other_errors.Count) E3D error line(s) about other databases (results.json other_errors)" }
} finally {
    $summary = [ordered]@{
        schema = 'e3dio-create-gate/v2'
        finished_at = [DateTimeOffset]::Now.ToString('o')
        project = $Project; mdb = $Mdb; dbno = $Dbno; world = "$worldWord0/0"
        verdict = $verdict
    }
    New-Item -ItemType Directory -Force $Scratch | Out-Null
    [IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 6), $utf8)
    $leftover = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($leftover) { Write-Output ('left running: ' + (($leftover | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
    if (-not $Keep -and (Test-Path -LiteralPath $projectsDir)) { Remove-Item -LiteralPath $projectsDir -Recurse -Force }
    Invoke-SampleGuard 'after the gate'
}

$pass = $verdict.mdb -eq 'ok' -and $verdict.design -eq 'ok' -and $verdict.shutdown -eq 'ok' -and $verdict.readback -and
    $verdict.inserted -and $verdict.inserted.inserted -eq 1 -and @($verdict.inserted.nouns) -contains 'SITE' -and -not $verdict.errors
Write-Output $(if ($pass) { "PASS create gate: E3D entered $Mdb, saw WORLD $worldWord0/0 in e3d-io's file, saved a SITE in session $($verdict.readback.sesno), and e3d-io read it back" } else { 'FAIL create gate; see results.json' })
exit $(if ($pass) { 0 } else { 1 })
