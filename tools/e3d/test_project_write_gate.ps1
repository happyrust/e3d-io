$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'project_write_checks.ps1')

$db = 'D:\fixture\ams8000_0001'
$reason = "${db}: the file is in write mode — another writer holds the write lock; nothing was changed"
Assert-ProjectLockRefusal 1 $reason $db
Assert-ProjectLockRefusal 1 ($reason.Replace('write lock','sentinel lock')) $db
foreach ($bad in @(@(0,$reason), @(2,$reason), @(1,"$db error reading locked.ops.json"), @(1,$reason.Replace('8000','7999')))) {
    try { Assert-ProjectLockRefusal $bad[0] $bad[1] $db } catch { continue }
    throw "Accepted invalid lock result $bad"
}
Write-Output 'PASS write-lock refusal and four negative checks'

# Keep the TTY spacing in B 10 and the NOZZ verdict after END, as in the N5 readback.
$tail = '                B 10 TAIL  REFERENCE NOT SET'
$clean = '*--* NO DATA INCONSISTENCIES *--*'
$conn = @"
GATE-CONN-BEGIN
Name /GATE-CLI-CONN
Href NOZZLE 1 of SUBEQUIPMENT /-RX-CCV-001RF
Hbore 65mm
Hconnect FBD
Lhead true
GATE-CHECK-CONN-BEGIN
Date 15 Dec 2026 Time 11:34
BRANCH /GATE-CLI-CONN
$tail
END
GATE-CHECK-CONN-END
Type ELBO
Cref /GATE-CLI-CONN
GATE-CHECK-NOZZ-BEGIN
Date 15 Dec 2026 Time 11:34
NOZZLE =24381/57710
END
$clean
GATE-CHECK-NOZZ-END
GATE-CONN-END
"@
$logs = @{
    Empty = "GATE-EMPTY-BEGIN`nName /GATE-CLI-EMPTY`nHbore 65mm`nA 10 HEAD  REFERENCE NOT SET`nB 10 TAIL  REFERENCE NOT SET`nC540 THIS BRANCH HAS NO COMPONENTS`nGATE-EMPTY-END"
    Conn = $conn
    Merged = "GATE-MERGED-BEGIN`nName /GATE-CLI-MERGED`nGATE-MERGED-END"
    Save = "GATE-SAVE-BEGIN`nDescription E3D-GATE-TOUCHED`nGATE-SAVE-END"
}
Assert-ProjectWriteLogs $logs
Write-Output 'control PASS'

function Assert-Rejected([string]$Name, [string]$Log, [string]$Key = 'Conn') {
    $case = $logs.Clone()
    $case[$Key] = $Log
    try {
        Assert-ProjectWriteLogs $case
    } catch {
        Write-Output "$Name REFUSED"
        return
    }
    throw "$Name unexpectedly passed"
}

Assert-Rejected 'D410' $conn.Replace($tail, "$tail`n    D410 BAD ARRIVE GEOMETRY")
Assert-Rejected 'E710' $conn.Replace($tail, "$tail`n    E710 BAD LEAVE GEOMETRY")
Assert-Rejected 'NOZZ' $conn.Replace($clean, '')
Assert-Rejected 'CheckErr' "$conn`nCHECK-CONN-ERR"
Assert-Rejected 'NavErr' "$conn`nNAV-NOZZ-ERR"
Assert-Rejected 'NoCref' $conn.Replace('Cref /GATE-CLI-CONN', '')
Assert-Rejected 'Wrong NOZZ number' $conn.Replace('Href NOZZLE 1', 'Href NOZZLE 11')
Assert-Rejected 'Wrong CREF suffix' $conn.Replace('Cref /GATE-CLI-CONN', 'Cref /GATE-CLI-CONN-OTHER')
Assert-Rejected 'Wrong branch name' $conn.Replace('Name /GATE-CLI-CONN', 'Name /GATE-CLI-CONN-OTHER')
Assert-Rejected 'Wrong bore' $logs.Empty.Replace('65mm', '165mm') Empty
Assert-Rejected 'Unrelated true' $conn.Replace('Lhead true', 'Lhead false other true')
Assert-Rejected 'Unrelated ELBO' $conn.Replace('Type ELBO', 'Type ELBOW')

Assert-Rejected 'clean verdict on BRAN only' $conn.Replace($clean, '').Replace($tail, $clean)
Assert-Rejected 'clean verdict outside CHECK' $conn.Replace($clean, '').Replace('GATE-CONN-END', "$clean`nGATE-CONN-END")
Assert-Rejected 'geometry outside CHECK' $conn.Replace('Type ELBO', "Type ELBO`nD410 BAD ARRIVE GEOMETRY")
Assert-Rejected 'tail outside CHECK' $conn.Replace('Type ELBO', "Type ELBO`n$tail")
Assert-Rejected 'tail on NOZZ' $conn.Replace($clean, "$tail`n$clean")
Assert-Rejected 'other BRAN diagnostic' $conn.Replace($tail, "$tail`n    A 10 HEAD REFERENCE NOT SET")
Assert-Rejected 'wrong B 10' $conn.Replace($tail, 'B 10 unexpected')
Assert-Rejected 'empty BRAN check' $conn.Replace($tail, '')
Assert-Rejected 'mixed NOZZ results' $conn.Replace($clean, "D410 BAD ARRIVE GEOMETRY`n$clean")
Assert-Rejected 'truncated conclusion' $conn.Replace($clean, '*--* NO DATA INCONSISTEN')
Assert-Rejected 'truncated banner' $conn.Replace($clean, '*--* NO DATA INCONSISTENCIES')
Assert-Rejected 'truncated log' $conn.Substring(0, $conn.IndexOf('GATE-CONN-END'))
Assert-Rejected 'reversed checks' $conn.Replace('CHECK-NOZZ', 'CHECK-TMP').Replace('CHECK-CONN', 'CHECK-NOZZ').Replace('CHECK-TMP', 'CHECK-CONN')
foreach ($marker in 'GATE-CONN-BEGIN', 'GATE-CHECK-CONN-BEGIN', 'GATE-CHECK-CONN-END', 'GATE-CHECK-NOZZ-BEGIN', 'GATE-CHECK-NOZZ-END', 'GATE-CONN-END') {
    Assert-Rejected "missing $marker" $conn.Replace($marker, '')
    Assert-Rejected "duplicate $marker" $conn.Replace($marker, "$marker`n$marker")
}
Assert-Rejected 'SAVEWORK failure' "$($logs.Save)`nDatabase locked" Save
Assert-Rejected 'missing SAVEWORK readback' $logs.Save.Replace('E3D-GATE-TOUCHED', '') Save
Assert-Rejected 'missing bore' $logs.Empty.Replace('65mm', '') Empty
Assert-Rejected 'missing LHEA' $conn.Replace('Lhead true', '')
Assert-Rejected 'missing HREF' $conn.Replace('Href NOZZLE 1', '')
Assert-Rejected 'missing ELBO' $conn.Replace('Type ELBO', '')
Assert-Rejected 'missing FBD' $conn.Replace('FBD', '')
Assert-Rejected 'missing merged branch' $logs.Merged.Replace('/GATE-CLI-MERGED', '') Merged
$logs.Gui = "GATE-GUI-BEGIN`nName /GATE-GUI-BRAN`nGATE-GUI-END"
$logs.Conn = ($conn.Replace($tail, 'B 10 TAIL REFERENCE NOT SET').Replace('/-RX-CCV-001RF', '/E710-VALVE') -replace '\r?\n', "`r`n")
Assert-ProjectWriteLogs $logs
Write-Output 'PASS GUI readback and component name containing E710'
Assert-Rejected 'GUI navigation' "$($logs.Gui)`nNAV-GUI-ERR" Gui
Assert-Rejected 'missing GUI branch' $logs.Gui.Replace('/GATE-GUI-BRAN', '') Gui
Write-Output 'PASS project write TTY checks (offline)'

$saved = [pscustomobject]@{
    noun_name = 'BRAN'
    refno = [pscustomobject]@{display='24384/26731'}
    attributes = @(
        [pscustomobject]@{name='NAME'; value='/GATE-CLI-EMPTY'; status=[pscustomobject]@{kind='decoded_explicit'}}
        [pscustomobject]@{name='DESC'; value='E3D-GATE-TOUCHED'; status=[pscustomobject]@{kind='decoded_explicit'}}
        [pscustomobject]@{name='CACHID'; value=1; status=[pscustomobject]@{kind='decoded_explicit'}}
    )
}
Assert-ProjectSavedBranch $saved '24384/26731'
$badSaves = @{
    wrongId = { $copy.refno.display = '24384/26732' }
    wrongNoun = { $copy.noun_name = 'PIPE' }
    wrongBranch = { $copy.attributes[0].value = '/GATE-CLI-OTHER' }
    lostDescription = { $copy.attributes[1].value = 'previous' }
    lostCache = { $copy.attributes = @($copy.attributes[0], $copy.attributes[1]) }
    default = { $copy.attributes[1].status.kind = 'template_default' }
    duplicate = { $copy.attributes += $copy.attributes[1] }
    missing = { $copy.attributes = @($copy.attributes[0]) }
    arrayValue = { $copy.attributes[1].value = @('E3D-GATE-TOUCHED') }
    arrayResult = { $script:copy = @($copy) }
}
foreach ($name in $badSaves.Keys) {
    $copy = $saved | ConvertTo-Json -Depth 6 | ConvertFrom-Json
    & $badSaves[$name]
    try { Assert-ProjectSavedBranch $copy '24384/26731' } catch {
        if ($_.Exception.Message -notlike 'SAVEWORK*') { throw }
        continue
    }
    throw "SAVEWORK accepted $name"
}
Write-Output "PASS SAVEWORK readback and $($badSaves.Count) refusals"

# Check file presence without starting E3D or invoking a build.
. (Join-Path $PSScriptRoot 'project_runtime.ps1')
# Keep process doubles local. These tests never start or stop E3D.
& {
    $state = @{checks=0; busy=$true}
    function Get-Process { $state.checks++; if ($state.busy) { 'des' } }
    function Start-Sleep { $state.busy=$false }
    $blocked = $false
    try { Wait-ProjectDesignIdle 0 } catch { $blocked = $_.Exception.Message -like '*design session is already running*' }
    if (-not $blocked -or -not $state.busy) { throw 'Default must fail immediately on a busy session' }
    Wait-ProjectDesignIdle 5
    if ($state.checks -ne 3 -or $state.busy) { throw 'Did not recheck after the other session exited' }
    Wait-ProjectDesignIdle 0
}
Write-Output 'PASS design session refusal and bounded wait'


$install = Join-Path ([IO.Path]::GetTempPath()) ('write-gate-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -Path $install -ItemType Directory
try {
    foreach ($file in 'des.exe', 'core.dll') {
        $path = Join-Path $install $file
        foreach ($state in 'missing', 'directory') {
            if ($state -eq 'directory') { $null = New-Item -Path $path -ItemType Directory }
            $message = $null
            try { Assert-ProjectWriteRuntime $install } catch { $message = $_.Exception.Message }
            if ($message -ne "Missing E3D runtime file $path") {
                throw "Expected $state $file to fail the runtime check, got: $message"
            }
        }
        Remove-Item -LiteralPath $path
        $null = New-Item -Path $path -ItemType File
    }
    Assert-ProjectWriteRuntime $install
    foreach ($file in 'Startup.dll', 'E3DNativeFixup.dll') {
        $null = New-Item -Path (Join-Path $install $file) -ItemType File
    }
    Assert-ProjectWriteRuntime $install
    Write-Output 'PASS runtime file checks with and without optional modules'
} finally {
    Remove-Item -LiteralPath $install -Force -Recurse
}

# These are the two result shapes emitted by spamap-check --rules confirmed.
$top = @{agree=1; total=1; waiting=0; first=@()}
$branch = @{agree=1; total=1; waiting=0; counterexamples=0; misses=@()}
$id = '24383/101743'
$path = Join-Path ([IO.Path]::GetTempPath()) 'ams7999_0001'
$valid = @{
    rules='confirmed'; errors=@()
    databases=@(@{
        path=$path; refno=$id; sesno=243; entries=1; authored_elements=1; unreadable_records=@()
        key0=$top; entries_k=$top; flags=$top; built_in_aabb=$top; coverage=$top
        branch=@{
            catalogue_unreachable=@{count=0; first=@()}
            entries_k=$branch; head=$branch; member_built_in=$branch; member_given=$branch; tube=$branch
        }
    })
} | ConvertTo-Json -Depth 8
Assert-ProjectSpamap ($valid | ConvertFrom-Json) $path $id 243 1
$empty = $valid | ConvertFrom-Json
foreach ($item in $empty.databases[0].branch.tube, $empty.databases[0].branch.member_built_in,
    $empty.databases[0].branch.member_given, $empty.databases[0].built_in_aabb) {
    $item.total = $item.agree = 0
}
Assert-ProjectSpamap $empty $path $id 243 1
$invalid = @{
    wrongBranch={ $db.refno='24383/101745' }
    wrongPath={ $db.path=$path+'-other' }
    wrongRules={ $report.rules='unknown' }
    wrongSession={ $db.sesno=242 }
    wrongCount={ $db.entries=0 }
    noBranch={ $db.PSObject.Properties.Remove('refno') }
    emptyTube={ $db.branch.tube=[pscustomobject]@{} }
    missingCounter={ $db.branch.head.PSObject.Properties.Remove('counterexamples') }
    missingWaiting={ $db.coverage.PSObject.Properties.Remove('waiting') }
    invalidCount={ $db.branch.head.waiting='0' }
    negative={ $db.key0.total=-1; $db.key0.agree=-1 }
    emptyStats={ $db.entries_k.total=0; $db.entries_k.agree=0 }
    missingTotal={ $db.branch.head.PSObject.Properties.Remove('total') }
    missingAgree={ $db.branch.head.PSObject.Properties.Remove('agree') }
    missingList={ $db.branch.tube.PSObject.Properties.Remove('misses') }
    unreadable={ $db.unreadable_records=@('bad record') }
    missedTube={ $db.branch.tube.misses=@('missing') }
    failedCheck={ $db.branch.member_given.counterexamples=1 }
    unreachable={ $db.branch.catalogue_unreachable.count=1 }
    countAbsent={ $db.branch.catalogue_unreachable.PSObject.Properties.Remove('count') }
    arrayInsteadOfObject={ $db.branch.head=@($db.branch.head) }
    missingCatalogueList={ $db.branch.catalogue_unreachable.PSObject.Properties.Remove('first') }
    notConfirmed={ $report.rules='Confirmed' }
    noTable={ $db | Add-Member -NotePropertyName spamap -NotePropertyValue 'no_table' }
    nonInteger={ $db.authored_elements=1.2 }
    zeroHead={ $db.branch.head.total=0; $db.branch.head.agree=0 }
    flagMismatch={ $db.flags.total=2; $db.flags.agree=2 }
    missingListTop={ $db.key0.PSObject.Properties.Remove('first') }
    hiddenFailure={ $db.branch.catalogue_unreachable.first=@('unresolved') }
    listOfReports={ $script:report=@($report) }
    nullCount={ $db.branch.head.total=$null }
    stringSession={ $db.sesno='243' }
    errorPresent={ $report.errors=@('failed') }
    wrongType={ $report.errors=''; $db.unreadable_records=$null }
}
foreach ($name in $invalid.Keys) {
    $report = $valid | ConvertFrom-Json
    $db = $report.databases[0]
    & $invalid[$name]
    try { Assert-ProjectSpamap $report $path $id 243 1 } catch {
        if ($_.Exception.Message -notlike 'SPAMAP*') { throw }
        continue
    }
    throw "SPAMAP accepted $name"
}
Write-Output "PASS SPAMAP control and $($invalid.Count) refusals"

# The headless Studio report must identify the same copy and a single new session.
$studioDb = Join-Path ([IO.Path]::GetTempPath()) 'ams8000_0001'
$studioResult = [pscustomobject]@{
    dry_run=$false; primary_dbno=8000; primary_path=$studioDb; parent_pipe='24384/2516'
    branch='24384/26732'; written_sesno=1216
}
Assert-StudioCommit $studioResult $studioDb 1215 1216
$studioFailures = @{
    preview = { $s.dry_run = $true }
    missingFlag = { $s.PSObject.Properties.Remove('dry_run') }
    otherPath = { $s.primary_path = "$studioDb.other" }
    otherDb = { $s.primary_dbno = 7999 }
    otherPipe = { $s.parent_pipe = '24384/2517' }
    badBranch = { $s.branch = "24384/26732$([char]10)" }
    stringSession = { $s.written_sesno = '1216' }
    wrongSession = { $s.written_sesno = 1215 }
    noWrite = { $s.written_sesno = 1215; $after.value = 1215 }
    twoWrites = { $s.written_sesno = 1217; $after.value = 1217 }
}
foreach ($name in $studioFailures.Keys) {
    $s = $studioResult.PSObject.Copy()
    $after = @{value=1216}
    & $studioFailures[$name]
    try { Assert-StudioCommit $s $studioDb 1215 $after.value } catch {
        if ($_.Exception.Message -notlike 'Studio report*') { throw }
        continue
    }
    throw "Studio accepted $name"
}
Write-Output "PASS Studio report and $($studioFailures.Count) refusals"

# The supplied binary must be checked before building, copying, or starting E3D.
$gate = Join-Path $PSScriptRoot 'project_write_gate.ps1'
$missingExe = Join-Path $studioDb 'missing.exe'
$work = Join-Path ([IO.Path]::GetTempPath()) ('studio-preflight-' + [guid]::NewGuid().ToString('N'))
foreach ($include in $false, $true) {
    $expected = if ($include) { "Missing Studio executable: $missingExe" } else { 'Use -StudioExe with -IncludeGui.' }
    $message = $null
    try {
        & $gate -OriginalProject $PSScriptRoot -WorkRoot $work -E3dRunner $missingExe -IncludeGui:$include -StudioExe $missingExe
    } catch { $message = $_.Exception.Message }
    if ($message -cne $expected -or (Test-Path -LiteralPath $work)) { throw "Invalid Studio preflight result: $message" }
}
Write-Output 'PASS Studio preflight without IncludeGui and with a missing executable'

# Both straight branches have a real head tube. A template default must not pass.
$studioSaved = $saved | ConvertTo-Json -Depth 6 | ConvertFrom-Json
$studioSaved.refno.display = $studioResult.branch
$studioSaved.attributes[0].value = '/GATE-GUI-BRAN'
$studioSaved.attributes = @($studioSaved.attributes[0], $saved.attributes[2])
Assert-ProjectSavedBranch $studioSaved $studioResult.branch -Studio
$badStudio = @{
    otherName = { $copy.attributes[0].value = '/GATE-CLI-EMPTY' }
    otherId = { $copy.refno.display = '24384/26731' }
    missingCache = { $copy.attributes = @($copy.attributes[0]) }
    defaultCache = { $copy.attributes[1].status.kind = 'template_default' }
    wrongCache = { $copy.attributes[1].value = 0 }
    stringCache = { $copy.attributes[1].value = '1' }
    duplicateCache = { $copy.attributes += $copy.attributes[1] }
}
foreach ($name in $badStudio.Keys) {
    $copy = $studioSaved | ConvertTo-Json -Depth 6 | ConvertFrom-Json
    & $badStudio[$name]
    try { Assert-ProjectSavedBranch $copy $studioResult.branch -Studio } catch {
        if ($_.Exception.Message -notlike 'SAVEWORK*') { throw }
        continue
    }
    throw "Studio readback accepted $name"
}
Write-Output "PASS Studio readback and $($badStudio.Count) refusals"
