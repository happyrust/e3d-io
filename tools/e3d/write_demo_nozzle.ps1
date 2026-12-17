# create_branch resolves both nozzle P1s and writes their CREFs in one peer session.
function Write-DemoConnectedBranch {
    param(
        [string]$Root, [string]$Bin, [string]$Schema, [string]$PipeRef, [long]$PipeSession
    )
    $path = "$Root\AvevaMarineSample\ams000\ams8000_0001"
    $peer = "$Root\AvevaMarineSample\ams000\ams7997_0001"
    $descriptor = "$Bin\e3d-descriptor.exe"
    $peerSession = Get-ProjectLatestSession $descriptor $peer
    $hashes = (Get-FileHash -LiteralPath $path,$peer).Hash -join ' '
    $file = "$Root\branch.ops.json"
    Copy-Item -LiteralPath "$PSScriptRoot\demo_nozzle.json" -Destination $file
    $query = Get-Content -LiteralPath $file -Raw | ConvertFrom-Json
    $apply = @('project-apply','--root',$Root,'--project','AMS','--mdb','/ALL','--schema',$Schema,
               '--target',$PipeRef,'--ops',$file)
    $catalogue = @{
        ELBO = '/UAC1/CPE00508:EL,65,65'
        FLAN = '/UAC1/CPF00016:FW,65,65'
        GASK = '/UAC1/CPG00341:GA,65'
        VALV = '/UAC1/LDVJ22BNN0-D16:65x65'
    }
    foreach ($phase in 'preview','commit') {
        $preview = $phase -eq 'preview'
        $extra = @()
        if ($preview) { $extra += '--dry-run' }
        $report = "$Root\$phase.json"
        & "$Bin\e3d-write.exe" @apply --report $report @extra | Out-Host
        if ($LASTEXITCODE) { throw "Inspect both databases and $report before any further write" }
        $r = Get-Content -LiteralPath $report -Raw | ConvertFrom-Json
        if ($r.error -or $r.dry_run -isnot [bool] -or $r.dry_run -ne $preview -or $r.primary_path -ne $path -or
            $r.parent_pipe -ne $PipeRef -or $r.primary_dbno -ne 8000 -or !$r.branch -or $r.peer_policy -ne 'require-both' -or
            $r.one_way_notices.Count -or $r.spatial_policy -ne 'require' -or $r.spatial.skipped.Count -or
            $r.spatial.unreachable.Count -or $r.members.Count -ne 9 -or $r.selected_members.Count -ne 9 -or
            $r.branch_entries.Count -ne 10 -or $r.selected_hstu.name -cne '/UAC1/CPP00124:P,65' -or
            $r.pspe -ne '13245/838763' -or $r.head_connection.target -ne '24381/57710' -or
            $r.tail_connection.target -ne '24381/57713') { throw "Unexpected connected branch in $report" }
        foreach ($end in $r.head_connection,$r.tail_connection) {
            if ($end.noun -cne 'NOZZ' -or $end.dbno -ne 7997 -or $end.ppoint -ne 1 -or
                $end.bore_mm -ne 65 -or $end.connection -cne 'FBD' -or $end.write_peer_cref -ne $true) {
                throw "Unexpected nozzle connection in $report"
            }
        }
        $refs = Get-DemoElements Nozzle $r
        $i = -1
        foreach ($key in $refs.Keys) {
            if ($key -in 'PIPE','N1','N4') { continue }
            $group = $r.branch_entries[$i + 1]
            $expected = if ($key -eq 'BRAN') { '1' } elseif ($key -in 'F1','G1','F3','G2') { '0' } else { '0,1' }
            if (!$refs[$key] -or $group.refno -ne $refs[$key] -or ($group.entries.k -join ',') -ne $expected -or
                @($group.entries | Where-Object action -ne 'register').Count) { throw "Wrong $key spatial entries in $report" }
            if ($i -ge 0) {
                $member = $r.members[$i]
                $choice = $r.selected_members[$i]
                if ($query.members[$i].name -cne "/IO-N-065/B1/$key" -or $member.noun -cne $query.members[$i].noun -or
                    $choice.index -ne $i -or !$choice.selected.spco -or $choice.selected.name -cne $catalogue[$member.noun]) {
                    throw "Wrong $key selection in $report"
                }
            }
            $i++
        }
        if ($preview) {
            if ($r.commit -or $r.peer_commits.Count -or ((Get-FileHash -LiteralPath $path,$peer).Hash -join ' ') -ne $hashes) {
                throw 'Connected preview changed a database or committed a session'
            }
        } else {
            $p = $r.peer_commits[0]
            if ($r.commit.base_sesno -ne $PipeSession -or $r.commit.written.sesno -ne ($PipeSession + 1) -or
                $r.peer_commits.Count -ne 1 -or $p.dbno -ne 7997 -or $p.path -ne $peer -or
                ($p.targets -join ',') -ne '24381/57710,24381/57713' -or $p.previous_sesno -ne $peerSession -or
                $p.written_sesno -ne ($peerSession + 1) -or (Get-ProjectLatestSession $descriptor $peer) -ne $p.written_sesno -or
                (Get-ProjectLatestSession $descriptor $path) -ne $r.commit.written.sesno) {
                throw "Unexpected design or peer session in $report"
            }
        }
    }
    return $r
}
