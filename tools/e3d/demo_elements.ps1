function Get-DemoElements([string]$Shape, $Report) {
    $refs = [ordered]@{ PIPE=$Report.pipe; BRAN=$Report.branch }
    $ids = @()
    if ($Shape -eq 'Elbow') { $ids = @('ELBO') }
    if ($Shape -in 'Valve','Nozzle') { $ids = @('F1','G1','F2','V1','F3','G2','F4') }
    if ($Shape -eq 'Nozzle') { $ids += @('E1','E2') }
    if ($ids.Count -ne $Report.members.Count) { throw "Wrong $Shape member count" }
    for ($i=0; $i -lt $ids.Count; $i++) { $refs[$ids[$i]] = $Report.members[$i].refno }
    if ($Shape -eq 'Nozzle') {
        $refs.N1 = $Report.head_connection.target
        $refs.N4 = $Report.tail_connection.target
    }
    return $refs
}

function Export-DemoDescriptors($Refs, [string]$Sandbox, [string]$Descriptor, [string]$Schema) {
    foreach ($key in $Refs.Keys) {
        $dbno = if ($key -in 'N1','N4') { 7997 } else { 8000 }
        $path = "$Sandbox\AvevaMarineSample\ams000\ams$($dbno)_0001"
        $ref = $Refs[$key]
        $file = "$Sandbox\$key.json"
        & $Descriptor extract --db $path --schema $Schema --refno $ref > $file
        if ($LASTEXITCODE) { throw "Cannot extract $key from $path" }
        $element = Get-Content -LiteralPath $file -Raw | ConvertFrom-Json
        if ($element.refno.display -ne $ref) { throw "Wrong reference in $file" }
        if ($key -in 'N1','N4') {
            $cref = ($element.attributes | Where-Object name -eq CREF).value.display
            if ($element.noun_name -ne 'NOZZ' -or $cref -ne $Refs.BRAN) { throw "Wrong $key CREF in $file" }
        } elseif ($key -eq 'BRAN' -and $Refs.Contains('N1')) {
            foreach ($attr in 'HREF','TREF') {
                $expected = if ($attr -eq 'HREF') { $Refs.N1 } else { $Refs.N4 }
                if (($element.attributes | Where-Object name -eq $attr).value.display -ne $expected) {
                    throw "Wrong $attr in $file"
                }
            }
        }
    }
}

function Assert-DemoNozzlesFree([string]$Descriptor, [string]$Schema, [string]$PeerPath) {
    Assert-NoReparse $PeerPath
    foreach ($ref in '24381/57710','24381/57713') {
        $nozzle = & $Descriptor extract --db $PeerPath --schema $Schema --refno $ref | ConvertFrom-Json
        if ($LASTEXITCODE -or $nozzle.refno.display -ne $ref -or $nozzle.noun_name -cne 'NOZZ' -or
            ($nozzle.attributes | Where-Object name -eq CREF).value.display -ne '0/0') {
            throw "Expected an unconnected NOZZ $ref in $PeerPath"
        }
    }
}

function Assert-DemoPipeOrder($Report, [int]$ExitCode, [string]$Native, [string]$Writer, [long]$Session) {
    Assert-ProjectParityInputs $Report $Native $Writer $Session
    $null = Get-ProjectParityScopes $Report $ExitCode
    $records = $Report.content.record
    $summary = $Report.summary.scopes.record
    if ($records.diffs -isnot [array] -or $records.diffs.Count -ne $summary.diffs -or
        $records.compared -lt 2 -or $records.unexempted_count -ne $summary.unexempted) {
        throw 'Incomplete PIPE creation record comparison'
    }
    foreach ($row in $records.diffs) {
        # A one-word continuation pad is reported by session-diff separately
        # from membership and order. Never hide it in the raw comparison.
        if ($row.key -eq 'members:slack' -and $row.noun -eq 'BRAN' -and
            $row.a -is [array] -and $row.b -is [array] -and
            (($row.a.Count -eq 1 -and $row.a[0] -is [long] -and $row.a[0] -eq 0 -and !$row.b.Count) -or
             ($row.b.Count -eq 1 -and $row.b[0] -is [long] -and $row.b[0] -eq 0 -and !$row.a.Count))) {
            Write-Warning "Session comparison retains BRAN member padding difference at $($row.refno)"
            continue
        }
        if ($row.key -like 'members:*' -or $row.noun -eq 'ZONE') {
            throw "PIPE creation changed the parent or member order at $($row.refno) ($($row.key))"
        }
    }
}
