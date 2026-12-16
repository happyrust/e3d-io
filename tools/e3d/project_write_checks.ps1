# Shared by the live project gate and its offline TTY replay.
function Assert-ProjectConnectionCheck([string]$Text) {
    $markers = @(
        'GATE-CONN-BEGIN'
        'GATE-CHECK-CONN-BEGIN'
        'GATE-CHECK-CONN-END'
        'GATE-CHECK-NOZZ-BEGIN'
        'GATE-CHECK-NOZZ-END'
        'GATE-CONN-END'
    )
    $next = 0
    $section = ''
    $branchResult = $false
    $nozzleClean = $false
    foreach ($raw in $Text -split '\r?\n') {
        $line = $raw.Trim()
        if ($line -in $markers) {
            if ($next -ge $markers.Count -or $line -ne $markers[$next]) {
                throw "Unexpected or duplicate marker in tty_conn.log: $line"
            }
            $section = $line
            $next++
        } elseif ($section -eq 'GATE-CHECK-CONN-BEGIN' -and $line -match '^B\s*10\s+TAIL\s+REFERENCE\s+NOT\s+SET$') {
            # The fixture connects the head to the NOZZ and leaves only the tail open.
            $branchResult = $true
        } elseif ($line -match '(?<!\S)[A-Z]\s*\d{2,3}\b') {
            throw "Unexpected geometry diagnostic in tty_conn.log ($section): $line"
        } elseif ($line -eq 'NO DATA INCONSISTENCIES' -or $line -match '^\*--\*\s+NO DATA INCONSISTENCIES\s+\*--\*$') {
            if ($section -eq 'GATE-CHECK-NOZZ-BEGIN') { $nozzleClean = $true }
            if ($section -eq 'GATE-CHECK-CONN-BEGIN') { $branchResult = $true }
        }
    }
    if ($next -ne $markers.Count) { throw "Missing marker in tty_conn.log: $($markers[$next])" }
    if (-not $branchResult) { throw 'Missing connected BRAN CHECK CE result in tty_conn.log' }
    if (-not $nozzleClean) { throw 'Missing NO DATA INCONSISTENCIES in NOZZ CHECK CE output' }
}

function Assert-ProjectWriteLogs([hashtable]$Logs) {
    foreach ($text in $Logs.Values) {
        if ($text -match 'NAV-.*-ERR|CHECK-.*-ERR') {
            throw "E3D TTY log reported navigation or CHECK error: $text"
        }
    }
    $expected = @{
        Empty = @('/GATE-CLI-EMPTY')
        Conn = @('/GATE-CLI-CONN', 'Href NOZZLE 1', 'Cref /GATE-CLI-CONN', 'FBD', 'ELBO')
        Merged = @('/GATE-CLI-MERGED')
        Save = @('E3D-GATE-TOUCHED')
    }
    if ($Logs.ContainsKey('Gui')) { $expected.Gui = @('/GATE-GUI-BRAN') }
    foreach ($key in $expected.Keys) {
        foreach ($value in $expected[$key]) {
            if ($Logs[$key] -notmatch [regex]::Escape($value)) {
                throw "E3D TTY $key log missing expected text '$value'"
            }
        }
    }
    if ($Logs.Empty -notmatch '65(\.00)?mm' -or $Logs.Conn -notmatch 'true') {
        throw 'E3D TTY log failed bore/LHEA check'
    }
    if ($Logs.Save -match 'not saved|Database locked') {
        throw "E3D SAVEWORK log contains error: $($Logs.Save)"
    }
    Assert-ProjectConnectionCheck $Logs.Conn
}
