<#
.SYNOPSIS
  B4 load gate (docs/plans/2026-12-03-full-database-write-out-plan.md §4 B4): 8 200 BOXes
  from an element stream go into a database `e3d-write create` makes, that file stands in
  for a DESI database the project copy lists in an MDB, and a real E3D 3.1 Design session
  reads it back: Q MEM lists 8 200 members and Q ATT on 20 of them reports no error.

.DESCRIPTION
  No ADMIN step: the file stands in for a writable DESI the MDB already lists, as
  tools/e3d/create_gate.ps1 does (user decision QB3). Take the build lock, then the live
  lock (setup-notes/e3d-io-write-coordination.md).

  1. $Scratch\project\<project> is reset from -Project (robocopy /MIR, without amspic and
     amsdrg); -Project is only read, and tools/mission/check-samples.ps1 runs before and
     after.
  2. `e3d-mdb declare` on the copy's system database must list -Dbno in -Mdb as a writable
     DESI; its file is <code>000\<code><file number>_0001. The default, 1112, is
     *ACCOM/DESI, the one such database of /ALL within e3d-write create's DBNO range.
  3. The stream: a SITE /E3DIO-LOAD-SITE under the WORLD, a ZONE /E3DIO-LOAD-ZONE under it
     and 8 200 BOXes /E3DIO-LOAD-B<i> under the ZONE (POS, XLEN, YLEN, ZLEN), the BOXes of
     write_gate.ps1's big ZONE in stream form. `e3d-write create` then `e3d-write load
     --spatial require` write the stand-in, which replaces the database's file.
  4. Design (gen-model's l3_suite --check-driver, read only, MDB -Mdb): Q MEM at the ZONE,
     Q ATT at 20 BOXes spread over the list.
  5. The log must say B4-ZONE-MEMBERS 8200, hold exactly 8 200 Q MEM member lines, name
     each sampled BOX in its Q ATT and carry no B4-ERROR; no line of the Design half's logs
     that names the database may carry an E3D error code "(n,m)" (lines about the MDB's
     databases of other projects are counted, not failed).

  Exit 0 when all hold. $Scratch\results.json records the hashes and the verdicts.

.EXAMPLE
  pwsh -NoProfile -File tools/e3d/load_gate.ps1
#>
[CmdletBinding()]
param(
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$ProjectCode = 'AMS',
    [string]$Scratch = 'D:\e3dio-b4',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    # *ACCOM/DESI: a writable DESI of /ALL in AvevaMarineSample.
    [int]$Dbno = 1112,
    [string]$Mdb = '/ALL',
    # SUBTYP: 1 in a Marine project such as AvevaMarineSample.
    [int]$SubType = 1,
    [int]$Boxes = 8200,
    [int]$Sampled = 20,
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
$forward = { param([string]$p) $p.Replace('\', '/') }
$verdict = [ordered]@{ mdb = $null; replaced = $null; loaded = $null; driver_exit = $null; problems = @(); errors = @(); other_errors = @() }

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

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
    Write-Output "stand-in for $($entry.name), DBNO $Dbno, $dbFile"

    # 3. The stream, a new database, the load; the stand-in replaces the database's file.
    $stream = Join-Path $outDir 'load_gate.jsonl'
    $sb = [Text.StringBuilder]::new()
    [void]$sb.AppendLine('{"e3dio_dump": 1, "comment": "e3d-io B4 load gate"}')
    [void]$sb.AppendLine('{"id": "site", "noun": "SITE", "owner": "/*", "name": "/E3DIO-LOAD-SITE"}')
    [void]$sb.AppendLine('{"id": "zone", "noun": "ZONE", "owner": "@site", "name": "/E3DIO-LOAD-ZONE"}')
    for ($i = 0; $i -lt $Boxes; $i++) {
        [void]$sb.AppendLine("{`"id`": `"b$i`", `"noun`": `"BOX`", `"owner`": `"@zone`", `"name`": `"/E3DIO-LOAD-B$i`", `"attrs`": {`"POS`": `"$($i * 1000) 0 0`", `"XLEN`": `"300`", `"YLEN`": `"400`", `"ZLEN`": `"500`"}}")
    }
    [IO.File]::WriteAllText($stream, $sb.ToString(), $utf8)
    $original = Join-Path $outDir "original\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $original) | Out-Null
    Copy-Item -LiteralPath $target $original
    $standIn = Join-Path $outDir "e3d-io\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $standIn) | Out-Null
    $made = & $writeExe create --db $standIn --dbno $Dbno --sub-type $SubType 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write create failed:`n$made" }
    $loaded = & $writeExe load --db $standIn --dump $stream --spatial require 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write load failed:`n$loaded" }
    $verdict.loaded = $loaded.Trim()
    Write-Output $loaded.Trim()
    Copy-Item -LiteralPath $standIn $target -Force
    $verdict.replaced = [ordered]@{
        name = [string]$entry.name; file = $dbFile
        original = [ordered]@{ bytes = (Get-Item -LiteralPath $original).Length; sha256 = (Get-FileHash -LiteralPath $original).Hash }
        e3d_io = [ordered]@{ bytes = (Get-Item -LiteralPath $standIn).Length; sha256 = (Get-FileHash -LiteralPath $standIn).Hash }
    }

    # 4. Design reads it. PML1 substitution does not call methods, so values go through variables.
    $picked = @(0..($Sampled - 1) | ForEach-Object { [int][Math]::Floor($_ * ($Boxes - 1) / [Math]::Max(1, $Sampled - 1)) })
    $designOut = Join-Path $outDir 'design'
    New-Item -ItemType Directory -Force $designOut | Out-Null
    $log = Join-Path $designOut 'load_gate_design.pml.log'
    $macro = [Text.StringBuilder]::new()
    [void]$macro.AppendLine("ALPHA LOG `"$(& $forward $log)`" OVER")
    [void]$macro.AppendLine('$P B4-DESIGN-BEGIN')
    [void]$macro.AppendLine('/E3DIO-LOAD-ZONE')
    [void]$macro.AppendLine('handle any')
    [void]$macro.AppendLine('  $P B4-ERROR nav zone $!!error.text')
    [void]$macro.AppendLine('elsehandle none')
    [void]$macro.AppendLine('  !b4count = !!ce.members.size()')
    [void]$macro.AppendLine('  $P B4-ZONE-MEMBERS $!b4count')
    [void]$macro.AppendLine('  $P B4-QMEM-BEGIN')
    [void]$macro.AppendLine('  Q MEM')
    [void]$macro.AppendLine('  $P B4-QMEM-END')
    [void]$macro.AppendLine('endhandle')
    foreach ($i in $picked) {
        [void]$macro.AppendLine("/E3DIO-LOAD-B$i")
        [void]$macro.AppendLine('handle any')
        [void]$macro.AppendLine("  `$P B4-ERROR nav box $i `$!!error.text")
        [void]$macro.AppendLine('elsehandle none')
        [void]$macro.AppendLine("  `$P B4-QATT-BEGIN $i")
        [void]$macro.AppendLine('  Q ATT')
        [void]$macro.AppendLine('  handle any')
        [void]$macro.AppendLine("    `$P B4-ERROR att box $i `$!!error.text")
        [void]$macro.AppendLine('  endhandle')
        [void]$macro.AppendLine("  `$P B4-QATT-END $i")
        [void]$macro.AppendLine('endhandle')
    }
    [void]$macro.AppendLine('$P B4-DESIGN-END')
    [void]$macro.AppendLine('ALPHA LOG END')
    $macroPath = Join-Path $designOut 'load_gate_design.mac'
    [void]$macro.AppendLine("ALPHA LOG `"$(& $forward ([IO.Path]::ChangeExtension($macroPath, '.log')))`" OVER")
    [void]$macro.AppendLine("`$P E3DIO-GATE-DONE load gate, see $(& $forward $log)")
    [void]$macro.AppendLine('ALPHA LOG END')
    Set-Content -LiteralPath $macroPath -Encoding ASCII -Value $macro.ToString()

    $saved = @{}
    foreach ($name in @('L3_E3D_INSTALL_DIR', 'L3_ALLOW_EXISTING_E3D_SESSION', 'E3D_MCP_DONE_GRACE_SECS')) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    $env:E3D_MCP_DONE_GRACE_SECS = [string]$QuitGraceSeconds
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        # The shadow install dies dirty in DLL_PROCESS_DETACH and says so on stderr
        # (parity_gate.ps1); the log is the verdict.
        $ErrorActionPreference = 'Continue'
        & $L3Exe --check-driver $macroPath --project-dir $copy --e3d-mdb $Mdb --output $designOut 2>&1 |
            Out-File -FilePath (Join-Path $designOut 'l3_suite.stdout.txt')
        $verdict.driver_exit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }

    # 5. What Design said.
    $problems = @()
    if (-not (Test-Path -LiteralPath $log)) {
        $problems += "no Design log at $log (driver exit $($verdict.driver_exit))"
    } else {
        $text = Get-Content -LiteralPath $log -Raw
        if ($text -notmatch "B4-ZONE-MEMBERS $Boxes\b") { $problems += "the ZONE does not report $Boxes members" }
        $qmem = [regex]::Match($text, '(?s)B4-QMEM-BEGIN(.*)B4-QMEM-END').Groups[1].Value
        $lines = [regex]::Matches($qmem, '(?m)^\s*\d+\s+[A-Z][A-Z0-9]*\s+\d+\s*(=\d+/\d+|/\S+)\s*$').Count
        if ($lines -ne $Boxes) { $problems += "Q MEM listed $lines members, not $Boxes" }
        foreach ($i in $picked) {
            $block = [regex]::Match($text, "(?s)B4-QATT-BEGIN $i\b(.*?)B4-QATT-END $i\b").Groups[1].Value
            if ($block -notmatch [regex]::Escape("/E3DIO-LOAD-B$i")) { $problems += "Q ATT of BOX $i does not name it" }
        }
        $problems += @([regex]::Matches($text, '(?m)^.*B4-ERROR.*$') | ForEach-Object { $_.Value })
    }
    $verdict.problems = $problems
    foreach ($p in $problems) { Write-Output "  $p" }
    foreach ($hit in @(Get-ChildItem -LiteralPath $designOut -Recurse -File -Include *.log, *.txt | ForEach-Object { Select-String -LiteralPath $_.FullName -Pattern '\(\d+,\d+\)' -ErrorAction SilentlyContinue })) {
        $line = "$(Split-Path $hit.Path -Leaf):$($hit.LineNumber): $($hit.Line.Trim())"
        if ($hit.Line -match [regex]::Escape($dbFile) -or $hit.Line -match "\b$Dbno\b" -or $hit.Line -match [regex]::Escape([string]$entry.name) -or $hit.Path -eq $log) { $verdict.errors += $line } else { $verdict.other_errors += $line }
    }
    foreach ($line in $verdict.errors) { Write-Output "  E3D error: $line" }
    if ($verdict.other_errors) { Write-Output "  $($verdict.other_errors.Count) E3D error line(s) about other databases (results.json other_errors)" }
} finally {
    $summary = [ordered]@{ schema = 'e3dio-load-gate/v1'; finished_at = [DateTimeOffset]::Now.ToString('o'); project = $Project; mdb = $Mdb; dbno = $Dbno; boxes = $Boxes; verdict = $verdict }
    New-Item -ItemType Directory -Force $Scratch | Out-Null
    [IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 6), $utf8)
    $leftover = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($leftover) { Write-Output ('left running: ' + (($leftover | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
    if (-not $Keep -and (Test-Path -LiteralPath $projectsDir)) { Remove-Item -LiteralPath $projectsDir -Recurse -Force }
    Invoke-SampleGuard 'after the gate'
}
$pass = $verdict.mdb -eq 'ok' -and $verdict.replaced -and -not $verdict.problems -and -not $verdict.errors
Write-Output $(if ($pass) { "PASS load gate: E3D lists all $Boxes BOXes of the loaded ZONE in $Mdb and reads $Sampled of them without error" } else { 'FAIL load gate; see results.json' })
exit $(if ($pass) { 0 } else { 1 })
