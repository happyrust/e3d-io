# Offline contract tests; no sample writes, external runner, or build.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')
function Assert([bool]$ok, [string]$message) { if (-not $ok) { throw $message } }
$root = Join-Path $PSScriptRoot 'parity_cases/project'
foreach ($name in 'a-wide-pipe-1-member', 'a-wide-pipe-20-members', 'a-pipe-cascade-observe', 'a-pipe-cascade-e3d-set') {
    $case = Join-Path $root $name
    $dbs = @(Get-ProjectParityRelativePaths (Join-Path $case 'dbs.txt'))
    Assert ($dbs.Count -eq 1 -and $dbs[0] -ceq 'ams000\ams8000_0001') "$name wrong comparison database"
    $catalogues = @(Get-ProjectParityRelativePaths (Join-Path $case 'catalogues.txt'))
    Assert ($catalogues.Count -eq 4) "$name missing catalogue fixture"
    $fill = @{}
    if (Test-Path -LiteralPath (Join-Path $case 'setup.json')) {
        $rejected = $false
        try { $null = Resolve-ProjectParityFixture $case @{} } catch { if ($_.Exception.Message -match 'unbound placeholder') { $rejected = $true } else { throw } }
        Assert $rejected "$name accepted an unbound setup refno"
        $fill.SETUP0 = '24384/98123'
    }
    $fixture = Resolve-ProjectParityFixture $case $fill
    $pml = @($fixture.Pml | ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('--') })
    Assert ($pml[0] -ceq ('=' + $fixture.Target)) "$name project target does not match E3D"
    $ops = $fixture.Ops | ConvertFrom-Json
    if ($name -eq 'a-pipe-cascade-e3d-set') {
        Assert ($ops.ops.Count -eq 2 -and $ops.ops[0].op -ceq 'set' -and $ops.ops[1].op -ceq 'insert') "$name must stay one two-operation batch"
        Assert ($ops.ops[0].refno -ceq $fixture.Target -and $ops.ops[1].owner -ceq $fixture.Target) "$name lost fixture owner"
        Assert (($ops.ops[0].attrs.PSObject.Properties.Name -join ',') -ceq 'TPRESS,PLANU') "$name changed explicit attribute order"
        Assert ($pml.Count -eq 4 -and $pml[1] -ceq 'TPRESS 6.5' -and $pml[2] -ceq "PLANU 'N1-PLANU'") "$name changed E3D operation order"
        $branch = $ops.ops[1].attrs.NAME
    } else {
        Assert ($ops.kind -ceq 'create_branch') "$name no longer tests native create_branch"
        $branch = $ops.name
    }
    Assert ($pml[-1] -ceq "NEW BRAN $branch") "$name E3D and writer branches differ"
    Write-Output "OK $name"
}
foreach ($case in Get-ChildItem -Directory -LiteralPath (Join-Path $PSScriptRoot 'project_parity_cases')) {
    $fixture = Resolve-ProjectParityFixture $case.FullName @{}
    Assert ([bool]($fixture.Ops | ConvertFrom-Json).kind) "$($case.Name) existing manifest lost its project operation"
}
# Exempted session/page0 differences are not identical bytes. Keep both counts visible.
$counts = [ordered]@{}
foreach ($scope in 'session', 'page0', 'base', 'elements', 'record', 'table', 'page1') { $counts[$scope] = @{ diffs = 0; unexempted = 0 } }
$counts.page0.diffs = 1
$report = @{ summary = @{ scopes = $counts; pass = $true } } | ConvertTo-Json -Depth 8 | ConvertFrom-Json -NoEnumerate
$counts = $report.summary.scopes
$rows = @(Get-ProjectParityScopes $report 0)
Assert ($rows.Count -eq 7 -and $rows -contains 'page0 1/0') 'lost a scope or conflated raw/exempted counts'
# A single JSON object and integral counts are required on both live and archived comparisons.
$control = $report | ConvertTo-Json -Depth 8
$invalid = [ordered]@{
    textDiff = { $row.diffs = '1' }
    booleanCount = { $row.unexempted = $false }
    decimalDiff = { $row.diffs = 1.5 }
    negativeDiff = { $row.diffs = -1 }
    arrayDiff = { $row.diffs = @(1) }
    missingCount = { $row.PSObject.Properties.Remove('unexempted') }
    excessCount = { $row.unexempted = 2 }
    rowArray = { $sample.summary.scopes.page0 = @($row) }
    scopesArray = { $sample.summary.scopes = @($sample.summary.scopes) }
    summaryArray = { $sample.summary = @($sample.summary) }
    reportArray = { $sample = @($sample) }
    textVerdict = { $sample.summary.pass = 'true' }
}
$accepted = @()
foreach ($name in $invalid.Keys) {
    $sample = $control | ConvertFrom-Json -NoEnumerate
    $row = $sample.summary.scopes.page0
    . $invalid[$name]
    try { $null = Get-ProjectParityScopes $sample 0 } catch { continue }
    $accepted += $name
}
Assert ($accepted.Count -eq 0) "accepted invalid session-diff cases: $accepted"
Write-Output "PASS seven-scope control and $($invalid.Count) invalid reports"
$counts.record.diffs = 1; $counts.record.unexempted = 1; $report.summary.pass = $false
$rows = @(Get-ProjectParityScopes $report 1)
Assert ($rows -contains 'record 1/1') 'ordinary unexempted difference not visible'
$mismatch = $false
try { $null = Get-ProjectParityScopes $report 0 } catch { $mismatch = $_.Exception.Message -match 'disagree' }
Assert $mismatch 'accepted contradictory exit code'
$counts.PSObject.Properties.Remove('page0')
$missing = $false
try { $null = Get-ProjectParityScopes $report 1 } catch { $missing = $_.Exception.Message -match 'Incomplete' }
Assert $missing 'accepted truncated report'
# Real sessions are newest first. E3D can append a metadata-only session on exit.
function New-History($Numbers, $Reasons) {
    $rows = @(for ($i = 0; $i -lt $Numbers.Count; $i++) {
        [pscustomobject]@{ sesno=$Numbers[$i]; tail=[pscustomobject]@{ reason=$Reasons[$i] } }
    })
    [pscustomobject]@{ db='copy.db'; newest=$Numbers[0]; sessions=$rows }
}
$single = New-History @(243,242) @(0,15)
$exited = New-History @(244,243,242) @(15,0,15)
Assert ((Get-ProjectParitySession $single 'copy.db' 242).sesno -eq 243) 'lost IO commit'
Assert ((Get-ProjectParitySession $single 'copy.db' 242 -E3d).sesno -eq 243) 'lost single SAVEWORK'
Assert ((Get-ProjectParitySession $exited 'copy.db' 242 -E3d).sesno -eq 243) 'compared the exit session'
$badHistories = [ordered]@{
    noCommit = New-History @(242,241) @(15,0)
    exitOnly = New-History @(243,242) @(15,15)
    extraCommit = New-History @(244,243,242) @(0,0,15)
    extraAndExit = New-History @(245,244,243,242) @(15,0,0,15)
    exitBeforeSave = New-History @(244,243,242) @(0,15,15)
    duplicate = New-History @(243,243,242) @(0,0,15)
    gap = New-History @(244,242) @(0,15)
    truncated = New-History @(244,243) @(15,0)
    badNumber = New-History @('243',242) @(0,15)
    badReason = New-History @(243,242) @('0',15)
    noReason = New-History @(243,242) @($null,15)
    badNewest = New-History @(243,242) @(0,15)
    wrongDb = New-History @(243,242) @(0,15)
}
$badHistories.badNewest.newest = 244
$badHistories.wrongDb.db = 'other.db'
foreach ($item in $badHistories.GetEnumerator()) {
    foreach ($live in $false, $true) {
        try { $null = Get-ProjectParitySession $item.Value 'copy.db' 242 -E3d:$live } catch {
            if ($_.Exception.Message -notmatch 'Invalid session history') { throw }
            continue
        }
        throw "Accepted $($item.Key), E3D=$live"
    }
}
$refused = $false
try { $null = Get-ProjectParitySession $exited 'copy.db' 242 } catch { $refused = $_.Exception.Message -match 'Invalid session history' }
Assert $refused 'IO appended an extra metadata session'
Write-Output "PASS three session controls and $(2 * $badHistories.Count + 1) refusals"
& (Get-Process -Id $PID).Path -NoProfile -NonInteractive -File (Join-Path $PSScriptRoot 'test_project_parity_reports.ps1')
Assert ($LASTEXITCODE -eq 0) 'failed to isolate project parity runs'
Write-Output 'Project parity fixture contracts and seven-scope verdict checks passed (no E3D run).'
