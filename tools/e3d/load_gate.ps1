<#
.SYNOPSIS
  B4 load gate (docs/plans/2026-12-03-full-database-write-out-plan.md §4 B4): 8 200 BOXes
  from an element stream go into a database `e3d-write create` makes, that database takes
  the place of an existing DESI database in a copy of the sample project, and a real E3D
  3.1 Design session reads it back: Q MEM lists 8 200 members and Q ATT on 20 of them
  reports no error.

.DESCRIPTION
  Not yet run. Take the build lock, then the live lock
  (setup-notes/e3d-io-write-coordination.md), before running it.

  No ADMIN: the new file stands in for a DESI database the project already has, under that
  database's file name and DBNO (-DbRelative, -Dbno). The default, ams0001_0001, is the
  Marine sample's empty DBNO 1 database, the one B3's word-for-word test is made against.

  1. The sample project (minus amspic, amsdrg) is copied to $Scratch\<project>; -Project
     is only read, and tools/mission/check-samples.ps1 runs before and after.
  2. $Scratch\load_gate.jsonl: a SITE /E3DIO-LOAD-SITE under the WORLD, a ZONE
     /E3DIO-LOAD-ZONE under it and 8 200 BOXes /E3DIO-LOAD-B<i> under the ZONE (POS, XLEN,
     YLEN, ZLEN; the BOXes write_gate.ps1's big ZONE holds, in stream form).
  3. `e3d-write create --dbno <n> --sub-type <s>` then `e3d-write load --spatial require`
     write the stand-in, which replaces <copy>\<DbRelative>.
  4. Design (gen-model's l3_suite --check-driver, read only, MDB -Mdb): Q MEM at the ZONE,
     Q ATT at 20 BOXes spread over the list.
  5. The log must say B4-ZONE-MEMBERS 8200, list exactly 8 200 Q MEM member lines, name
     each sampled BOX in its Q ATT, and hold no error line.

  Exit 0 when all of step 5 holds. $Scratch\results.json records the hashes and verdicts.

.EXAMPLE
  pwsh -NoProfile -File tools/e3d/load_gate.ps1
#>
[CmdletBinding()]
param(
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$Scratch = 'D:\e3dio-b4',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$DbRelative = 'ams000\ams0001_0001',
    [int]$Dbno = 1,
    # SUBTYP: 1 in a Marine project such as AvevaMarineSample.
    [int]$SubType = 1,
    [string]$Mdb = '/ALL',
    [int]$Boxes = 8200,
    [int]$Sampled = 20,
    # Keep the project copy afterwards (it is removed by default; D: is short of room).
    [switch]$Keep
)

$ErrorActionPreference = 'Stop'
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$utf8 = [Text.UTF8Encoding]::new($false)
$copy = Join-Path $Scratch (Split-Path $Project -Leaf)
$target = Join-Path $copy $DbRelative
$outDir = Join-Path $Scratch 'out'
$forward = { param([string]$p) $p.Replace('\', '/') }
$verdict = [ordered]@{ replaced = $null; driver_exit = $null; problems = @() }

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

if (-not (Test-Path -LiteralPath $L3Exe)) {
    $fallback = @('D:\Rust\target-l3\debug\l3_suite.exe', 'D:\Rust\target\release\l3_suite.exe', (Join-Path $GenModel 'target\debug\l3_suite.exe')) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $fallback) { throw "missing: $L3Exe" }
    $L3Exe = $fallback
}
if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
foreach ($required in @($Project, (Join-Path $Project $DbRelative), $GenModel, (Join-Path $env:L3_E3D_INSTALL_DIR 'des.exe'))) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}
# cmd.exe expands no variable longer than 8191 characters (parity_gate.ps1).
$seen = @{}
$env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
if ($env:PATH.Length -gt 7000) { throw "PATH is still $($env:PATH.Length) characters after de-duplication" }

$build = & cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path (Join-Path $crate 'Cargo.toml') 2>&1 | Out-String
if ($LASTEXITCODE) { throw "cargo build failed:`n$build" }
$writeExe = Join-Path $crate 'target\debug\e3d-write.exe'

Invoke-SampleGuard 'before the gate'
try {
    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Force $outDir, $copy | Out-Null

    # 1. The project copy.
    robocopy $Project $copy /MIR /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }

    # 2. The stream.
    $stream = Join-Path $outDir 'load_gate.jsonl'
    $sb = [Text.StringBuilder]::new()
    [void]$sb.AppendLine('{"e3dio_dump": 1, "comment": "e3d-io B4 load gate"}')
    [void]$sb.AppendLine('{"id": "site", "noun": "SITE", "owner": "/*", "name": "/E3DIO-LOAD-SITE"}')
    [void]$sb.AppendLine('{"id": "zone", "noun": "ZONE", "owner": "@site", "name": "/E3DIO-LOAD-ZONE"}')
    for ($i = 0; $i -lt $Boxes; $i++) {
        [void]$sb.AppendLine("{`"id`": `"b$i`", `"noun`": `"BOX`", `"owner`": `"@zone`", `"name`": `"/E3DIO-LOAD-B$i`", `"attrs`": {`"POS`": `"$($i * 1000) 0 0`", `"XLEN`": `"300`", `"YLEN`": `"400`", `"ZLEN`": `"500`"}}")
    }
    [IO.File]::WriteAllText($stream, $sb.ToString(), $utf8)

    # 3. The stand-in, in the place of the existing database.
    $standIn = Join-Path $outDir ('e3d-io\' + (Split-Path $DbRelative -Leaf))
    New-Item -ItemType Directory -Force (Split-Path $standIn) | Out-Null
    $made = & $writeExe create --db $standIn --dbno $Dbno --sub-type $SubType 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write create failed:`n$made" }
    $loaded = & $writeExe load --db $standIn --dump $stream --spatial require 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write load failed:`n$loaded" }
    Write-Output $made.Trim() $loaded.Trim()
    $replacedHash = (Get-FileHash -LiteralPath $target).Hash
    Copy-Item -LiteralPath $standIn $target -Force
    $verdict.replaced = [ordered]@{ file = $DbRelative; dbno = $Dbno; was = $replacedHash; now = (Get-FileHash -LiteralPath $target).Hash }

    # 4. Design reads it.
    $picked = @(0..($Sampled - 1) | ForEach-Object { [int][Math]::Floor($_ * ($Boxes - 1) / [Math]::Max(1, $Sampled - 1)) })
    $log = Join-Path $outDir 'load_gate_design.log'
    $macro = [Text.StringBuilder]::new()
    [void]$macro.AppendLine("ALPHA LOG `"$(& $forward $log)`" OVER")
    [void]$macro.AppendLine('$P B4-DESIGN-BEGIN')
    [void]$macro.AppendLine('/E3DIO-LOAD-ZONE')
    [void]$macro.AppendLine('handle any')
    [void]$macro.AppendLine('  $P B4-ERROR nav zone $!!error.text')
    [void]$macro.AppendLine('elsehandle none')
    [void]$macro.AppendLine('  $P B4-ZONE-MEMBERS $!!ce.members.size()')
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
        [void]$macro.AppendLine("  `$P B4-QATT-END $i")
        [void]$macro.AppendLine('endhandle')
    }
    [void]$macro.AppendLine('$P B4-DESIGN-END')
    [void]$macro.AppendLine('ALPHA LOG END')
    [void]$macro.AppendLine("ALPHA LOG `"$(& $forward ([IO.Path]::ChangeExtension($log, '.summary.log')))`" OVER")
    [void]$macro.AppendLine("`$P E3DIO-GATE-DONE load gate, see $(& $forward $log)")
    [void]$macro.AppendLine('ALPHA LOG END')
    $macroPath = Join-Path $outDir 'load_gate_design.mac'
    Set-Content -LiteralPath $macroPath -Encoding ASCII -Value $macro.ToString()

    $driverOut = Join-Path $outDir 'driver'
    New-Item -ItemType Directory -Force $driverOut | Out-Null
    $previous = $env:L3_ALLOW_EXISTING_E3D_SESSION
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        # The shadow install dies dirty in DLL_PROCESS_DETACH and says so on stderr
        # (parity_gate.ps1); the log is the verdict.
        $ErrorActionPreference = 'Continue'
        & $L3Exe --check-driver $macroPath --project-dir $copy --e3d-mdb $Mdb --output $driverOut 2>&1 |
            Tee-Object -FilePath (Join-Path $driverOut 'l3_suite.stdout.txt') | Select-Object -First 5
        $verdict.driver_exit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
        if ($null -eq $previous) { Remove-Item Env:\L3_ALLOW_EXISTING_E3D_SESSION -ErrorAction SilentlyContinue } else { $env:L3_ALLOW_EXISTING_E3D_SESSION = $previous }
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
        $problems += @([regex]::Matches($text, '(?m)^.*(B4-ERROR|\(\d+,\d+\)).*$') | ForEach-Object { $_.Value })
    }
    $verdict.problems = $problems
    foreach ($p in $problems) { Write-Output "  $p" }
} finally {
    $summary = [ordered]@{ schema = 'e3dio-load-gate/v1'; finished_at = [DateTimeOffset]::Now.ToString('o'); project = $Project; mdb = $Mdb; boxes = $Boxes; verdict = $verdict }
    New-Item -ItemType Directory -Force $Scratch | Out-Null
    [IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 6), $utf8)
    if (-not $Keep -and (Test-Path -LiteralPath $copy)) { Remove-Item -LiteralPath $copy -Recurse -Force }
    Invoke-SampleGuard 'after the gate'
}
if ($verdict.problems.Count -or -not $verdict.replaced) { Write-Output 'FAIL load gate; see results.json'; exit 1 }
Write-Output "PASS load gate: E3D lists all $Boxes BOXes of the loaded ZONE and reads $Sampled of them without error"
exit 0
