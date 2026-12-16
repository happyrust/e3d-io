$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'project_write_checks.ps1')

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

# Check the live preflight without starting des.exe or invoking a build.
. (Join-Path $PSScriptRoot 'project_runtime.ps1')
function Get-AuthenticodeSignature([string]$LiteralPath) {
    $name = Split-Path $LiteralPath -Leaf
    $script:checkedFiles += $name
    $status = if ($name -eq $script:badFile) { 'HashMismatch' } else { 'Valid' }
    $publisher = if ($name -eq $script:otherPublisher) { 'CN=Other' } else { 'CN=AVEVA Group Limited' }
    [pscustomobject]@{ Status = $status; SignerCertificate = @{ Subject = $publisher } }
}
$install = Join-Path ([IO.Path]::GetTempPath()) ('write-gate-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -Path $install -ItemType Directory
try {
    foreach ($file in 'des.exe', 'core.dll') {
        $null = New-Item -Path (Join-Path $install $file) -ItemType File
    }
    $script:checkedFiles = @()
    $script:badFile = ''
    $script:otherPublisher = ''
    Assert-ProjectWriteRuntime $install
    if (($script:checkedFiles -join ',') -ne 'des.exe,core.dll') { throw 'Missing live signature check' }
    foreach ($file in 'des.exe', 'core.dll', 'Startup.dll', 'E3DNativeFixup.dll') {
        if ($file -in 'Startup.dll', 'E3DNativeFixup.dll') {
            $null = New-Item -Path (Join-Path $install $file) -ItemType File
        }
        foreach ($issue in 'badFile', 'otherPublisher') {
            $script:badFile = ''
            $script:otherPublisher = ''
            Set-Variable -Name $issue -Value $file -Scope Script
            $refused = $false
            try { Assert-ProjectWriteRuntime $install } catch { $refused = $_.Exception.Message.Contains($file) }
            if (-not $refused) { throw "Live gate accepted $issue for $file" }
        }
    }
    Write-Output 'PASS live runtime checks on simulated signatures'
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
