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
$ops = Get-Content "$PSScriptRoot/demo_pipe.ops.json" -Raw | ConvertFrom-Json
$prefix = ''
if ($Shape -eq 'Nozzle') {
    . "$PSScriptRoot/write_demo_nozzle.ps1"
    $peer = "$copy\ams000\ams7997_0001"
    $inputPeer = "$Project\ams000\ams7997_0001"
    $peerHash = (Get-FileHash -LiteralPath $inputPeer).Hash
    if ((Get-FileHash -LiteralPath $peer).Hash -ne $peerHash) { throw 'Peer database copy failed' }
    Assert-DemoNozzlesFree $descriptor $schema $peer
    $prefix = 'pipe-'
    $ops.ops = @($ops.ops[0])
    $ops.ops[0].attrs.NAME = '/IO-N-065'
} elseif ($Shape -ne 'Straight') {
    # Resolve the catalogue against an existing PIPE without committing the temporary branch.
    $file = "$PSScriptRoot/demo_$($Shape.ToLowerInvariant()).json"
    $query = Get-Content $file -Raw | ConvertFrom-Json
    & $writer @apply --target 24384/2516 --ops $file --dry-run --report "$Root/selection.json"
    if ($LASTEXITCODE -or (Get-FileHash $target).Hash -ne $hash) { throw 'Catalogue selection failed' }
    $choice = Get-Content "$Root/selection.json" -Raw | ConvertFrom-Json
    $tube = $choice.selected_hstu
    [array]$expectedIds = if ($Shape -eq 'Elbow') { @('E1') } else { @('F1','G1','F2','V1','F3','G2','F4') }
    $catalogue = @{
        ELBO = '/UAC1/CPE00508:EL,65,65'
        FLAN = '/UAC1/CPF00016:FW,65,65'
        GASK = '/UAC1/CPG00341:GA,65'
        VALV = '/UAC1/LDVJ22BNN0-D16:65x65'
    }
    if ($choice.dry_run -isnot [bool] -or !$choice.dry_run -or $choice.error -or $choice.commit -or
        $choice.primary_path -ne $target -or $choice.parent_pipe -ne '24384/2516' -or
        $choice.members.Count -ne $query.members.Count -or $choice.branch_entries.Count -ne ($query.members.Count + 1) -or
        $choice.pspe -notmatch '^\d+/\d+$' -or $tube.name -cne '/UAC1/CPP00124:P,65' -or !$tube.spco -or
        $query.members.Count -ne $expectedIds.Count -or $choice.selected_members.Count -ne $query.members.Count) {
        throw 'Invalid UAC1 selection preview'
    }
    $ops.ops[0].attrs.NAME = $query.name -replace '/B1$', ''
    $ops.ops[0].attrs.PSPE = "=$($choice.pspe)"
    $branch = $ops.ops[1].attrs
    $branch.NAME = $query.name
    $branch.PSPE = $ops.ops[0].attrs.PSPE
    $branch.HPOS = $query.head.pos -join ' '
    $branch.HDIR = $query.head.dir -join ' '
    $branch.HBOR = [string]$query.head.bore
    $branch.HCON = $query.head.con
    $branch.TBOR = [string]$query.tail.bore
    $branch.TCON = $query.tail.con
    $branch.HSTU = "=$($tube.spco)"
    $branch.TPOS = $query.tail.pos -join ' '
    $branch.TDIR = $query.tail.dir -join ' '
    for ($i = 0; $i -lt $query.members.Count; $i++) {
        $member = $query.members[$i]
        $id = $member.name.Split('/')[-1]
        $selection = $choice.selected_members[$i]
        $fitting = $selection.selected
        $group = $choice.branch_entries[$i + 1]
        if ($choice.members[$i].noun -cne $member.noun -or $group.refno -ne $choice.members[$i].refno -or
            $selection.index -ne $i -or $member.name -cne "$($query.name)/$($expectedIds[$i])" -or
            !$catalogue.ContainsKey($member.noun) -or $fitting.name -cne $catalogue[$member.noun] -or !$fitting.spco) {
            throw "Unexpected UAC1 selection for member $i"
        }
        $attrs = [ordered]@{
            NAME=$member.name; POSI='true'; ORIL='true'
            SPRE="=$($fitting.spco)"
            ARRI=[string]$member.arrive; LEAV=[string]$member.leave
            POS=($member.pos -join ' '); ORI=($member.ori -join ' ')
        }
        # Mating flange and gasket faces are coincident. Only a real outgoing tube gets LSTU.
        $expected = if ($id -in 'E1','F2','V1','F4') { '0,1' } else { '0' }
        if (($group.entries.k -join ',') -ne $expected) { throw "Unexpected outgoing tube at $id" }
        if ($group.entries.k -contains 1) { $attrs.LSTU = $branch.HSTU }
        if ($Shape -eq 'Elbow') { $id = 'e' }
        $ops.ops += [ordered]@{
            op='insert'; owner='@b'; id=$id; noun=$member.noun; attrs=$attrs
        }
    }
}
$ops | ConvertTo-Json -Depth 10 | Set-Content "$Root/pipe.ops.json" -Encoding utf8NoBOM
$apply += @('--ops',"$Root/pipe.ops.json")
foreach ($phase in 'preview','commit') {
    $preview = $phase -eq 'preview'
    $extra = @()
    if ($preview) { $extra += '--dry-run' }
    $file = "$Root/$prefix$phase.json"
    & $writer @apply --report $file @extra
    if ($LASTEXITCODE) { throw "Inspect $file before any further write" }
    $result = Get-Content $file -Raw | ConvertFrom-Json
    if ($result.error -or $result.dry_run -isnot [bool] -or $result.dry_run -ne $preview -or [IO.Path]::GetFullPath($result.primary_path) -ne $target -or
        $result.primary_dbno -ne 8000 -or $result.spatial_policy -ne 'require' -or $result.spatial.skipped.Count -or
        $result.spatial.unreachable.Count -or $result.ops.Count -ne $ops.ops.Count -or
        $result.branch_entries.Count -ne ($ops.ops.Count - 1)) { throw "Unexpected project result in $file" }
    for ($i = 0; $i -lt $ops.ops.Count; $i++) {
        $spec = $ops.ops[$i]
        $op = $result.ops[$i]
        $owner = if ($i -eq 0) { $spec.owner } elseif ($i -eq 1) { $result.ops[0].refno } else { $result.ops[1].refno }
        if ($op.op -ne 'insert' -or $op.index -ne $i -or $op.id -cne $spec.id -or $op.noun -cne $spec.noun -or
            $op.owner -ne $owner -or !$op.refno -or ($i -eq 0 -and $op.at -cne 'first')) { throw "Wrong hierarchy in $file" }
        if ($i -eq 0) { continue }
        $group = $result.branch_entries[$i - 1]
        $expected = if ($i -eq 1) { '1' } elseif ($spec.attrs.LSTU) { '0,1' } else { '0' }
        if ($group.refno -ne $op.refno -or ($group.entries.k -join ',') -ne $expected -or
            @($group.entries | Where-Object action -ne 'register').Count) { throw "Wrong spatial entries in $file" }
    }
    if ($preview) {
        if ((Get-FileHash $target).Hash -ne $hash) { throw 'Preview changed bytes' }
    } elseif ($result.commit.base_sesno -ne $base -or $result.commit.written.sesno -ne ($base + 1) -or
        (Get-ProjectLatestSession $descriptor $target) -ne ($base + 1)) { throw 'Expected one new design session' }
}
if ($Shape -eq 'Nozzle') {
    if ((Get-FileHash -LiteralPath $peer).Hash -ne $peerHash) { throw 'PIPE write changed the peer database' }
    $result = Write-DemoConnectedBranch $Root $Bin $schema $result.ops[0].refno $result.commit.written.sesno
    if ((Get-FileHash $inputPeer).Hash -ne $peerHash) { throw 'Source peer changed' }
}
$refs = Get-DemoElements $Shape $result
Export-DemoDescriptors $refs $Root $descriptor $schema
if ((Get-FileHash $inputDb).Hash -ne $hash) { throw 'Source changed' }
@(
 $ops.ops[0].attrs.NAME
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
