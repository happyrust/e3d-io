# Runs in write_gate.ps1's scope, after Q14 (.kiro/specs/write-path-phase-4-branch-spamap, task 12.3).
. (Join-Path $PSScriptRoot 'q16_checks.ps1')

# Single constant naming the gate catalogue database inside the copied AMS project (requirement 9.1).
$Q16CatalogueRelative = 'ams000\ams5052_0001'
$q16CataloguePath = Join-Path $copy $Q16CatalogueRelative

$q16Clock = [Diagnostics.Stopwatch]::StartNew()
$q16Results = @{}
$q16Ids = @{}
$q16BranchReportOk = $false
[IO.File]::WriteAllText((Join-Path $logDir 'q16-probes.jsonl'), '')
$q16Schema = Join-Path $crate 'schema\e3d31'
if (-not $descriptor -or -not (Test-Path $descriptor)) {
    $descriptor = Join-Path $targetDir 'debug\e3d-descriptor.exe'
}

function Get-Q16Frame([string]$ref, [int]$session = 0) {
    $args16 = @('world-frame', '--db', $copyDb, '--refno', $ref, '--schema', $q16Schema, '--rules', 'confirmed')
    if ($session) { $args16 += @('--session', "$session") }
    $run = Invoke-Native { & $descriptor @args16 }
    if ($run.ExitCode) { throw $run.Output }
    $run.Output | ConvertFrom-Json
}

function Get-Q16SpamapBoxes([string]$ref, [int]$session = 0) {
    $args16 = @('spamap', '--db', $copyDb, '--refno', $ref)
    if ($session) { $args16 += @('--session', "$session") }
    $run = Invoke-Native { & $descriptor @args16 }
    if ($run.ExitCode) { throw $run.Output }
    $parsed = $run.Output | ConvertFrom-Json
    $boxes = @{}
    foreach ($words in @($parsed.entries)) {
        $boxes["$($words[3])"] = ConvertFrom-Q16EntryWords $words
    }
    $boxes
}

function Apply-Q16([string]$name, [hashtable]$vars, [string]$policy = 'require') {
    $extra = @('--spatial', $policy, '--catalogue', $q16CataloguePath, '--user', 'e3dio')
    $r = Invoke-Apply $name $vars $extra
    if ($r.ExitCode -eq 0 -and $null -ne $r.Report) {
        $source = Get-Content (Join-Path $opsDir "$name.json") -Raw | ConvertFrom-Json
        for ($i = 0; $i -lt $source.ops.Count; $i++) {
            if ($source.ops[$i].id) {
                $q16Ids[$source.ops[$i].id] = [string]$r.Report.ops[$i].refno
            }
        }
    }
    $r
}

function Assert-Q16Probe([string]$question, [string]$label, $probeAabb, $targetAabb, [double]$clearance, [bool]$expected) {
    $hit = Test-Q16Intersection $probeAabb $targetAabb $clearance
    $record = [ordered]@{
        question = $question
        label = $label
        probe = $probeAabb
        target = $targetAabb
        clearance = $clearance
        intersects = $hit
        expected = $expected
    }
    $json = $record | ConvertTo-Json -Depth 10 -Compress
    Write-Host "PROBE $question $json"
    Add-Content (Join-Path $logDir 'q16-probes.jsonl') $json
    return ($hit -eq $expected)
}

function Search-Q16([string]$tag, [string]$nounFilter, [string]$volumeRef, [string[]]$present = @(), [string[]]$absent = @()) {
    $body = @"
`$P [$tag-BEGIN]
VAR !r EVALUATE (REF) FOR ALL $nounFilter WITHIN VOLUME =$volumeRef 0
handle any
  `$P Q16-ERROR `$!!error.text
endhandle
`$P [$tag-RESULT-BEGIN]
Q VAR !r
handle any
  `$P Q16-ERROR `$!!error.text
endhandle
`$P [$tag-RESULT-END]
`$P [$tag-END]
"@
    Invoke-E3D 'write_gate.mac.template' "$tag.mac" @{ Q16 = '1'; TAG = $tag; BODY = $body } | Out-Host
    $path = Join-Path $logDir "$tag.log"
    if (-not (Test-Path $path)) {
        Write-Output "Q16 log missing for $tag"
        return $false
    }
    $verdict = Test-Q16Search -Text (Read-LogText $path) -Tag $tag -Present $present -Absent $absent
    if (-not $verdict.ok) {
        Write-Output "Q16 search $tag failed: $($verdict.reason)"
        Write-Output $verdict.segment
    }
    return [bool]$verdict.ok
}

try {
    $ctrlRun = Apply-Q16 'q16_control' @{} 'off'
    if ($ctrlRun.ExitCode -ne 0) { throw "q16_control failed: $($ctrlRun.Output)" }

    $branchRun = Apply-Q16 'q16_branch' @{ Q16ZONE = $q16Ids.q16zone } 'require'
    $memberRefs = @($q16Ids.q16m1, $q16Ids.q16m2, $q16Ids.q16m3)
    $repCheck = Test-Q16BranchReport $branchRun.ExitCode $branchRun.Report $q16Ids.q16bran $memberRefs
    if (-not $repCheck.ok) {
        Write-Output "Q16 cascade failure: $($repCheck.reason)"
        $q16BranchReportOk = $false
        throw $repCheck.reason
    }
    $q16BranchReportOk = $true

    $probeRun = Apply-Q16 'q16_probes' @{ Q16ZONE = $q16Ids.q16zone } 'require'
    if ($probeRun.ExitCode -ne 0) { throw "q16_probes failed: $($probeRun.Output)" }

    # Fetch Q16_Branch entry boxes from SPAMAP and Probe_Element boxes from world-frame.
    $branBoxes = Get-Q16SpamapBoxes $q16Ids.q16bran
    $m1Boxes = Get-Q16SpamapBoxes $q16Ids.q16m1
    $m2Boxes = Get-Q16SpamapBoxes $q16Ids.q16m2
    $m3Boxes = Get-Q16SpamapBoxes $q16Ids.q16m3

    $pCtrl = (Get-Q16Frame $q16Ids.probe_q16).aabb
    $pA = (Get-Q16Frame $q16Ids.probe_q16a).aabb
    $pB = (Get-Q16Frame $q16Ids.probe_q16b).aabb
    $pC = (Get-Q16Frame $q16Ids.probe_q16c).aabb
    $pD = (Get-Q16Frame $q16Ids.probe_q16d).aabb

    # Q16: control BRAN (`--spatial off`) omitted in probe_q16, disjoint from Q16_Branch + 20 mm margin.
    $preQ16 = $true
    foreach ($bx in @($branBoxes['1'], $m1Boxes['0'], $m1Boxes['1'], $m2Boxes['0'], $m2Boxes['1'], $m3Boxes['0'], $m3Boxes['1'])) {
        if (-not (Assert-Q16Probe 'Q16' 'ctrl-disjoint-q16branch' $pCtrl $bx 20.0 $false)) { $preQ16 = $false }
    }
    if ($preQ16) {
        $c1 = Search-Q16 'Q16-bran' 'BRAN' $q16Ids.probe_q16 @() @($q16Ids.q16ctrlbran)
        $c2 = Search-Q16 'Q16-ftub' 'FTUB' $q16Ids.probe_q16 @() @($q16Ids.q16ctrlm1, $q16Ids.q16ctrlm2, $q16Ids.q16ctrlm3)
        $q16Results.Q16 = $c1 -and $c2
    } else {
        $q16Results.Q16 = $false
    }
    if (-not $q16Results.Q16) { throw 'Q16 control failed; cascading FAIL to Q16a-Q16e' }

    # Q16a: probe_q16a intersects ONLY q16m2's Tube_Entry, disjoint from all Member_Entry & Head_Entry.
    $preQ16a = (Assert-Q16Probe 'Q16a' 'hit-m2-tube' $pA $m2Boxes['1'] 0.0 $true) `
        -and (Assert-Q16Probe 'Q16a' 'miss-head' $pA $branBoxes['1'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16a' 'miss-m1-mem' $pA $m1Boxes['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16a' 'miss-m2-mem' $pA $m2Boxes['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16a' 'miss-m3-mem' $pA $m3Boxes['0'] 20.0 $false)
    $q16Results.Q16a = $preQ16a -and (Search-Q16 'Q16a' 'FTUB' $q16Ids.probe_q16a @($q16Ids.q16m2) @($q16Ids.q16m1, $q16Ids.q16m3))

    # Q16b: probe_q16b intersects ONLY Head_Entry, disjoint from all Member_Entry & Tube_Entry.
    $preQ16b = (Assert-Q16Probe 'Q16b' 'hit-head' $pB $branBoxes['1'] 0.0 $true) `
        -and (Assert-Q16Probe 'Q16b' 'miss-m1-mem' $pB $m1Boxes['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16b' 'miss-m1-tube' $pB $m1Boxes['1'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16b' 'miss-m2-mem' $pB $m2Boxes['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16b' 'miss-m2-tube' $pB $m2Boxes['1'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16b' 'miss-m3-mem' $pB $m3Boxes['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16b' 'miss-m3-tube' $pB $m3Boxes['1'] 20.0 $false)
    $q16Results.Q16b = $preQ16b -and (Search-Q16 'Q16b' 'BRAN' $q16Ids.probe_q16b @($q16Ids.q16bran) @($q16Ids.q16ctrlbran))

    # Q16c: move q16m2 POS -> omitted in probe_q16a, listed in probe_q16c.
    $posRun = Apply-Q16 'q16_pos' @{ Q16M1 = $q16Ids.q16m1; Q16M2 = $q16Ids.q16m2; Q16M3 = $q16Ids.q16m3 } 'require'
    if ($posRun.ExitCode -ne 0) { throw "q16_pos failed: $($posRun.Output)" }
    $m1AfterPos = Get-Q16SpamapBoxes $q16Ids.q16m1
    $m2AfterPos = Get-Q16SpamapBoxes $q16Ids.q16m2
    $m3AfterPos = Get-Q16SpamapBoxes $q16Ids.q16m3

    $preQ16c = (Assert-Q16Probe 'Q16c' 'old-probe-misses-m2-tube' $pA $m2AfterPos['1'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16c' 'old-probe-misses-m2-mem' $pA $m2AfterPos['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16c' 'new-probe-hits-m2-tube' $pC $m2AfterPos['1'] 0.0 $true) `
        -and (Assert-Q16Probe 'Q16c' 'new-probe-misses-m2-mem' $pC $m2AfterPos['0'] 20.0 $false)
    if ($preQ16c) {
        $cOld = Search-Q16 'Q16c-old' 'FTUB' $q16Ids.probe_q16a @() @($q16Ids.q16m2)
        $cNew = Search-Q16 'Q16c-new' 'FTUB' $q16Ids.probe_q16c @($q16Ids.q16m2) @()
        $q16Results.Q16c = $cOld -and $cNew
    } else {
        $q16Results.Q16c = $false
    }

    # Q16d: delete middle member q16m2 -> q16m1 spans into probe_q16d!
    $preQ16dBefore = (Assert-Q16Probe 'Q16d' 'miss-pre-m1-tube' $pD $m1AfterPos['1'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16d' 'miss-pre-m2-tube' $pD $m2AfterPos['1'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16d' 'miss-pre-m3-tube' $pD $m3AfterPos['1'] 20.0 $false)
    $delRun = Apply-Q16 'q16_delete' @{ Q16M1 = $q16Ids.q16m1; Q16M2 = $q16Ids.q16m2; Q16M3 = $q16Ids.q16m3 } 'require'
    if ($delRun.ExitCode -ne 0) { throw "q16_delete failed: $($delRun.Output)" }
    $m1AfterDel = Get-Q16SpamapBoxes $q16Ids.q16m1
    $m3AfterDel = Get-Q16SpamapBoxes $q16Ids.q16m3

    $preQ16d = $preQ16dBefore `
        -and (Assert-Q16Probe 'Q16d' 'hit-new-m1-spanning-tube' $pD $m1AfterDel['1'] 0.0 $true) `
        -and (Assert-Q16Probe 'Q16d' 'miss-post-m1-mem' $pD $m1AfterDel['0'] 20.0 $false) `
        -and (Assert-Q16Probe 'Q16d' 'miss-post-m3-mem' $pD $m3AfterDel['0'] 20.0 $false)
    $q16Results.Q16d = $preQ16d -and (Search-Q16 'Q16d' 'FTUB' $q16Ids.probe_q16d @($q16Ids.q16m1) @($q16Ids.q16m2, $q16Ids.q16m3))

    # Q16e: E3D moves q16m1 POS and SAVEWORKs -> reconcile whole Branch_Tree 11 words per entry!
    Invoke-E3D 'write_gate_e3d_saves.mac.template' 'Q16e.mac' @{ Q16 = '1'; MAIN = $q16Ids.q16m1 } -stateful | Out-Host
    $saveText = Get-Q16Block (Read-LogText (Join-Path $logDir 'Q16e.log')) 'Q16e'
    $mSes = [regex]::Matches($saveText, 'Last saved session number (\d+)')
    if ($mSes.Count -ne 1 -or $saveText -match 'ERROR|\(\d+,\s*\d+\)') {
        throw 'Q16e SAVEWORK session evidence invalid'
    }
    $e3dSes = [int]$mSes[0].Groups[1].Value
    $chkRun = Invoke-Native {
        & $descriptor spamap-check --input $copyDb --session "$copyDb=$e3dSes" --schema $q16Schema --rules confirmed --refno $q16Ids.q16bran --catalogue $q16CataloguePath
    }
    $chkRun.Output | Set-Content (Join-Path $logDir 'Q16e-check.json')
    if ($chkRun.ExitCode -eq 0) {
        $chkJson = $chkRun.Output | ConvertFrom-Json
        $br = $chkJson.databases[0].branch
        $q16eOk = $true
        foreach ($item in @('entries_k', 'tube', 'head', 'member_built_in', 'member_given')) {
            $m = $br.$item
            if ($m.waiting -ne 0 -or $m.counterexamples -ne 0 -or $m.agree -ne $m.total) {
                $q16eOk = $false
                foreach ($miss in @($m.misses)) {
                    Write-Output ("Q16e diff [{0}]: stored={1} codec={2}" -f $item, ($miss.stored | ConvertTo-Json -Compress), ($miss.codec | ConvertTo-Json -Compress))
                }
            }
        }
        $q16Results.Q16e = $q16eOk
    } else {
        Write-Output "Q16e spamap-check failed: $($chkRun.Output)"
        $q16Results.Q16e = $false
    }
} catch {
    Write-Output "Q16 stopped: $($_.Exception.Message)"
}

foreach ($line in (Get-Q16Verdicts $q16Results $q16BranchReportOk)) {
    Write-Output $line
    if ($line.StartsWith('FAIL')) { $script:failures++ }
}
$q16Ids | ConvertTo-Json | Set-Content (Join-Path $logDir 'q16-refnos.json')
Write-Output "TIME q16_seconds=$($q16Clock.Elapsed.TotalSeconds)"
