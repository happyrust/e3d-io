# Offline contract tests; no sample writes, external runner, or build.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')
function Assert([bool]$ok, [string]$message) { if (-not $ok) { throw $message } }
$inputs = [pscustomobject]@{ input_a='native'; input_b='writer'; session_a=243; session_b=243 }
Assert-ProjectParityInputs $inputs native writer 243
foreach ($key in 'input_a','input_b','session_a','session_b') {
    $bad = $inputs.PSObject.Copy()
    $bad.$key = if ($key.StartsWith('input')) { 'other' } else { 244 }
    try { Assert-ProjectParityInputs $bad native writer 243 } catch {
        if ($_.Exception.Message -notlike 'session-diff does not identify*') { throw }
        continue
    }
    throw "Accepted unrelated $key"
}
Write-Output 'PASS parity input identity and four mismatched copies or sessions'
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
# Compare equivalent low-level inputs. Unquoted unset clears a field, whereas
# the four PIPE fields inherited by E3D actually contain the text "unset".
foreach ($variant in 'v1','v2','v2h','v3a','v3b','fit') {
    $name = "x5-$variant"
    $case = Join-Path $root $name
    $fixture = Resolve-ProjectParityFixture $case @{}
    $dbs = @(Get-ProjectParityRelativePaths (Join-Path $case 'dbs.txt'))
    Assert ($dbs.Count -eq 1 -and $dbs[0] -ceq 'ams000\ams7999_0001') "$name wrong database"
    $ops = ($fixture.Ops | ConvertFrom-Json).ops
    $branch = $ops[0]
    $pml = @($fixture.Pml | ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('--') })
    Assert ($branch.owner -ceq $fixture.Target -and $pml[0] -ceq "=$($branch.owner)" -and
        $branch.at -ceq 'first' -and $pml[1] -ceq "NEW BRAN $($branch.attrs.NAME)") "$name mismatched BRAN"
    foreach ($key in 'DUTY','INSC','DSCO','PTSP') {
        Assert ($branch.attrs.$key -ceq '|unset|') "$name lost inherited $key"
    }
    $ends = $variant -notin 'v1','v3b'
    $tube = $ends -and $variant -ne 'v2h'
    $cancel = $variant -in 'v3a','v3b'
    $elbow = $cancel -or $variant -eq 'fit'
    Assert (($branch.attrs.LHEA -ceq 'true') -eq $ends -and ($branch.attrs.LTAI -ceq 'true') -eq $ends) "$name endpoint flags"
    Assert (($branch.attrs.HSTU -ceq '=13245/838807') -eq $tube -and
        ($pml -ccontains 'HSTU =13245/838807') -eq $tube) "$name HSTU mismatch"
    Assert ($ops.Count -eq (1 + [int]$elbow + [int]$cancel) -and
        ($pml -ccontains 'DELETE ELBO') -eq $cancel) "$name unexpected member operation"
    if ($elbow) {
        Assert ($ops[1].owner -ceq '@b' -and $ops[1].attrs.POSI -ceq 'true' -and $ops[1].attrs.ORIL -ceq 'true' -and
            $pml -ccontains "NEW ELBO $($ops[1].attrs.NAME)") "$name ELBO mismatch"
    }
    if ($cancel) {
        Assert ($ops[2].op -ceq 'delete' -and $ops[2].refno -ceq '@e' -and
            $pml[-2] -ceq 'DELETE ELBO' -and $pml[-1] -ceq $branch.attrs.NAME) "$name missing cancellation"
    }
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

$cacheField = [pscustomobject]@{name='CACHID'; hash=62869719; storage_type_code=3; storage=@{storage_words=1}; value=16572025; status=[pscustomobject]@{kind='decoded_explicit'}}
$v2 = [pscustomobject]@{noun_name='BRAN'; refno=[pscustomobject]@{display='1/2'}; attributes=@($cacheField)}
Assert ((Get-V2BranchCache $v2 '1/2').value -eq 16572025) 'Native observation was changed'
foreach ($fault in 'wrongBranch','missing','duplicate','string','negative','overflow','unreadable') {
    $copy = $v2 | ConvertTo-Json -Depth 6 | ConvertFrom-Json
    switch ($fault) {
        wrongBranch { $copy.refno.display='1/3' }
        missing { $copy.attributes=@() }
        duplicate { $copy.attributes += $cacheField }
        string { $copy.attributes[0].value='1' }
        negative { $copy.attributes[0].value=-1 }
        overflow { $copy.attributes[0].value=4294967296 }
        unreadable { $copy.attributes[0].status.kind='error' }
    }
    try { Get-V2BranchCache $copy '1/2' } catch {
        if ($_.Exception.Message -notlike 'Invalid V2*') { throw }
        continue
    }
    throw "Accepted $fault V2 evidence"
}
Write-Output 'PASS V2 exact value and seven invalid records'
