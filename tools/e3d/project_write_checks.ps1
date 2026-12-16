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

function Test-ProjectCount($Value) {
    ($Value -is [long] -or $Value -is [int]) -and $Value -ge 0
}

function Get-ProjectLatestSession([string]$Descriptor, [string]$Path) {
    $history = & $Descriptor sessions --db $Path | ConvertFrom-Json -NoEnumerate
    if ($LASTEXITCODE -ne 0 -or $history.db -isnot [string] -or $history.db -cne $Path -or
        -not (Test-ProjectCount $history.newest)) {
        throw "Could not determine the latest session for $Path"
    }
    $history.newest
}

# Only for the single-BRAN fixtures. Empty member and tube checks may legitimately have zero rows.
function Assert-ProjectSpamap($Report, [string]$Path, [string]$RefNo, [long]$Session, [int]$MinEntries) {
    function Assert-EmptyList($List, $Field) {
        if ($List -isnot [array] -or $List.Length -ne 0) {
            throw "SPAMAP $RefNo expected an empty array in $Field"
        }
    }
    if ($Report -isnot [pscustomobject] -or $Report.rules -isnot [string] -or $Report.rules -cne 'confirmed' -or
        $Report.databases -isnot [array] -or $Report.databases.Length -ne 1) {
        throw "SPAMAP $RefNo expected one database with confirmed rules"
    }
    Assert-EmptyList $Report.errors 'errors'
    $db = $Report.databases[0]
    if ($db -isnot [pscustomobject] -or $db.path -isnot [string] -or $db.path -cne $Path -or
        $db.refno -isnot [string] -or $db.refno -cne $RefNo -or
        -not (Test-ProjectCount $db.sesno) -or $db.sesno -ne $Session) {
        throw "SPAMAP expected $RefNo in $Path at session $Session"
    }
    if ($null -ne $db.PSObject.Properties['spamap'] -or $db.branch -isnot [pscustomobject] -or
        -not (Test-ProjectCount $db.entries) -or $db.entries -lt $MinEntries -or
        -not (Test-ProjectCount $db.authored_elements) -or $db.authored_elements -lt $MinEntries) {
        throw "SPAMAP $RefNo expected a branch with at least $MinEntries entries and authored elements"
    }
    Assert-EmptyList $db.unreadable_records 'unreadable_records'
    $unreachable = $db.branch.catalogue_unreachable
    # PowerShell synthesizes .Count even for objects without a count field.
    if ($unreachable -isnot [pscustomobject] -or $null -eq $unreachable.PSObject.Properties['count'] -or
        -not (Test-ProjectCount $unreachable.count) -or $unreachable.count -ne 0) {
        throw "SPAMAP $RefNo expected catalogue_unreachable.count = 0"
    }
    Assert-EmptyList $unreachable.first 'catalogue_unreachable.first'

    $totals = @{
        key0 = $db.entries
        flags = $db.entries
        entries_k = $db.authored_elements
        coverage = $db.authored_elements
        'branch.entries_k' = $db.authored_elements
        'branch.head' = 1
    }
    foreach ($field in 'key0', 'flags', 'entries_k', 'coverage', 'built_in_aabb', 'branch.entries_k',
        'branch.head', 'branch.member_built_in', 'branch.member_given', 'branch.tube') {
        $inBranch = $field.StartsWith('branch.')
        if ($inBranch) { $item = $db.branch.($field.Substring(7)) } else { $item = $db.$field }
        if ($item -isnot [pscustomobject] -or -not (Test-ProjectCount $item.agree) -or
            -not (Test-ProjectCount $item.total) -or -not (Test-ProjectCount $item.waiting) -or
            $item.agree -ne $item.total -or $item.waiting -ne 0 -or
            ($totals.ContainsKey($field) -and $item.total -ne $totals[$field])) {
            throw "SPAMAP $RefNo invalid $field statistics (agree=$($item.agree) total=$($item.total) waiting=$($item.waiting))"
        }
        if ($inBranch) {
            if (-not (Test-ProjectCount $item.counterexamples) -or $item.counterexamples -ne 0) {
                throw "SPAMAP $RefNo expected $field.counterexamples = 0"
            }
            Assert-EmptyList $item.misses "$field.misses"
        } else {
            Assert-EmptyList $item.first "$field.first"
        }
    }
}
