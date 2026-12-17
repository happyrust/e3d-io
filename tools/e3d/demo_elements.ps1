# The batch writer and create_branch expose different report layouts. Keep the real
# reports intact and use the same per-element keys on both sides of the comparison.
function Get-DemoElements([string]$Shape, $Report) {
    $refs = [ordered]@{}
    if ($Shape -eq 'Nozzle') {
        $refs.PIPE = $Report.parent_pipe
        $refs.BRAN = $Report.branch
        $ids = 'F1','G1','F2','V1','F3','G2','F4','E1','E2'
        for ($i = 0; $i -lt $ids.Count; $i++) { $refs[$ids[$i]] = $Report.members[$i].refno }
        $refs.N1 = $Report.head_connection.target
        $refs.N4 = $Report.tail_connection.target
    } else {
        foreach ($item in $Report.ops) {
            $key = if ($Shape -eq 'Valve' -and $item.index -gt 1) { $item.id } else { $item.noun }
            $refs[$key] = $item.refno
        }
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
        if ($row.key -like 'members:*' -or $row.noun -eq 'ZONE') {
            throw "PIPE creation changed the parent or member order at $($row.refno) ($($row.key))"
        }
    }
}
