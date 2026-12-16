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
        Empty = @('Name /GATE-CLI-EMPTY', 'Hbore 65(?:\.00)?mm')
        Conn = @('Name /GATE-CLI-CONN', 'Href NOZZLE 1(?: of .+)?', 'Cref /GATE-CLI-CONN',
                 'Hconnect FBD', 'Type ELBO', 'Lhead true')
        Merged = @('Name /GATE-CLI-MERGED')
        Save = @('Description E3D-GATE-TOUCHED')
    }
    if ($Logs.ContainsKey('Gui')) { $expected.Gui = @('Name /GATE-GUI-BRAN') }
    foreach ($key in $expected.Keys) {
        $lines = @($Logs[$key] -split '\r?\n' | ForEach-Object { $_.Trim() -replace '\s+', ' ' })
        foreach ($field in $expected[$key]) {
            if (-not ($lines -match "^$field$")) {
                throw "E3D TTY $key log missing expected field '$field'"
            }
        }
    }
    if ($Logs.Save -match 'not saved|Database locked') {
        throw "E3D SAVEWORK log contains error: $($Logs.Save)"
    }
    Assert-ProjectConnectionCheck $Logs.Conn
}
