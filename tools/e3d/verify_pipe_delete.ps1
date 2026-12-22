# Delete a whole DN65 elbow route, reopen the owner, and reuse the three names.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Demos,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [string]$Preflight,
    [string]$PreflightProject,
    [switch]$CompressCatalogues,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$Demos=(Resolve-Path -LiteralPath $Demos).Path
$Root=[IO.Path]::GetFullPath($Root)
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $Demos
Assert-NoReparse $Root
if((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Demos $Root) -or
   (Test-PathOverlap "$PSScriptRoot/../.." $Root) -or $Root -notmatch '^[D-Z]:\\[a-zA-Z0-9 _\\.-]+$'){
    throw 'Expected a fresh isolated directory on a non-system volume'
}
Assert-ProjectWriteRuntime $InstallDir
$checkedRuntime = $null
if ($Preflight -or $PreflightProject) {
    $checkedRuntime = New-DemoRuntimeCheck $Preflight $PreflightProject $InstallDir $Runner $Bin
}
Wait-ProjectDesignIdle $WaitForIdleSeconds
$desc="$Bin\e3d-descriptor.exe"
$writer="$Bin\e3d-write.exe"
$io="$Root\writer"
$native="$Root\native"
$databases=@{design='AvevaMarineSample\ams000\ams8000_0001';peer='AvevaMarineSample\ams000\ams7997_0001'}
$original=Get-Content "$Demos\Elbow\writer\commit.json" -Raw|ConvertFrom-Json
if($original.pipe -ne '24384/26731' -or $original.branch -ne '24384/26732' -or
    $original.members.Count -ne 1 -or $original.members[0].noun -ne 'ELBO' -or
    $original.members[0].refno -ne '24384/26733'){throw 'Expected Elbow fixture'}
$src=@{native="$Demos\Elbow\writer";writer="$Demos\Elbow\native"}
function Get-PipeHashes([string]$Folder){
    foreach($key in 'design','peer'){
        $p=Join-Path $Folder $databases[$key]
        Assert-NoReparse $p
        (Get-FileHash $p).Hash
    }
}
$proof=@{}
$needed=@{}
foreach($side in 'native','writer'){
    $project="$($src[$side])\AvevaMarineSample"
    Assert-NoReparse $project
    if(Get-ChildItem -LiteralPath $project -Recurse -Force -Attributes ReparsePoint|Select-Object -First 1){
        throw 'Unexpected source link'
    }
    $needed[$side]=(Get-ChildItem -LiteralPath $project -Recurse -File -Force|Measure-Object Length -Sum).Sum
    $proof[$side]=@{source=@(Get-PipeHashes $src[$side])}
}
$volume=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($Root))
if($CompressCatalogues -and $volume.DriveFormat -ne 'NTFS'){throw 'Catalogue compression requires NTFS'}
foreach($side in 'native','writer'){
    if($volume.AvailableFreeSpace -lt ($needed[$side]+250MB)){throw "Insufficient space for $side"}
    $to="$Root\$side\AvevaMarineSample"
    $from="$($src[$side])\AvevaMarineSample"
    $null=New-Item -ItemType Directory -Path $to
    robocopy.exe $from $to /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP |Out-Null
    if($LASTEXITCODE -ge 8){throw 'AMS copy failed'}
    Assert-ProjectParityLiveEvars $to "$Root\$side" AMS
    if($CompressCatalogues){
        foreach($catalogue in $original.catalogues_mounted){
            $name=Split-Path $catalogue -Leaf
            if($name -notmatch '^ams[0-9]+_0001$'){throw 'Unexpected catalogue name'}
            $p="$to\ams000\$name"
            Assert-NoReparse $p
            & compact.exe /C /Q $p |Out-Null
            if($LASTEXITCODE -or (Get-FileHash $p).Hash -ne (Get-FileHash "$from\ams000\$name").Hash){
                throw "Catalogue verification failed $name"
            }
        }
    }
    $proof[$side].copied=@(Get-PipeHashes "$Root\$side")
    if(($proof[$side].copied -join ',') -ne ($proof[$side].source -join ',')){throw 'Bad source copy'}
    if((Get-ProjectLatestSession $desc "$Root\$side\$($databases.design)") -ne 1215){throw 'Unexpected session'}
}
$ops=@{ops=@(
    @{op='delete';refno='24384/26733'},
    @{op='delete';refno='24384/26732'},
    @{op='delete';refno='24384/26731'}
)}
$ops|ConvertTo-Json -Depth 5|Set-Content "$io\delete.json" -Encoding utf8NoBOM
Copy-Item "$Demos\Elbow\writer\pipe.ops.json" "$io\rebuild.json"
function Invoke-PipeChange([string]$Step,[string]$Target){
    $params=@('project-apply','--project','AMS','--mdb','/ALL','--root',$io,'--schema',$schema,'--target',$Target,'--ops',"$io\$Step.json")
    $before=@(Get-PipeHashes $io)
    & $writer @params --dry-run --report "$io\$Step-preview.json"
    if($LASTEXITCODE){throw 'Rejected preview'}
    $after=@(Get-PipeHashes $io)
    $proof.writer[$Step]=@{before=$before;after=$after}
    $proof|ConvertTo-Json -Depth 6|Set-Content "$Root\$Step-snapshot.json" -Encoding utf8NoBOM
    if(($before -join ',') -ne ($after -join ',')){throw 'Preview modified DB'}
    & $writer @params --report "$io\$Step-commit.json"
    if($LASTEXITCODE){throw 'Inspect DBs before further writes'}
}
function Compare-PipeSession([int]$Number){
    $p=$databases.design
    & $desc session-diff --input-a "$native\$p" --session-a $Number --input-b "$io\$p" --session-b $Number --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\session-$Number.json"
    $rc=$LASTEXITCODE
    $diff=Get-Content "$Root\session-$Number.json" -Raw|ConvertFrom-Json
    Assert-ProjectParityInputs $diff "$native\$p" "$io\$p" $Number
    $null=Get-ProjectParityScopes $diff $rc
}
function Test-RemovedPipe([string]$Side,[int]$Number){
    $db="$Side\$($databases.design)"
    if((Get-ProjectLatestSession $desc $db) -ne $Number){throw 'Unexpected design session'}
    foreach($n in 26731,26732,26733){
        & $desc spamap --db $db --refno "24384/$n" > "$Side\map-$Number-$n.json"
        if($LASTEXITCODE){throw 'Missing spatial report'}
        $map=Get-Content "$Side\map-$Number-$n.json" -Raw|ConvertFrom-Json
        if($map.refno -ne "24384/$n" -or $map.sesno -ne $Number -or $map.entries -isnot [array] -or $map.entries.Count){
            throw 'Stale spatial reference'
        }
    }
}
Invoke-PipeChange delete $original.pipe
$remove=@'
ALPHA LOG "@DIR@/attributes.log" OVER
/IO-L-065
Q REFNO
Q MEM
/IO-L-065/B1
Q REFNO
Q MEM
/IO-L-065/B1/E1
Q REFNO
/IO-L-065
DELETE PIPE
SAVEWORK
$P DELETE-DONE
ALPHA LOG END
FINISH
'@
Invoke-DemoPipeMacro $native delete DELETE-DONE $remove -CheckedRuntime $checkedRuntime
$zone=@'
ALPHA LOG "@DIR@/attributes.log" OVER
$P ZONE-START
/1RX03-MSUP
Q REFNO
Q NAME
Q MEM
$P ZONE-DONE
ALPHA LOG END
FINISH
'@
foreach($side in 'native','writer'){
    $dir="$Root\$side"
    $proof[$side].deleted=@(Get-PipeHashes $dir)
    Invoke-DemoPipeMacro $dir zone ZONE-DONE $zone -CheckedRuntime $checkedRuntime
    $proof[$side].reopened=@(Get-PipeHashes $dir)
    if(($proof[$side].deleted -join ',') -ne ($proof[$side].reopened -join ',')){throw 'Zone query changed DB'}
    Test-RemovedPipe $dir 1216
}
Compare-PipeSession 1216
$proof|ConvertTo-Json -Depth 6|Set-Content "$Root\deleted.json" -Encoding utf8NoBOM
Invoke-PipeChange rebuild '/1RX03-MSUP'
& $desc verify-recovery --root $io --report "$io\rebuild-commit.json" --schema $schema > "$io\rebuild-recovery.json"
if($LASTEXITCODE){throw 'Rebuilt pipe recovery failed'}
Invoke-DemoPipeMacro $native rebuild CREATE-DONE (Get-Content "$PSScriptRoot\demo_elbow_create.mac" -Raw) -CheckedRuntime $checkedRuntime
$created=Get-Content "$io\rebuild-commit.json" -Raw|ConvertFrom-Json
foreach($side in 'native','writer'){
    $dir="$Root\$side"
    $db="$dir\$($databases.design)"
    Test-RemovedPipe $dir 1217
    $proof[$side].rebuilt=@(Get-PipeHashes $dir)
    Invoke-DemoPipeMacro $dir export PIPE-EXPORTED (Get-Content "$PSScriptRoot\demo_elbow_export.mac" -Raw) -CheckedRuntime $checkedRuntime
    $proof[$side].exported=@(Get-PipeHashes $dir)
    if(($proof[$side].rebuilt -join ',') -ne ($proof[$side].exported -join ',')){throw 'Reopen changed DB'}
    $catalogues=@()
    foreach($c in $created.catalogues_mounted){$catalogues+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $c -Leaf)))}
    & $desc spamap-check --input $db --schema $schema --refno $created.branch --rules confirmed @catalogues > "$dir\spatial.json"
    if($LASTEXITCODE){throw 'Rebuilt map failed'}
    Assert-ProjectSpamap (Get-Content "$dir\spatial.json" -Raw|ConvertFrom-Json) $db $created.branch 1217 2
    $proof[$side].original_after=@(Get-PipeHashes $src[$side])
    if(($proof[$side].original_after -join ',') -ne ($proof[$side].source -join ',')){throw 'Source changed'}
}
Compare-PipeSession 1217
$proof|ConvertTo-Json -Depth 6|Set-Content "$Root\integrity.json" -Encoding utf8NoBOM
$result=& python -B "$PSScriptRoot/compare_pipe_delete.py" $Root
if($LASTEXITCODE){throw 'Deletion or recreation verification failed'}
$result|Set-Content "$Root\comparison.json" -Encoding utf8NoBOM
$result
