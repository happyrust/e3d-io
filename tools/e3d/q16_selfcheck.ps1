[CmdletBinding()]
param(
    # Step 8 commits the Q16 batches for real. It needs the pinned fixture, a
    # catalogue database and this tree's two binaries, and it fails without
    # one of them; this switch is the only way to leave it out.
    [switch]$SkipRealBatches,
    # Unset: ams8000_0001 among the pinned write fixtures (E3DIO_WRITE_FIXTURES,
    # else the directory tools/golden/snapshot.ps1 fills).
    [string]$SourceDb,
    # Unset: ams5052_0001 in the first of these that has it: the directory
    # E3DIO_SAMPLES_AMS000 names, the frozen project copy, the installed project.
    [string]$CatalogueDb,
    # Unset, either of them: this tree's debug build, brought up to date here.
    # The default used to be a fixed path in another target directory, and the
    # binaries an earlier build had left there were what this self-check ran.
    [string]$WriteExe,
    [string]$Descriptor
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'q16_checks.ps1')

$count = 0
function Assert16([bool]$Condition, [string]$Name) {
    if (-not $Condition) { throw "q16_selfcheck failed: $Name" }
    $script:count++
}

# 1. PowerShell AST syntax check across every script in tools/e3d/
foreach ($file in Get-ChildItem $PSScriptRoot -Filter '*.ps1') {
    $tokens = $null
    $errors = $null
    $null = [Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$errors)
    Assert16 ($errors.Count -eq 0) "syntax $($file.Name): $errors"
}

# 2. Recorded log checks: listed / omitted (refno & /NAME), missing Q VAR, E3D error codes
$goodLog = "[Q16a-BEGIN]`nVAR !r EVALUATE (REF) FOR ALL FTUB WITHIN VOLUME =16192/10 0`n[Q16a-RESULT-BEGIN]`n<ARRAY>`n [1] <STRING> '=16192/6'`n [2] <STRING> '/E3DIO-Q16-BRAN'`n[Q16a-RESULT-END]`n[Q16a-END]"
Assert16 (Test-Q16Search $goodLog 'Q16a' @('16192/6', '/E3DIO-Q16-BRAN') @('16192/5', '16192/10')).ok 'listed by refno and name, echo excluded'
Assert16 (Test-Q16Search ([char]0xFEFF + $goodLog) 'Q16a' @('16192/6')).ok 'UTF-8 BOM handled'
Assert16 (-not (Test-Q16Search $goodLog 'Q16a' @('16192/10')).ok) 'echoed probe refno does not satisfy presence'
Assert16 (-not (Test-Q16Search $goodLog 'Q16a' @() @('16192/6')).ok) 'present refno fails absence check'

$emptyLog = "[Q16-BEGIN]`nVAR !r EVALUATE (REF) FOR ALL BRAN WITHIN VOLUME =16192/9 0`n[Q16-RESULT-BEGIN]`n<ARRAY> - Unset and Empty`n[Q16-RESULT-END]`n[Q16-END]"
Assert16 (Test-Q16Search $emptyLog 'Q16' @() @('16192/4')).ok 'explicit empty array satisfies omission'

# Missing Q VAR output or session abort -> FAIL (never counted as omitted, requirement 9.12)
$missingQvar = "[Q16c-BEGIN]`nVAR !r EVALUATE (REF) FOR ALL FTUB WITHIN VOLUME =16192/10 0`n[Q16c-END]"
Assert16 (-not (Test-Q16Search $missingQvar 'Q16c' @() @('16192/6')).ok) 'missing Q VAR output fails even when checking omission'

$err2536 = "[Q16a-BEGIN]`n(2,536) Error getting volume`n[Q16a-RESULT-BEGIN]`n<ARRAY> - Unset and Empty`n[Q16a-RESULT-END]`n[Q16a-END]"
Assert16 (-not (Test-Q16Search $err2536 'Q16a' @() @('16192/6')).ok) 'E3D (2,536) error fails even on omission'

$errOther = "[Q16b-BEGIN]`nQ16-ERROR (41,8) Cannot evaluate`n[Q16b-RESULT-BEGIN]`n<ARRAY> - Unset and Empty`n[Q16b-RESULT-END]`n[Q16b-END]"
Assert16 (-not (Test-Q16Search $errOther 'Q16b' @() @('16192/4')).ok) 'any E3D error fails'

# 3. Cascade FAIL checks (requirement 9.8)
$vControlFail = @(Get-Q16Verdicts @{ Q16 = $false; Q16a = $true; Q16b = $true; Q16c = $true; Q16d = $true; Q16e = $true } $true)
Assert16 ($vControlFail.Count -eq 6 -and @($vControlFail | Where-Object { $_ -like 'PASS*' }).Count -eq 0) 'Q16 FAIL cascades to Q16a-Q16e'

$vReportFail = @(Get-Q16Verdicts @{ Q16 = $true; Q16a = $true; Q16b = $true; Q16c = $true; Q16d = $true; Q16e = $true } $false)
Assert16 ($vReportFail.Count -eq 6 -and @($vReportFail | Where-Object { $_ -like 'PASS*' }).Count -eq 0) 'invalid q16_branch report cascades FAIL to Q16 and Q16a-Q16e'

$vAllPass = @(Get-Q16Verdicts @{ Q16 = $true; Q16a = $true; Q16b = $true; Q16c = $true; Q16d = $true; Q16e = $true } $true)
Assert16 (@($vAllPass | Where-Object { $_ -like 'PASS*' }).Count -eq 6) 'all 6 PASS when preconditions hold'

# 4. Branch report validation (requirement 9.8)
$validRep = @{
    branch_entries = @(
        @{ refno = '1/4'; entries = @(@{ k = 1; action = 'register' }) },
        @{ refno = '1/5'; entries = @(@{ k = 0; action = 'register' }, @{ k = 1; action = 'register' }) },
        @{ refno = '1/6'; entries = @(@{ k = 0; action = 'register' }) },
        @{ refno = '1/7'; entries = @(@{ k = 0; action = 'register' }) }
    )
}
Assert16 (Test-Q16BranchReport 0 $validRep '1/4' @('1/5', '1/6', '1/7')).ok 'valid branch report accepted'
Assert16 (-not (Test-Q16BranchReport 1 $validRep '1/4' @('1/5', '1/6', '1/7')).ok) 'non-zero exit rejected'
$noHeadRep = @{
    branch_entries = @(
        @{ refno = '1/5'; entries = @(@{ k = 0; action = 'register' }, @{ k = 1; action = 'register' }) }
    )
}
Assert16 (-not (Test-Q16BranchReport 0 $noHeadRep '1/4' @('1/5')).ok) 'missing Head_Entry rejected'

# 5. Probe intersection & mismatch detection (requirement 9.9, 9.11)
$boxA = @{ min_mm = @(50450.0, 49950.0, 49950.0); max_mm = @(50550.0, 50050.0, 50050.0) }
$boxHead = @{ min_mm = @(50000.0, 49989.4, 49989.4); max_mm = @(51000.0, 50010.7, 50010.7) }
$boxM1 = @{ min_mm = @(51000.0, 49970.0, 49970.0); max_mm = @(51200.0, 50030.0, 50030.0) }
Assert16 (Test-Q16Intersection $boxA $boxHead 0.0) 'probe intersects Head_Entry'
Assert16 (-not (Test-Q16Intersection $boxA $boxM1 20.0)) 'probe disjoint from M1 Member_Entry with 20 mm margin'

# 6. Q16e 11-word reconciliation check (requirement 9.7)
$entry1 = @(1300499894, 16192, 4, 1, 500000, 499894, 499894, 510000, 500107, 500107, 2)
$entry1Diff = @(1300499894, 16192, 4, 1, 500000, 499894, 499894, 510010, 500107, 500107, 2)
Assert16 (Compare-Q16EntryLists @(,$entry1) @(,$entry1)).ok 'identical 11-word entries pass Q16e'
$mismatch = Compare-Q16EntryLists @(,$entry1) @(,$entry1Diff)
Assert16 ((-not $mismatch.ok) -and $mismatch.diffs.Count -eq 1 -and $mismatch.diffs[0].refno -eq '16192/4' -and $mismatch.diffs[0].k -eq 1) '1-word difference fails Q16e and reports refno + k + 11 words'

# 7. Macro templates & Gate_Ops placeholder verification (tasks 12.1 & 12.2)
foreach ($template in @('write_gate.mac.template', 'write_gate_e3d_saves.mac.template')) {
    $rawTpl = (Get-Content (Join-Path $PSScriptRoot $template) -Raw) -split '-- Q14-TEMPLATE-BEGIN\r?\n', 2
    $parts = $rawTpl[0] -split '-- Q16-TEMPLATE-BEGIN\r?\n', 2
    Assert16 ($parts.Count -eq 2) "$template has Q16-TEMPLATE-BEGIN section"
    $render = $parts[1]
    foreach ($k in @('LOGDIR', 'MACROLOG', 'TAG', 'BODY', 'MAIN')) {
        $render = $render.Replace("{{$k}}", 'offline')
    }
    Assert16 ($render -notmatch '\{\{') "$template Q16 placeholders render cleanly"
}

$sampleVars = @{ Q16ZONE = '1/2'; Q16M1 = '1/5'; Q16M2 = '1/6'; Q16M3 = '1/7' }
foreach ($name in @('q16_control', 'q16_branch', 'q16_pos', 'q16_delete', 'q16_probes')) {
    $file = Join-Path $PSScriptRoot "write_gate_ops\$name.json"
    Assert16 (Test-Path $file) "$name.json exists"
    $raw = Get-Content $file -Raw
    foreach ($k in $sampleVars.Keys) { $raw = $raw.Replace("{{$k}}", $sampleVars[$k]) }
    Assert16 ($raw -notmatch '\{\{') "$name.json has no unresolved placeholders"
    $parsed = $raw | ConvertFrom-Json
    Assert16 ($parsed.ops.Count -gt 0) "$name.json has operations"
}

# 8. Real offline batch dry-run & commit verification against the pinned fixture.
#    A missing input fails the self-check. It used to be skipped without a word:
#    the step is 32 of the 96 checks, and the verdict stayed PASS without them.
if (-not $SkipRealBatches) {
    if (-not $SourceDb) {
        $pinnedDir = if ($env:E3DIO_WRITE_FIXTURES) { $env:E3DIO_WRITE_FIXTURES } else { 'D:\work\plant-code\e3d-io-samples\phase3' }
        $SourceDb = Join-Path $pinnedDir 'ams8000_0001'
    }
    if (-not $CatalogueDb) {
        $catalogues = @(@($env:E3DIO_SAMPLES_AMS000, 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000', 'D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000') |
            Where-Object { $_ } | ForEach-Object { Join-Path $_ 'ams5052_0001' })
        $CatalogueDb = @($catalogues | Where-Object { Test-Path -LiteralPath $_ }) | Select-Object -First 1
        if (-not $CatalogueDb) {
            throw "q16_selfcheck failed: no catalogue database at $($catalogues -join ', '). Give -CatalogueDb, or leave the real batches out on purpose with -SkipRealBatches."
        }
    }
    if (-not $WriteExe -or -not $Descriptor) {
        $cargoToml = Join-Path (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path 'Cargo.toml'
        # Cargo reports on stderr; under 'Stop' a line there would end the script
        # before the exit code is read.
        $saved = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $buildOutput = & cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path $cargoToml 2>&1 | Out-String
            $buildExit = $LASTEXITCODE
            $metadata = & cargo metadata --format-version 1 --no-deps --manifest-path $cargoToml 2>$null | Out-String
            $metadataExit = $LASTEXITCODE
        } finally {
            $ErrorActionPreference = $saved
        }
        if ($buildExit -ne 0) { throw "q16_selfcheck failed: cargo build of e3d-write and e3d-descriptor exited ${buildExit}:`n$buildOutput" }
        if ($metadataExit -ne 0) { throw "q16_selfcheck failed: cargo metadata exited $metadataExit" }
        $targetDir = ($metadata | ConvertFrom-Json).target_directory
        if (-not $WriteExe) { $WriteExe = Join-Path $targetDir 'debug\e3d-write.exe' }
        if (-not $Descriptor) { $Descriptor = Join-Path $targetDir 'debug\e3d-descriptor.exe' }
    }
    $absent = @(@($SourceDb, $CatalogueDb, $WriteExe, $Descriptor) | Where-Object { -not (Test-Path -LiteralPath $_) })
    if ($absent.Count -gt 0) {
        throw "q16_selfcheck failed: the real batches need $($absent -join ', '). Pin the fixtures (tools/golden/snapshot.ps1), give the path as a parameter, or leave the real batches out on purpose with -SkipRealBatches."
    } else {
        Write-Output "Q16 offline real batches: fixture $SourceDb; catalogue $CatalogueDb; binaries $(Split-Path -Parent $WriteExe)"
        $tmp = Join-Path ([IO.Path]::GetTempPath()) ('q16-offline-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $tmp | Out-Null
        try {
            $db = Join-Path $tmp 'ams8000_0001'
            $srcHash = (Get-FileHash $SourceDb -Algorithm SHA256).Hash
            $catHash = (Get-FileHash $CatalogueDb -Algorithm SHA256).Hash
            Copy-Item $SourceDb $db
            $schema = Join-Path $PSScriptRoot '..\..\schema\e3d31'
            $ids = @{}
            $vars = @{}

            function Apply-Offline([string]$opName, [string]$policy) {
                $raw = Get-Content (Join-Path $PSScriptRoot "write_gate_ops\$opName.json") -Raw
                foreach ($k in $vars.Keys) { $raw = $raw.Replace("{{$k}}", $vars[$k]) }
                $opFile = Join-Path $tmp "$opName.json"
                $repFile = Join-Path $tmp "$opName.report.json"
                [IO.File]::WriteAllText($opFile, $raw)
                & $WriteExe apply --db $db --ops $opFile --report $repFile --spatial $policy --catalogue $CatalogueDb --user e3dio | Out-Null
                Assert16 ($LASTEXITCODE -eq 0) "real batch $opName exit 0"
                $rep = Get-Content $repFile -Raw | ConvertFrom-Json
                $src = $raw | ConvertFrom-Json
                for ($i = 0; $i -lt $src.ops.Count; $i++) {
                    if ($src.ops[$i].id) { $ids[$src.ops[$i].id] = [string]$rep.ops[$i].refno }
                }
                $rep
            }

            function Get-Boxes([string]$ref) {
                $out = & $Descriptor spamap --db $db --refno $ref
                Assert16 ($LASTEXITCODE -eq 0) "spamap $ref"
                $j = $out | ConvertFrom-Json
                $map = @{}
                foreach ($w in @($j.entries)) { $map["$($w[3])"] = ConvertFrom-Q16EntryWords $w }
                $map
            }

            function Get-ProbeBox([string]$ref) {
                $out = & $Descriptor world-frame --db $db --refno $ref --schema $schema --rules confirmed
                Assert16 ($LASTEXITCODE -eq 0) "world-frame $ref"
                ($out | ConvertFrom-Json).aabb
            }

            $null = Apply-Offline 'q16_control' 'off'
            $vars.Q16ZONE = $ids.q16zone
            $brRep = Apply-Offline 'q16_branch' 'require'
            Assert16 (Test-Q16BranchReport 0 $brRep $ids.q16bran @($ids.q16m1, $ids.q16m2, $ids.q16m3)).ok 'real q16_branch report has Head_Entry + 3 Member_Entry + 3 Tube_Entry'

            # Verify >= 500 mm segment requirement via branch-geometry!
            $bgOut = & $Descriptor branch-geometry --db $db --refno $ids.q16bran --catalogue $CatalogueDb --schema $schema --rules confirmed
            Assert16 ($LASTEXITCODE -eq 0) 'branch-geometry on Q16_Branch'
            $bg = $bgOut | ConvertFrom-Json
            Assert16 (@($bg.segments | Where-Object { $_.holds -eq $true }).Count -eq 4) 'all 4 segments (3 Tube + 1 Head) hold'

            $null = Apply-Offline 'q16_probes' 'require'
            $bBox = Get-Boxes $ids.q16bran
            $m1Box = Get-Boxes $ids.q16m1
            $m2Box = Get-Boxes $ids.q16m2
            $m3Box = Get-Boxes $ids.q16m3
            $pCtrl = Get-ProbeBox $ids.probe_q16
            $pA = Get-ProbeBox $ids.probe_q16a
            $pB = Get-ProbeBox $ids.probe_q16b
            $pC = Get-ProbeBox $ids.probe_q16c
            $pD = Get-ProbeBox $ids.probe_q16d

            # Check Q16a & Q16b preconditions
            Assert16 ((Test-Q16Intersection $pA $m2Box['1'] 0.0) -and (-not (Test-Q16Intersection $pA $m2Box['0'] 20.0)) -and (-not (Test-Q16Intersection $pA $bBox['1'] 20.0))) 'Q16a probe geometry'
            Assert16 ((Test-Q16Intersection $pB $bBox['1'] 0.0) -and (-not (Test-Q16Intersection $pB $m1Box['0'] 20.0)) -and (-not (Test-Q16Intersection $pB $m1Box['1'] 20.0))) 'Q16b head probe geometry'
            Assert16 (-not (Test-Q16Intersection $pCtrl $m2Box['1'] 20.0)) 'Q16 control probe disjoint from Q16_Branch'

            # Apply Q16c POS shift and check Q16c + pre-Q16d preconditions
            $vars.Q16M1 = $ids.q16m1; $vars.Q16M2 = $ids.q16m2; $vars.Q16M3 = $ids.q16m3
            $null = Apply-Offline 'q16_pos' 'require'
            $m1Pos = Get-Boxes $ids.q16m1
            $m2Pos = Get-Boxes $ids.q16m2
            $m3Pos = Get-Boxes $ids.q16m3
            Assert16 ((-not (Test-Q16Intersection $pA $m2Pos['1'] 20.0)) -and (Test-Q16Intersection $pC $m2Pos['1'] 0.0) -and (-not (Test-Q16Intersection $pC $m2Pos['0'] 20.0))) 'Q16c moved Tube_Entry geometry'
            Assert16 ((-not (Test-Q16Intersection $pD $m1Pos['1'] 20.0)) -and (-not (Test-Q16Intersection $pD $m2Pos['1'] 20.0)) -and (-not (Test-Q16Intersection $pD $m3Pos['1'] 20.0))) 'Q16d pre-delete disjoint from all Tube_Entries'

            # Apply Q16d middle-member deletion and check spanning segment!
            $null = Apply-Offline 'q16_delete' 'require'
            $m1Del = Get-Boxes $ids.q16m1
            $m2Del = Get-Boxes $ids.q16m2
            $m3Del = Get-Boxes $ids.q16m3
            Assert16 ($m2Del.Count -eq 0) 'deleted middle member has 0 SPAMAP entries'
            Assert16 ((Test-Q16Intersection $pD $m1Del['1'] 0.0) -and (-not (Test-Q16Intersection $pD $m1Del['0'] 20.0)) -and (-not (Test-Q16Intersection $pD $m3Del['0'] 20.0))) 'Q16d spanning Tube_Entry geometry'

            Assert16 ((Get-FileHash $SourceDb -Algorithm SHA256).Hash -eq $srcHash) 'source DB untouched'
            Assert16 ((Get-FileHash $CatalogueDb -Algorithm SHA256).Hash -eq $catHash) 'catalogue DB untouched'
        } finally {
            Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

Write-Output "PASS Q16 offline checks=$count$(if ($SkipRealBatches) { ' (real batches left out: -SkipRealBatches)' })"
