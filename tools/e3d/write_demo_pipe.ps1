[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [ValidateSet('Straight','Elbow')][string]$Shape = 'Straight'
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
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
$elbow = $Shape -eq 'Elbow'
$ops = Get-Content "$PSScriptRoot/demo_pipe.ops.json" -Raw | ConvertFrom-Json
if ($elbow) {
    # create_branch resolves catalogue questions against an existing PIPE. Only preview it.
    # The actual write inserts all three records under the new PIPE in one session.
    $query = Get-Content "$PSScriptRoot/demo_elbow.json" -Raw | ConvertFrom-Json
    & $writer @apply --target 24384/2516 --ops "$PSScriptRoot/demo_elbow.json" --dry-run --report "$Root/selection.json"
    if ($LASTEXITCODE -or (Get-FileHash $target).Hash -ne $hash) { throw 'Catalogue selection failed' }
    $choice = Get-Content "$Root/selection.json" -Raw | ConvertFrom-Json
    $tube = $choice.selected_hstu
    if ($choice.dry_run -ne $true -or $choice.error -or $choice.commit -or $choice.selected_members.Count -ne 1 -or
        $choice.primary_path -ne $target -or $choice.pspe -notmatch '^\d+/\d+$') { throw 'Invalid selection preview' }
    $fitting = $choice.selected_members[0].selected
    if ($choice.selected_members[0].index -ne 0 -or
        $tube.name -cne '/UAC1/CPP00124:P,65' -or $fitting.name -cne '/UAC1/CPE00508:EL,65,65' -or
        !$tube.spco -or !$fitting.spco) { throw 'Unexpected UAC1 selection' }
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
    $member = $query.members[0]
    $ops.ops += [ordered]@{
        op='insert'; owner='@b'; id='e'; noun='ELBO'
        attrs=[ordered]@{
            NAME=$member.name; POSI='true'; ORIL='true'
            SPRE="=$($fitting.spco)"; LSTU=$branch.HSTU
            ARRI=[string]$member.arrive; LEAV=[string]$member.leave
            POS=($member.pos -join ' '); ORI=($member.ori -join ' ')
        }
    }
}
$ops | ConvertTo-Json -Depth 10 | Set-Content "$Root/pipe.ops.json" -Encoding utf8NoBOM
$apply += @('--ops',"$Root/pipe.ops.json")
foreach ($phase in 'preview','commit') {
    $preview = $phase -eq 'preview'
    $extra = @()
    if ($preview) { $extra += '--dry-run' }
    $file = "$Root/$phase.json"
    & $writer @apply --report $file @extra
    if ($LASTEXITCODE) { throw "Inspect $file before any further write" }
    $result = Get-Content $file -Raw | ConvertFrom-Json
    if ($result.error -or $result.dry_run -isnot [bool] -or $result.dry_run -ne $preview -or [IO.Path]::GetFullPath($result.primary_path) -ne $target -or
        $result.primary_dbno -ne 8000 -or $result.spatial_policy -ne 'require' -or $result.spatial.skipped.Count -or
        $result.spatial.unreachable.Count -or $result.ops.Count -ne $ops.ops.Count -or
        $result.branch_entries.Count -ne ($ops.ops.Count - 1)) { throw "Unexpected project result in $file" }
    $owner = $ops.ops[0].owner
    for ($i = 0; $i -lt $ops.ops.Count; $i++) {
        $op = $result.ops[$i]
        if ($op.op -ne 'insert' -or $op.noun -cne $ops.ops[$i].noun -or $op.owner -ne $owner -or !$op.refno) { throw "Wrong hierarchy in $file" }
        $owner = $op.refno
        if ($i -eq 0) { continue }
        $group = $result.branch_entries[$i - 1]
        $expected = if ($op.noun -eq 'BRAN') { '1' } else { '0,1' }
        if ($group.refno -ne $op.refno -or ($group.entries.k -join ',') -ne $expected -or
            @($group.entries | Where-Object action -ne 'register').Count) { throw "Wrong spatial entries in $file" }
    }
    if ($preview) {
        if ((Get-FileHash $target).Hash -ne $hash) { throw 'Preview changed bytes' }
    } elseif ($result.commit.base_sesno -ne $base -or $result.commit.written.sesno -ne ($base + 1) -or
        (Get-ProjectLatestSession $descriptor $target) -ne ($base + 1)) { throw 'Expected one new design session' }
}
foreach ($item in $result.ops) {
    & $descriptor extract --db $target --schema $schema --refno $item.refno > "$Root/$($item.noun).json"
    if ($LASTEXITCODE) { throw "Cannot extract $($item.noun)" }
}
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
