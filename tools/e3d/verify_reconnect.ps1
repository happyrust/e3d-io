# One SAVEWORK in E3D and one transaction per DB on the writer side.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Equipment,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [string]$Preflight,
    [string]$PreflightProject,
    [ValidateSet('head','tail','head-offset','tail-offset')][string]$End='tail',
    [switch]$CompressCatalogues,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$Equipment=(Resolve-Path -LiteralPath $Equipment).Path
$Root=[IO.Path]::GetFullPath($Root)
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $Equipment
Assert-NoReparse $Root
if((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Equipment $Root) -or
   (Test-PathOverlap "$PSScriptRoot/../.." $Root) -or $Root -notmatch '^[D-Z]:\\[a-zA-Z0-9 _\\.-]+$'){
    throw 'Expected a fresh isolated directory on a non-system volume'
}
$desc="$Bin\e3d-descriptor.exe"
$exe="$Bin\e3d-write.exe"
foreach($f in $desc,$exe,$Runner){if(!(Test-Path -LiteralPath $f -PathType Leaf)){throw "Missing $f"}}
Assert-ProjectWriteRuntime $InstallDir
$checkedRuntime = $null
if ($Preflight -or $PreflightProject) {
    $checkedRuntime = New-DemoRuntimeCheck $Preflight $PreflightProject $InstallDir $Runner $Bin
}
Wait-ProjectDesignIdle $WaitForIdleSeconds
$io="$Root\writer"
$native="$Root\native"
$databases=[ordered]@{design='AvevaMarineSample\ams000\ams8000_0001';peer='AvevaMarineSample\ams000\ams7997_0001'}
$source=[ordered]@{native="$Equipment\writer";writer="$Equipment\native"}
function Get-ReconnectHashes([string]$Folder){
    foreach($path in $databases.Values){
        $file=Join-Path $Folder $path
        Assert-NoReparse $file
        (Get-FileHash -LiteralPath $file).Hash
    }
}
function Get-ReconnectSources($Roots){
    $hashes=@{}
    foreach($side in $source.Keys){
        $pair=@(Get-ReconnectHashes $Roots[$side])
        $hashes["$side-design"]=$pair[0]
        $hashes["$side-peer"]=$pair[1]
    }
    $hashes
}
function Save-NozzleMaps([string]$Folder,[string]$When){
    $peer=Join-Path $Folder $databases.peer
    $nozzles=@(57710,57801,[int]($newRef.Split('/')[1]))
    foreach($id in $nozzles){
        & $desc spamap --db $peer --refno "24381/$id" > "$Folder\$When-$id.json"
        if($LASTEXITCODE){throw 'Failed to read nozzle map'}
    }
}
$isHead=$End -like 'head*'
$stem=if($isHead){'reconnect_head'}else{'reconnect_equipment'}
$changeMacro=if($isHead){'equipment_reconnect_head.mac'}else{'equipment_reconnect.mac'}
$oldRef=if($isHead){'=24381/57710'}else{'=24381/57801'}
if($End -like '*-offset'){
    $stem+='_offset'
    $changeMacro=$changeMacro.Replace('.mac','_offset.mac')
}
$spec=Get-Content "$PSScriptRoot\$stem.json" -Raw|ConvertFrom-Json
if(('='+$spec.expected_old) -ne $oldRef -or $spec.end -ne $End.Split('-')[0]){throw 'Wrong reconnect fixture'}
$newRef='='+$spec.new
$original=Get-ReconnectSources $source
$creation=Get-Content "$Equipment\writer\commit.json" -Raw|ConvertFrom-Json
if($creation.branch -ne '24384/26732' -or $creation.tail_connection.target -ne '24381/57801' -or
   $creation.head_connection.target -ne '24381/57710'){throw 'Expected the verified equipment fixture'}
& python -B "$PSScriptRoot/compare_equipment.py" $Equipment |Out-Null
if($LASTEXITCODE){throw 'Check the source equipment evidence'}
$needed=@{}
foreach($folder in $source.Values){
    $project="$folder\AvevaMarineSample"
    Assert-NoReparse $project
    if(Get-ChildItem -LiteralPath $project -Recurse -Force -Attributes ReparsePoint|Select-Object -First 1){
        throw 'Unexpected link in the equipment source'
    }
    $needed[$folder]=(Get-ChildItem -LiteralPath $project -File -Force -Recurse|Measure-Object Length -Sum).Sum
}
$volume=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($Root))
if($CompressCatalogues -and $volume.DriveFormat -ne 'NTFS'){throw 'Catalogue compression requires NTFS'}
$null=New-Item -ItemType Directory -Path $Root
Save-DemoPreflightHashes $checkedRuntime $Root
$original|ConvertTo-Json|Set-Content "$Root\source.json" -Encoding utf8NoBOM
function Copy-ReconnectProject([string]$From,[string]$To,[long]$Bytes){
    Assert-NoReparse $From
    Assert-NoReparse $To
    $files=@()
    if($CompressCatalogues){
        foreach($item in $creation.catalogues_mounted){
            $leaf=Split-Path $item -Leaf
            if($leaf -notmatch '^ams[0-9]+_0001$' -or $leaf -in 'ams7997_0001','ams8000_0001' -or $leaf -in $files){
                throw 'Unexpected catalogue'
            }
            $file="$From\ams000\$leaf"
            Assert-NoReparse $file
            $Bytes-=(Get-Item -LiteralPath $file).Length
            $files+=$leaf
        }
    }
    if($volume.AvailableFreeSpace -lt ($Bytes+240MB)){throw "Insufficient copy space for $To"}
    $null=New-Item -ItemType Directory -Path $To
    $exclude=@()
    if($files.Count){$exclude=@('/XF')+@($files|ForEach-Object {"$From\ams000\$_"})}
    robocopy.exe $From $To /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP @exclude |Out-Null
    if($LASTEXITCODE -ge 8){throw 'AMS copy failed'}
    foreach($leaf in $files){
        $inPath="$From\ams000\$leaf"
        $outPath="$To\ams000\$leaf"
        Assert-NoReparse $outPath
        if(Test-Path -LiteralPath $outPath){throw "Unexpected duplicate $leaf"}
        $output=[IO.File]::Open($outPath,'CreateNew','Write','None')
        $output.Dispose()
        & compact.exe /C /Q $outPath|Out-Null
        if($LASTEXITCODE -or !((Get-Item -LiteralPath $outPath).Attributes -band [IO.FileAttributes]::Compressed)){
            throw "Cannot enable NTFS compression for $leaf"
        }
        $inputStream=[IO.File]::OpenRead($inPath)
        try{
            $output=[IO.File]::Open($outPath,'Open','Write','None')
            try{
                $buffer=[byte[]]::new(1MB)
                while(($count=$inputStream.Read($buffer,0,$buffer.Length)) -gt 0){
                    if($volume.AvailableFreeSpace -lt 200MB){throw "Insufficient space for $leaf"}
                    $output.Write($buffer,0,$count)
                }
                $output.Flush($true)
            }finally{$output.Dispose()}
        }finally{$inputStream.Dispose()}
        if((Get-FileHash $outPath).Hash -ne (Get-FileHash $inPath).Hash){throw "Catalogue mismatch $leaf"}
    }
}
foreach($side in $source.Keys){
    $from="$($source[$side])\AvevaMarineSample"
    $to="$Root\$side\AvevaMarineSample"
    Copy-ReconnectProject $from $to $needed[$source[$side]]
    Assert-ProjectParityLiveEvars $to "$Root\$side" AMS
}
$checks=@{copied=Get-ReconnectSources @{native=$native;writer=$io}}
foreach($k in $original.Keys){if($original[$k] -ne $checks.copied[$k]){throw "Bad copy of $k"}}
foreach($side in $native,$io){
    if((Get-ProjectLatestSession $desc "$side\$($databases.design)") -ne 1215 -or
       (Get-ProjectLatestSession $desc "$side\$($databases.peer)") -ne 524){throw 'Unexpected baseline'}
    Save-NozzleMaps $side before
}
$params=@('project-apply','--root',$io,'--schema',$schema,'--project','AMS','--mdb','/ALL',
    '--target','/IO-EQUIP-065/B1','--ops',"$PSScriptRoot\$stem.json")
& $exe @params --dry-run --report "$Root\preview.json"
if($LASTEXITCODE){throw 'Preview failed'}
$checks.after_preview=@(Get-ReconnectHashes $io)
if(($checks.after_preview -join ',') -ne "$($original['writer-design']),$($original['writer-peer'])"){
    throw 'Preview modified the fixture'
}
& $exe @params --report "$Root\commit.json"
if($LASTEXITCODE){throw 'Inspect both DBs before any further write'}
$checks.after_commit=@(Get-ReconnectHashes $io)
if((Get-ProjectLatestSession $desc "$io\$($databases.design)") -ne 1216 -or
   (Get-ProjectLatestSession $desc "$io\$($databases.peer)") -ne 525){throw 'Inspect committed sessions'}
& $desc verify-recovery --root $io --schema $schema --report "$Root\commit.json" > "$Root\recovery.json"
if($LASTEXITCODE){throw 'Reconnect read-back failed'}
& $exe @params --report "$Root\refused.json" *> "$Root\repeat.log"
$rc=$LASTEXITCODE
$repeat=@(Get-ReconnectHashes $io)
if(!$rc -or (Get-Content "$Root\refused.json" -Raw) -notmatch 'stale, unchanged or shared endpoint' -or
   ($checks.after_commit -join ',') -ne ($repeat -join ',')){throw 'Replay protection failed'}
@{before=$checks.after_commit;after=$repeat;exit_code=$rc}|ConvertTo-Json|Set-Content "$Root\repeat.json" -Encoding utf8NoBOM
Invoke-DemoPipeMacro $native change RECONNECT-DONE (Get-Content "$PSScriptRoot\$changeMacro" -Raw) -CheckedRuntime $checkedRuntime
$export=Get-Content "$PSScriptRoot\equipment_export.mac" -Raw
$oldQuery=(('$P ELEMENT '+$oldRef),$oldRef,'Q REFNO','Q OWNER','Q ATT','$P GEOMETRY-START') -join [char]10
$oldCheck=($oldRef,'CHECK CE','$P CHECK-DONE') -join [char]10
$export=$export.Replace($oldRef,$newRef)
$export=$export.Replace('$P GEOMETRY-START',$oldQuery).Replace('$P CHECK-DONE',$oldCheck)
foreach($side in $native,$io){
    $db="$side\$($databases.design)"
    $peer="$side\$($databases.peer)"
    if((Get-ProjectLatestSession $desc $db) -ne 1216 -or (Get-ProjectLatestSession $desc $peer) -ne 525){
        throw 'Unexpected sessions after reconnect'
    }
    $before=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
    Invoke-DemoPipeMacro $side export PIPE-EXPORTED $export -CheckedRuntime $checkedRuntime
    $after=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
    @{before=$before;after=$after}|ConvertTo-Json -Depth 5|Set-Content "$side\states.json" -Encoding utf8NoBOM
    for($i=0;$i -lt 2;$i++){
        if($before[$i].sha256_except_expng -ne $after[$i].sha256_except_expng -or
           $before[$i].expng -gt $after[$i].expng){throw 'Unexpected export mutation'}
    }
    Save-NozzleMaps $side after
    $cat=@()
    foreach($f in $creation.catalogues_mounted){$cat+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $f -Leaf)))}
    & $desc spamap-check --input $db --schema $schema --refno $creation.branch --rules confirmed @cat > "$side\spatial.json"
    if($LASTEXITCODE){throw 'SPAMAP read failed'}
    Assert-ProjectSpamap (Get-Content "$side\spatial.json" -Raw|ConvertFrom-Json) $db $creation.branch 1216 5
}
foreach($key in $databases.Keys){
    $path=$databases[$key]
    $ses=if($key -eq 'design'){1216}else{525}
    & $desc session-diff --input-a "$native\$path" --session-a $ses --input-b "$io\$path" --session-b $ses --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\$key.json"
    $rc=$LASTEXITCODE
    $diff=Get-Content "$Root\$key.json" -Raw|ConvertFrom-Json
    Assert-ProjectParityInputs $diff "$native\$path" "$io\$path" $ses
    $null=Get-ProjectParityScopes $diff $rc
}
$checks.original_after=Get-ReconnectSources $source
$checks|ConvertTo-Json -Depth 5|Set-Content "$Root\integrity.json" -Encoding utf8NoBOM
$result=& python -B "$PSScriptRoot/compare_reconnect.py" $Root --end $End
if($LASTEXITCODE){throw 'Reconnect comparison failed'}
$result|Set-Content "$Root\comparison.json" -Encoding utf8NoBOM
$result
