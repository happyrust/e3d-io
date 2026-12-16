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
