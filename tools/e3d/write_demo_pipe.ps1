[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [ValidateSet('Straight','Elbow','Valve','Nozzle')][string]$Shape = 'Straight'
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/demo_elements.ps1"
$Root = [IO.Path]::GetFullPath($Root)
$Project = (Resolve-Path -LiteralPath $Project).Path
Assert-NoReparse $Root
Assert-NoReparse $Project
if ((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Root $Project)) { throw 'Use a fresh private root' }
$schema = (Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
$copy = "$Root\AvevaMarineSample"
$target = "$copy\ams000\ams8000_0001"
$inputDb = "$Project\ams000\ams8000_0001"
$hash = (Get-FileHash -LiteralPath $inputDb).Hash
$descriptor = "$Bin\e3d-descriptor.exe"
$writer = "$Bin\e3d-write.exe"
foreach ($exe in $descriptor,$writer) {
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing $exe" }
}
$null = New-Item -ItemType Directory $copy
robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8 -or (Get-FileHash $target).Hash -ne $hash) { throw 'Copy failed' }
Assert-ProjectParityLiveEvars $copy $Root AMS
$base = Get-ProjectLatestSession $descriptor $target
$apply = @('project-apply','--root',$Root,'--project','AMS','--mdb','/ALL','--schema',$schema)
$peer = $null
$file = if ($Shape -eq 'Straight') { 'demo_straight.json' } else { "demo_$($Shape.ToLowerInvariant()).json" }
$branch = Get-Content -LiteralPath "$PSScriptRoot/$file" -Raw | ConvertFrom-Json
$spec = [ordered]@{kind='create_pipe';name=($branch.name -replace '/B1$','');pspe=$branch.pspe;branch=$branch}
$branch.PSObject.Properties.Remove('kind')
$branch.PSObject.Properties.Remove('pspe')
$spec | ConvertTo-Json -Depth 12 | Set-Content "$Root/pipe.ops.json" -Encoding utf8NoBOM
$apply += @('--target','24384/47','--ops',"$Root/pipe.ops.json")
if ($Shape -eq 'Nozzle') {
    $peer = "$copy\ams000\ams7997_0001"
    $inputPeer = "$Project\ams000\ams7997_0001"
    $peerHash = (Get-FileHash $inputPeer).Hash
    if ((Get-FileHash $peer).Hash -ne $peerHash) { throw 'Peer database copy failed' }
    Assert-DemoNozzlesFree $descriptor $schema $peer
    $peerSession = Get-ProjectLatestSession $descriptor $peer
}
foreach ($phase in 'preview','commit') {
    $preview = $phase -eq 'preview'
    $extra = @()
    if ($preview) { $extra += '--dry-run' }
    $reportPath = "$Root/$phase.json"
    & $writer @apply --report $reportPath @extra
    if ($LASTEXITCODE) { throw "Inspect $reportPath before any further write" }
    $result = Get-Content $reportPath -Raw | ConvertFrom-Json
    if ($result.error -or $result.dry_run -isnot [bool] -or $result.dry_run -ne $preview -or
        $result.kind -cne 'create_pipe' -or $result.primary_path -ne $target -or $result.zone -ne '24384/47' -or
        !$result.pipe -or $result.parent_pipe -ne $result.pipe -or !$result.branch -or $result.primary_dbno -ne 8000 -or
        $result.spatial_policy -ne 'require' -or $result.spatial.skipped.Count -or $result.spatial.unreachable.Count -or
        $result.selected_hstu.name -cne '/UAC1/CPP00124:P,65' -or $result.members.Count -ne $branch.members.Count -or
        $result.selected_members.Count -ne $branch.members.Count -or $result.branch_entries.Count -ne ($branch.members.Count + 1)) {
        throw "Unexpected pipe result in $reportPath"
    }
    $refs = Get-DemoElements $Shape $result
    $expected = @{ELBO='/UAC1/CPE00508:EL,65,65';FLAN='/UAC1/CPF00016:FW,65,65';GASK='/UAC1/CPG00341:GA,65';VALV='/UAC1/LDVJ22BNN0-D16:65x65'}
    for ($i=0; $i -lt $branch.members.Count; $i++) {
        $noun = $branch.members[$i].noun
        $selection = $result.selected_members[$i]
        if ($result.members[$i].noun -cne $noun -or $selection.index -ne $i -or
            !$selection.selected.spco -or $selection.selected.name -cne $expected[$noun]) { throw "Wrong selection $i" }
    }
    if ($Shape -eq 'Nozzle' -and ($refs.N1 -ne '24381/57710' -or $refs.N4 -ne '24381/57713' -or $result.one_way_notices.Count)) {
        throw 'Unexpected nozzle targets'
    }
    if ($preview) {
        if ($result.commit -or $result.peer_commits.Count -or (Get-FileHash $target).Hash -ne $hash -or
            ($peer -and (Get-FileHash $peer).Hash -ne $peerHash)) { throw 'Preview changed a database' }
        $planned = $result
    } else {
        foreach ($field in 'pipe','branch','members','selected_hstu','selected_members','branch_entries','head_connection','tail_connection') {
            if ((ConvertTo-Json -InputObject $planned.$field -Depth 15 -Compress) -cne
                (ConvertTo-Json -InputObject $result.$field -Depth 15 -Compress)) { throw "Plan changed for $field" }
        }
        if ($result.commit.base_sesno -ne $base -or $result.commit.written.sesno -ne ($base + 1) -or
            (Get-ProjectLatestSession $descriptor $target) -ne ($base + 1)) { throw 'Expected one new design session' }
        if ($peer -and ($result.peer_commits.Count -ne 1 -or $result.peer_commits[0].dbno -ne 7997 -or
            $result.peer_commits[0].written_sesno -ne ($peerSession + 1) -or (Get-FileHash $inputPeer).Hash -ne $peerHash)) {
            throw 'Unexpected peer commit'
        }
        & $descriptor verify-recovery --root $Root --report $reportPath --schema $schema > "$Root/recovery.json"
        if ($LASTEXITCODE -or (Get-Content "$Root/recovery.json" -Raw|ConvertFrom-Json).status -ne 'verified') {
            throw 'Verify actual sessions before continuing'
        }
    }
}
Export-DemoDescriptors $refs $Root $descriptor $schema
if ((Get-FileHash $inputDb).Hash -ne $hash) { throw 'Source changed' }
@(
 $spec.name
 'Q NAME'
 '!pipe = !!ce'
 '!view = !!gphViews.views[1]'
 'ADD CE'
 '!members = ARRAY()'
 '!members.append(!pipe)'
 '!volume = object VOLUME(!members)'
 '!!gphViews.look(!view, object DIRECTION(''S 45 W 35.264 D''))'
 '!!gphViews.limits(!view, !volume)'
 '!view.shaded = TRUE'
 '!view.edges = TRUE'
 '!view.refresh()'
 '!!gphViews.refreshAllViews()'
)|Set-Content "$Root/show.mac" -Encoding ascii
