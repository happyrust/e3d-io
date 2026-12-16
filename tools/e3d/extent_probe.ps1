<#
.SYNOPSIS
  TASK-11 extent probe: what real E3D 3.1 writes the first time it allocates a refno in a
  database whose page 1 lists no extent (docs/evidence/2026-12-07-b3-new-extent.md).

.DESCRIPTION
  Same stand-in method as tools/e3d/create_gate.ps1 (no ADMIN): the project copy keeps the
  system database, and e3d-io's `e3d-write create` file replaces a DESI the MDB already
  lists. Take the build lock, then the live lock (setup-notes/e3d-io-write-coordination.md).

  Variants (-Variant):
    V1  stand-in for -Dbno (default 7998). Design: NEW SITE S1, NEW ZONE Z1 under it,
        NEW SITE S2, SAVEWORK; NEW SITE S3, SAVEWORK.
    V2  stand-in for -Dbno (default 1112), then e3d-io's own session 3 (one SITE under the
        WORLD, `e3d-write apply`). Design: NEW SITE S1, SAVEWORK.
    V3  no stand-in: the copy's own ams8000_0001. Design: NEW ATTA under BRAN 32576/2,
        whose extent (32576) is the second one page 1 lists, SAVEWORK.

  Kept in $Scratch\out (run-<id> on reruns): before\ and after\ (the database file before Design and after
  E3D left), words.json (page 0 words that changed, page 1 before and after), sessions.json,
  diff-<a>-<b>.json for every session E3D wrote, mnum.json (MNUM before and after), the
  Design log. The project copy is removed unless -Keep.
#>
[CmdletBinding()]
param(
    [ValidateSet('V1', 'V2', 'V3')][string]$Variant = 'V1',
    [int]$Dbno = 0,
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$ProjectCode = 'AMS',
    [string]$Scratch = 'D:\e3dio-b3x',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [string]$Mdb = '/ALL',
    [int]$SubType = 1,
    # Prebuilt e3d-write / e3d-descriptor / e3d-mdb; when empty they are built.
    [string]$BinDir = '',
    [int]$QuitGraceSeconds = 30,
    [switch]$Keep
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'write_output.ps1')
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$schema = Join-Path $crate 'schema\e3d31'
$utf8 = [Text.UTF8Encoding]::new($false)
if (-not $Dbno) { $Dbno = switch ($Variant) { 'V1' { 7998 } 'V2' { 1112 } 'V3' { 8000 } } }
$projectName = Split-Path $Project -Leaf
$projectsDir = Join-Path $Scratch 'project'
$copy = Join-Path $projectsDir $projectName
$outDir = Join-Path $Scratch 'out'
$world = ($Dbno -band 0x1FFF) -bor ((($Dbno -band 0x3E000) -bor 1) -shl 13)
$forward = { param([string]$p) $p.Replace('\', '/') }

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

function Read-Words([string]$path, [int]$page, [int]$count) {
    $fs = [IO.File]::OpenRead($path)
    try {
        $b = [byte[]]::new(4 * $count); $fs.Position = [int64]$page * 2048; [void]$fs.Read($b, 0, $b.Length)
    } finally { $fs.Close() }
    0..($count - 1) | ForEach-Object { [uint32](([uint32]$b[4 * $_] -shl 24) -bor ([uint32]$b[4 * $_ + 1] -shl 16) -bor ([uint32]$b[4 * $_ + 2] -shl 8) -bor [uint32]$b[4 * $_ + 3]) }
}

function Get-Page1([string]$path) {
    $w = @(Read-Words $path 1 512)
    $n = ($w[2] - 2) / 3
    [ordered]@{ word2 = $w[2]; entries = @(for ($k = 0; $k -lt $n; $k++) { , @($w[3 + 3 * $k], $w[4 + 3 * $k], $w[5 + 3 * $k]) }) }
}

# One `!!ce` per step; PML1 substitution does not call methods, so values go through variables.
function New-Step([string]$tag, [string]$command) {
    @"
  $command
  handle any
    `$P X-ERROR $tag `$!!error.text
  elsehandle none
    !xt = !!ce.type
    `$P X-NEW $tag `$!!ce `$!xt
  endhandle
"@
}
$save = { param([int]$n) "  SAVEWORK`n  handle any`n    `$P X-ERROR save$n `$!!error.text`n  elsehandle none`n    `$P X-SAVED $n`n  endhandle" }
$body = switch ($Variant) {
    'V1' {
        (New-Step 'S1' 'NEW SITE /E3DIO-X-S1'), (New-Step 'Z1' 'NEW ZONE /E3DIO-X-Z1'),
        "  =$world/0", (New-Step 'S2' 'NEW SITE /E3DIO-X-S2'), (& $save 1),
        "  =$world/0", (New-Step 'S3' 'NEW SITE /E3DIO-X-S3'), (& $save 2)
    }
    'V2' { (New-Step 'S1' 'NEW SITE /E3DIO-X-S1'), (& $save 1) }
    'V3' { "  =32576/2", (New-Step 'A1' 'NEW ATTA'), (& $save 1) }
}
$designMacro = @"
-- TASK-11 extent probe $Variant (tools/e3d/extent_probe.ps1).
ALPHA LOG "{{LOG}}" OVER
`$P X-BEGIN
=$world/0
handle any
  `$P X-ERROR nav `$!!error.text
elsehandle none
  !xt = !!ce.type
  `$P X-WORLD `$!!ce `$!xt
$($body -join "`n")
  Q SESSION
endhandle
`$P X-END
ALPHA LOG END
ALPHA LOG "{{MACROLOG}}" OVER
`$P E3DIO-GATE-DONE extent probe, see {{LOG}}
ALPHA LOG END
"@

foreach ($required in @($Project, (Join-Path $InstallDir 'des.exe'))) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}
if (-not (Test-Path -LiteralPath $L3Exe)) {
    $fallback = @('D:\Rust\target-l3\debug\l3_suite.exe', (Join-Path $GenModel 'target\debug\l3_suite.exe'), (Join-Path $GenModel 'target\release\l3_suite.exe')) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $fallback) { throw "missing: $L3Exe" }
    $L3Exe = $fallback
}
$busy = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
if ($busy) { throw ('an AVEVA process is running: ' + (($busy | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
$seen = @{}
$env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'

if (-not $BinDir) {
    $manifest = Join-Path $crate 'Cargo.toml'
    $build = & cargo build --quiet --bin e3d-write --bin e3d-descriptor --bin e3d-mdb --manifest-path $manifest 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "cargo build failed:`n$build" }
    $BinDir = Join-Path (& cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory 'debug'
}
$writeExe = Join-Path $BinDir 'e3d-write.exe'
$descriptorExe = Join-Path $BinDir 'e3d-descriptor.exe'
$mdbExe = Join-Path $BinDir 'e3d-mdb.exe'

Invoke-SampleGuard 'before the probe'
try {
    $outDir = New-E3dRunDirectory $outDir
    Write-Output "outputs: $outDir"
    New-Item -ItemType Directory -Force $copy | Out-Null
    robocopy $Project $copy /MIR /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    $code = $ProjectCode.ToLowerInvariant()
    $db000 = Join-Path $copy "${code}000"
    $declared = & $mdbExe declare --schema $schema --sys (Join-Path $db000 "${code}sys") $Mdb 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-mdb declare $Mdb failed:`n$declared" }
    $entry = @(($declared | ConvertFrom-Json).databases | Where-Object { $_.dbno -eq $Dbno }) | Select-Object -First 1
    if (-not $entry -or $entry.styp -ne 1 -or -not $entry.writable) { throw "DBNO $Dbno is not a writable DESI of $Mdb" }
    $dbFile = '{0}{1:D4}_0001' -f $code, [int]$entry.file_number
    $target = Join-Path $db000 $dbFile
    Write-Output "$Variant on $($entry.name), DBNO $Dbno, $dbFile, WORLD $world/0"

    if ($Variant -ne 'V3') {
        $standIn = Join-Path $outDir "e3d-io\$dbFile"
        New-Item -ItemType Directory -Force (Split-Path $standIn) | Out-Null
        # `e3d-write create` takes DBNO 1 to 7000, as ADMIN does, and /ALL's only writable DESI
        # in that range with a file in the copy is 1112. For another DBNO the 1112 image is
        # made and its eleven DBNO words (B1: page 0 words 2 and 14, the WORL/MNUM refno words
        # on pages 5, 6, 7 and 9) are rewritten.
        $made = if ($Dbno -le 7000) { $Dbno } else { 1112 }
        $created = & $writeExe create --db $standIn --dbno $made --sub-type $SubType 2>&1 | Out-String
        if ($LASTEXITCODE) { throw "e3d-write create failed:`n$created" }
        if ($made -ne $Dbno) {
            $img = [IO.File]::ReadAllBytes($standIn)
            $from = ($made -band 0x1FFF) -bor ((($made -band 0x3E000) -bor 1) -shl 13)
            $at = { param([int]$i) [uint32](([uint32]$img[4 * $i] -shl 24) -bor ([uint32]$img[4 * $i + 1] -shl 16) -bor ([uint32]$img[4 * $i + 2] -shl 8) -bor [uint32]$img[4 * $i + 3]) }
            $put = { param([int]$i, [uint32]$v) $img[4 * $i] = [byte](($v -shr 24) -band 0xFF); $img[4 * $i + 1] = [byte](($v -shr 16) -band 0xFF); $img[4 * $i + 2] = [byte](($v -shr 8) -band 0xFF); $img[4 * $i + 3] = [byte]($v -band 0xFF) }
            $expected = @('0:14', '5:2', '5:18', '5:30', '5:46', '6:7', '6:11', '7:9', '7:13', '9:7')
            $hits = @(for ($i = 0; $i -lt $img.Length / 4; $i++) { if ((& $at $i) -eq $from) { "$([math]::Floor($i / 512)):$($i % 512)" } })
            if (($hits -join ',') -ne ($expected -join ',') -or (& $at 2) -ne $made) { throw "the $made image's DBNO words are not where B1 put them: $($hits -join ',')" }
            foreach ($h in $hits) { $p, $w = $h -split ':'; & $put ([int]$p * 512 + [int]$w) ([uint32]$world) }
            & $put 2 ([uint32]$Dbno)
            [IO.File]::WriteAllBytes($standIn, $img)
            Write-Output "stand-in: e3d-io's DBNO $made image with its 11 DBNO words rewritten to $Dbno"
        }
        Copy-Item -LiteralPath $standIn $target -Force
    }
    if ($Variant -eq 'V2') {
        $ops = Join-Path $outDir 'v2-ops.json'
        [IO.File]::WriteAllText($ops, "{`"ops`": [{`"op`": `"insert`", `"owner`": `"$world/0`", `"noun`": `"SITE`", `"at`": `"first`", `"attrs`": {`"NAME`": `"/E3DIO-X-PRE`"}}]}", $utf8)
        $applied = & $writeExe apply --db $target --ops $ops --spatial off --comment 'e3d-io pre-session' --report (Join-Path $outDir 'v2-report.json') 2>&1 | Out-String
        if ($LASTEXITCODE) { throw "e3d-write apply failed:`n$applied" }
        Write-Output "e3d-io pre-session: $($applied.Trim())"
    }
    $before = Join-Path $outDir "before\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $before) | Out-Null
    Copy-Item -LiteralPath $target $before
    $beforeSessions = @((& $descriptorExe sessions --db $before | ConvertFrom-Json).sessions)
    $lastBefore = ($beforeSessions | ForEach-Object { [int]$_.sesno } | Measure-Object -Maximum).Maximum

    $designOut = Join-Path $outDir 'design'
    New-Item -ItemType Directory -Force $designOut | Out-Null
    $designLog = Join-Path $designOut 'extent_probe.pml.log'
    $designMac = Join-Path $designOut 'extent_probe.mac'
    Set-Content -LiteralPath $designMac -Encoding ASCII -Value $designMacro.Replace('{{LOG}}', (& $forward $designLog)).Replace('{{MACROLOG}}', (& $forward ([IO.Path]::ChangeExtension($designMac, '.log'))))
    $saved = @{}
    foreach ($name in @('L3_E3D_INSTALL_DIR', 'L3_ALLOW_EXISTING_E3D_SESSION', 'E3D_MCP_DONE_GRACE_SECS')) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    $env:E3D_MCP_DONE_GRACE_SECS = [string]$QuitGraceSeconds
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        $driverArgs = @('--check-driver', $designMac, '--project-dir', $copy, '--e3d-mdb', $Mdb, '--output', $designOut,
            '--target-db-file', $target, '--aios-project', 'e3dio-extent-probe')
        & $L3Exe @driverArgs 2>&1 | Out-File -FilePath (Join-Path $designOut 'l3_suite.stdout.txt')
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }
    $designText = if (Test-Path -LiteralPath $designLog) { Get-Content -LiteralPath $designLog -Raw } else { '' }
    foreach ($line in @($designText -split '\r?\n' | Where-Object { $_ -match '^X-' })) { Write-Output "  $line" }

    $after = Join-Path $outDir "after\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $after) | Out-Null
    Copy-Item -LiteralPath $target $after

    $p0b = @(Read-Words $before 0 128); $p0a = @(Read-Words $after 0 128)
    $words = [ordered]@{
        page0_changed = @(0..127 | Where-Object { $p0b[$_] -ne $p0a[$_] } | ForEach-Object { [ordered]@{ word = $_; before = $p0b[$_]; after = $p0a[$_] } })
        page1_before = Get-Page1 $before
        page1_after = Get-Page1 $after
    }
    [IO.File]::WriteAllText((Join-Path $outDir 'words.json'), (ConvertTo-Json $words -Depth 6), $utf8)
    $sessionsJson = & $descriptorExe sessions --db $after | Out-String
    [IO.File]::WriteAllText((Join-Path $outDir 'sessions.json'), $sessionsJson, $utf8)
    $sessions = @(($sessionsJson | ConvertFrom-Json).sessions | ForEach-Object { [int]$_.sesno } | Sort-Object)
    $prev = $lastBefore
    foreach ($s in @($sessions | Where-Object { $_ -gt $lastBefore })) {
        $d = & $descriptorExe diff --db $after --from $prev --to $s --content on 2>&1 | Out-String
        [IO.File]::WriteAllText((Join-Path $outDir "diff-$prev-$s.json"), $d, $utf8)
        $prev = $s
    }
    $mnum = [ordered]@{
        before = (& $descriptorExe extract --schema $schema --db $before --refno "$world/1" | ConvertFrom-Json)
        after = (& $descriptorExe extract --schema $schema --db $after --refno "$world/1" | ConvertFrom-Json)
    }
    [IO.File]::WriteAllText((Join-Path $outDir 'mnum.json'), (ConvertTo-Json $mnum -Depth 12), $utf8)
    Write-Output ("page 0 changed words: " + (($words.page0_changed | ForEach-Object { "$($_.word): $($_.before)->$($_.after)" }) -join ', '))
    Write-Output ("page 1 before: " + (ConvertTo-Json $words.page1_before -Compress -Depth 4))
    Write-Output ("page 1 after:  " + (ConvertTo-Json $words.page1_after -Compress -Depth 4))
    Write-Output ("sessions after: " + ($sessions -join ', '))
} finally {
    $leftover = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($leftover) { Write-Output ('left running: ' + (($leftover | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
    if (-not $Keep -and (Test-Path -LiteralPath $projectsDir)) { Remove-Item -LiteralPath $projectsDir -Recurse -Force }
    Invoke-SampleGuard 'after the probe'
}
