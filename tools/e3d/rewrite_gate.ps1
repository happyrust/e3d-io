<#
.SYNOPSIS
  B5 rewrite gate (docs/plans/2026-12-03-full-database-write-out-plan.md §4 B5): dump
  ams8000_0001, rewrite it with `e3d-write create` + `e3d-write load --spatial off` keeping
  refnos, verify `e3d-descriptor compare-db` reports 0 diffs, replace ams8000_0001 in a copy
  of AvevaMarineSample, and compare E3D 3.1 Design `Q ATT` line-by-line across 200 elements
  stratified by noun against the original database.

.EXAMPLE
  pwsh -NoProfile -File tools/e3d/rewrite_gate.ps1
#>
[CmdletBinding()]
param(
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$ProjectCode = 'AMS',
    [string]$Scratch = 'D:\e3dio-b5',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [int]$Dbno = 8000,
    [string]$Mdb = '/ALL',
    [int]$SubType = 1,
    [int]$Sampled = 200,
    [int]$QuitGraceSeconds = 30,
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
$verdict = [ordered]@{
    mdb = $null
    replaced = $null
    dumped = $null
    loaded = $null
    compare_db = $null
    sampled_count = 0
    sampled_nouns = 0
    qatt_lines_compared = 0
    qatt_diffs = @()
    driver_exit_original = $null
    driver_exit_rewritten = $null
    problems = @()
    errors = @()
    other_errors = @()
}

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

function New-QAttMacro([string]$macroPath, [string]$logPath, [object[]]$elements) {
    $macro = [Text.StringBuilder]::new()
    [void]$macro.AppendLine("ALPHA LOG `"$(& $forward $logPath)`" OVER")
    [void]$macro.AppendLine('$P B5-DESIGN-BEGIN')
    foreach ($el in $elements) {
        $ref = $el.refno
        [void]$macro.AppendLine("=$ref")
        [void]$macro.AppendLine('handle any')
        [void]$macro.AppendLine("  `$P B5-ERROR nav $ref `$!!error.text")
        [void]$macro.AppendLine('elsehandle none')
        [void]$macro.AppendLine("  `$P B5-QATT-BEGIN $ref")
        [void]$macro.AppendLine('  Q ATT')
        [void]$macro.AppendLine('  handle any')
        [void]$macro.AppendLine("    `$P B5-ERROR att $ref `$!!error.text")
        [void]$macro.AppendLine('  endhandle')
        [void]$macro.AppendLine("  `$P B5-QATT-END $ref")
        [void]$macro.AppendLine('endhandle')
    }
    [void]$macro.AppendLine('$P B5-DESIGN-END')
    [void]$macro.AppendLine('ALPHA LOG END')
    [void]$macro.AppendLine("ALPHA LOG `"$(& $forward ([IO.Path]::ChangeExtension($macroPath, '.log')))`" OVER")
    [void]$macro.AppendLine("`$P E3DIO-GATE-DONE rewrite gate, see $(& $forward $logPath)")
    [void]$macro.AppendLine('ALPHA LOG END')
    Set-Content -LiteralPath $macroPath -Encoding ASCII -Value $macro.ToString()
}

function Invoke-DesignMacro([string]$macroPath, [string]$workDir, [string]$projectCopy) {
    $saved = @{}
    foreach ($name in @('L3_E3D_INSTALL_DIR', 'L3_ALLOW_EXISTING_E3D_SESSION', 'E3D_MCP_DONE_GRACE_SECS')) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name)
    }
    if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    $env:E3D_MCP_DONE_GRACE_SECS = [string]$QuitGraceSeconds
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & $L3Exe --check-driver $macroPath --project-dir $projectCopy --e3d-mdb $Mdb --output $workDir 2>&1 |
            Out-File -FilePath (Join-Path $workDir 'l3_suite.stdout.txt')
        return $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevEap
        Pop-Location
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }
}

foreach ($required in @($Project, (Join-Path $InstallDir 'des.exe'))) {
    if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
}
if (-not (Test-Path -LiteralPath $L3Exe)) {
    $fallback = @(
        'D:\Rust\target-l3\debug\l3_suite.exe',
        'D:\Rust\target\release\l3_suite.exe',
        (Join-Path $GenModel 'target\debug\l3_suite.exe'),
        (Join-Path $GenModel 'target\release\l3_suite.exe')
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $fallback) { throw "missing: $L3Exe" }
    Write-Output "l3_suite not at $L3Exe; using $fallback"
    $L3Exe = $fallback
}
$busy = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
if ($busy) { throw ('an AVEVA process is running: ' + (($busy | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }

$seen = @{}
$env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
if ($env:PATH.Length -gt 7000) { throw "PATH is still $($env:PATH.Length) characters after de-duplication" }

$manifest = Join-Path $crate 'Cargo.toml'
$build = & cargo build --quiet --bin e3d-descriptor --bin e3d-write --bin e3d-mdb --manifest-path $manifest 2>&1 | Out-String
if ($LASTEXITCODE) { throw "cargo build failed:`n$build" }
$targetDir = (& cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json).target_directory
$descExe = Join-Path $targetDir 'debug\e3d-descriptor.exe'
$writeExe = Join-Path $targetDir 'debug\e3d-write.exe'
$mdbExe = Join-Path $targetDir 'debug\e3d-mdb.exe'

Invoke-SampleGuard 'before the gate'
try {
    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Force $outDir, $copy | Out-Null

    # 1. Copy the project and verify target DB entry in the MDB.
    robocopy $Project $copy /MIR /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    $code = $ProjectCode.ToLowerInvariant()
    $db000 = Join-Path $copy "${code}000"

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
    Write-Output "target DB $($entry.name), DBNO $Dbno, $dbFile"

    # 2. Dump, create, load (--spatial off, keep refnos), and compare-db.
    $original = Join-Path $outDir "original\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $original) | Out-Null
    Copy-Item -LiteralPath $target $original

    $stream = Join-Path $outDir "$dbFile.jsonl"
    $dumped = & $descExe dump --db $original --out $stream 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-descriptor dump failed:`n$dumped" }
    $verdict.dumped = $dumped.Trim()
    Write-Output $verdict.dumped

    $standIn = Join-Path $outDir "e3d-io\$dbFile"
    New-Item -ItemType Directory -Force (Split-Path $standIn) | Out-Null
    $made = & $writeExe create --db $standIn --dbno $Dbno --sub-type $SubType 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write create failed:`n$made" }
    $loaded = & $writeExe load --db $standIn --dump $stream --spatial off 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "e3d-write load failed:`n$loaded" }
    $verdict.loaded = $loaded.Trim()
    Write-Output $verdict.loaded

    $cmpRaw = & $descExe compare-db $original $standIn --schema (Join-Path $crate 'schema\e3d31') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "compare-db found diffs:`n$cmpRaw" }
    $cmp = $cmpRaw | ConvertFrom-Json
    $verdict.compare_db = [ordered]@{
        elements_a = $cmp.elements_a
        elements_b = $cmp.elements_b
        attribute_rows_compared = $cmp.attribute_rows_compared
        reverse_tables_compared = $cmp.reverse_tables_compared
        reverse_edges_a = $cmp.reverse_edges_a
        reverse_edges_b = $cmp.reverse_edges_b
        total_diffs = $cmp.total_diffs
    }
    $verdict.replaced = [ordered]@{
        name = [string]$entry.name
        file = $dbFile
        original = [ordered]@{ bytes = (Get-Item -LiteralPath $original).Length; sha256 = (Get-FileHash -LiteralPath $original).Hash }
        e3d_io = [ordered]@{ bytes = (Get-Item -LiteralPath $standIn).Length; sha256 = (Get-FileHash -LiteralPath $standIn).Hash }
    }

    # 3. Stratified sample across nouns (deterministic round-robin over sorted noun buckets).
    $byNoun = @{}
    $first = $true
    foreach ($line in [IO.File]::ReadLines($stream, $utf8)) {
        if ($first) { $first = $false; continue }
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        $obj = $line | ConvertFrom-Json
        $n = [string]$obj.noun
        if (-not $byNoun.ContainsKey($n)) {
            $byNoun[$n] = [System.Collections.Generic.List[object]]::new()
        }
        $byNoun[$n].Add([pscustomobject]@{ refno = [string]$obj.refno; noun = $n })
    }
    $nounNames = @($byNoun.Keys | Sort-Object)
    $picked = [System.Collections.Generic.List[object]]::new()
    $round = 0
    while ($picked.Count -lt $Sampled) {
        $added = $false
        foreach ($n in $nounNames) {
            if ($picked.Count -ge $Sampled) { break }
            $bucket = $byNoun[$n]
            if ($round -lt $bucket.Count) {
                $picked.Add($bucket[$round])
                $added = $true
            }
        }
        if (-not $added) { break }
        $round++
    }
    $verdict.sampled_count = $picked.Count
    $verdict.sampled_nouns = @($picked | Select-Object -ExpandProperty noun -Unique).Count
    Write-Output "stratified sample: $($verdict.sampled_count) elements across $($verdict.sampled_nouns) nouns"

    # 4. Run Design Q ATT on the original copy, then on the rewritten DB copy.
    $designOrig = Join-Path $outDir 'design_original'
    New-Item -ItemType Directory -Force $designOrig | Out-Null
    $origLog = Join-Path $designOrig 'qatt_original.pml.log'
    $origMac = Join-Path $designOrig 'qatt_original.mac'
    New-QAttMacro $origMac $origLog $picked
    $verdict.driver_exit_original = Invoke-DesignMacro $origMac $designOrig $copy

    # Re-sync project copy so Run 2 starts clean, then replace DBNO 8000 with rewritten file.
    robocopy $Project $copy /MIR /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy (resync) failed with $LASTEXITCODE" }
    Copy-Item -LiteralPath $standIn $target -Force

    $designRewr = Join-Path $outDir 'design_rewritten'
    New-Item -ItemType Directory -Force $designRewr | Out-Null
    $rewrLog = Join-Path $designRewr 'qatt_rewritten.pml.log'
    $rewrMac = Join-Path $designRewr 'qatt_rewritten.mac'
    New-QAttMacro $rewrMac $rewrLog $picked
    $verdict.driver_exit_rewritten = Invoke-DesignMacro $rewrMac $designRewr $copy

    # 5. Compare every element's Q ATT output line-by-line.
    $problems = @()
    $parseBlocks = {
        param([string]$path, [string]$side)
        if (-not (Test-Path -LiteralPath $path)) {
            $script:problems += "missing $side Design log at $path"
            return @{}
        }
        $raw = [IO.File]::ReadAllText($path)
        if ($raw -notmatch 'B5-DESIGN-BEGIN' -or $raw -notmatch 'B5-DESIGN-END') {
            $script:problems += "$side Design log incomplete"
        }
        $errHits = [regex]::Matches($raw, '(?m)^.*B5-ERROR.*$')
        foreach ($m in $errHits) { $script:problems += "$side`: $($m.Value.Trim())" }
        $map = @{}
        foreach ($m in [regex]::Matches($raw, '(?s)B5-QATT-BEGIN\s+(\S+)\r?\n(.*?)B5-QATT-END\s+\1\r?\n')) {
            $ref = $m.Groups[1].Value
            $lines = @($m.Groups[2].Value -split "\r?\n")
            while ($lines.Count -gt 0 -and $lines[-1] -eq '') {
                $lines = if ($lines.Count -eq 1) { @() } else { $lines[0..($lines.Count - 2)] }
            }
            $map[$ref] = $lines
        }
        return $map
    }

    $origBlocks = & $parseBlocks $origLog 'original'
    $rewrBlocks = & $parseBlocks $rewrLog 'rewritten'
    $totalLines = 0
    $diffs = [System.Collections.Generic.List[object]]::new()

    foreach ($el in $picked) {
        $ref = $el.refno
        if (-not $origBlocks.ContainsKey($ref)) { $problems += "original Q ATT missing $ref"; continue }
        if (-not $rewrBlocks.ContainsKey($ref)) { $problems += "rewritten Q ATT missing $ref"; continue }
        $la = $origBlocks[$ref]
        $lb = $rewrBlocks[$ref]
        if ($la.Count -eq 0) { $problems += "original Q ATT empty for $ref"; continue }
        $maxLines = [Math]::Max($la.Count, $lb.Count)
        $totalLines += $la.Count
        for ($idx = 0; $idx -lt $maxLines; $idx++) {
            $va = if ($idx -lt $la.Count) { $la[$idx] } else { '<EOF>' }
            $vb = if ($idx -lt $lb.Count) { $lb[$idx] } else { '<EOF>' }
            if ($va -ne $vb) {
                $diffs.Add([ordered]@{
                    refno = $ref
                    noun = $el.noun
                    line = $idx + 1
                    original = $va
                    rewritten = $vb
                })
            }
        }
    }
    $verdict.qatt_lines_compared = $totalLines
    $verdict.qatt_diffs = @($diffs)
    if ($diffs.Count -gt 0) {
        $problems += "$($diffs.Count) Q ATT line difference(s)"
        foreach ($d in ($diffs | Select-Object -First 20)) {
            Write-Output "  Q ATT diff $($d.refno) ($($d.noun)) L$($d.line): orig=`"$($d.original)`" rewr=`"$($d.rewritten)`""
        }
    }
    $verdict.problems = $problems
    foreach ($p in $problems) { Write-Output "  $p" }

    foreach ($scanDir in @($designOrig, $designRewr)) {
        foreach ($hit in @(Get-ChildItem -LiteralPath $scanDir -Recurse -File -Include *.log, *.txt | ForEach-Object { Select-String -LiteralPath $_.FullName -Pattern '\(\d+,\d+\)' -ErrorAction SilentlyContinue })) {
            $line = "$(Split-Path (Split-Path $hit.Path -Parent) -Leaf)/$(Split-Path $hit.Path -Leaf):$($hit.LineNumber): $($hit.Line.Trim())"
            if ($hit.Line -match [regex]::Escape($dbFile) -or $hit.Line -match "\b$Dbno\b" -or $hit.Line -match [regex]::Escape([string]$entry.name) -or $hit.Path -eq $origLog -or $hit.Path -eq $rewrLog) {
                $verdict.errors += $line
            } else {
                $verdict.other_errors += $line
            }
        }
    }
    foreach ($line in $verdict.errors) { Write-Output "  E3D error: $line" }
    if ($verdict.other_errors) { Write-Output "  $($verdict.other_errors.Count) E3D error line(s) about other databases (results.json other_errors)" }
} finally {
    $summary = [ordered]@{
        schema = 'e3dio-rewrite-gate/v1'
        finished_at = [DateTimeOffset]::Now.ToString('o')
        project = $Project
        mdb = $Mdb
        dbno = $Dbno
        sampled = $Sampled
        verdict = $verdict
    }
    New-Item -ItemType Directory -Force $Scratch | Out-Null
    [IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 6), $utf8)
    $leftover = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($leftover) { Write-Output ('left running: ' + (($leftover | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
    if (-not $Keep -and (Test-Path -LiteralPath $projectsDir)) { Remove-Item -LiteralPath $projectsDir -Recurse -Force }
    Invoke-SampleGuard 'after the gate'
}

$pass = $verdict.mdb -eq 'ok' -and $verdict.replaced -and $verdict.compare_db.total_diffs -eq 0 -and $verdict.driver_exit_original -eq 0 -and $verdict.driver_exit_rewritten -eq 0 -and -not $verdict.problems -and -not $verdict.errors
Write-Output $(if ($pass) { "PASS rewrite gate: $($verdict.sampled_count) elements across $($verdict.sampled_nouns) nouns, $($verdict.qatt_lines_compared) Q ATT lines matched 0 diffs" } else { 'FAIL rewrite gate; see results.json' })
exit $(if ($pass) { 0 } else { 1 })
