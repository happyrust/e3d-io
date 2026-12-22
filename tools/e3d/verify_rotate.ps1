# Independent native and CLI rotation from the two verified offset pairs.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OffsetRoot,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [string]$Preflight,
    [string]$PreflightProject,
    [switch]$CompressCopies,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$OffsetRoot=(Resolve-Path -LiteralPath $OffsetRoot).Path
$Root=[IO.Path]::GetFullPath($Root)
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $OffsetRoot
Assert-NoReparse $Root
if((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $OffsetRoot $Root) -or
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
$source=[ordered]@{native="$OffsetRoot\tail-offset\writer";writer="$OffsetRoot\tail-offset\native"}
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
    $nozzles=@(57710,57717,57802)
    foreach($id in $nozzles){
        & $desc spamap --db $peer --refno "24381/$id" > "$Folder\$When-$id.json"
        if($LASTEXITCODE){throw 'Failed to read nozzle map'}
    }
}
$volume=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($Root))
if($volume.DriveType -ne 'Fixed' -or (Get-PSDrive -Name $Root[0]).DisplayRoot -or
   ((subst.exe) -match ('^'+$Root.Substring(0,2)))){throw 'Expected a local fixed drive'}
if($CompressCopies -and $volume.DriveFormat -ne 'NTFS'){throw 'Copy compression requires NTFS'}
$needed=@{}
foreach($case in 'head-offset','tail-offset'){
    & python -B "$PSScriptRoot/compare_reconnect.py" "$OffsetRoot\$case" --end $case |Out-Null
    if($LASTEXITCODE){throw "Invalid source evidence for $case"}
}
$copies=@{native=$source.native;writer=$source.writer;short="$OffsetRoot\head-offset\native"}
foreach($s in $copies.Values){
    $folder="$s\AvevaMarineSample"
    Assert-NoReparse $folder
    if(Get-ChildItem -LiteralPath $folder -Recurse -Force -Attributes ReparsePoint|Select-Object -First 1){throw 'Unexpected source link'}
    $needed[$s]=(Get-ChildItem -LiteralPath $folder -File -Recurse -Force|Measure-Object Length -Sum).Sum
}
if(!$CompressCopies -and $volume.AvailableFreeSpace -lt (($needed.Values|Measure-Object -Sum).Sum + 300MB)){
    throw 'Need space for three AMS copies'
}
$original=Get-ReconnectSources $source
$null=New-Item -Type Directory -Path $Root
$original|ConvertTo-Json|Set-Content "$Root\source.json" -Encoding utf8NoBOM
foreach($name in $copies.Keys){
    $from=$copies[$name]
    if($volume.AvailableFreeSpace -lt ($needed[$from]+300MB)){throw "Insufficient space for $name"}
    $dest="$Root\$name\AvevaMarineSample"
    $null=New-Item -Type Directory -Path $dest
    if($CompressCopies){
        & compact.exe /C /Q $dest |Out-Null
        if($LASTEXITCODE -or !((Get-Item -LiteralPath $dest).Attributes -band [IO.FileAttributes]::Compressed)){
            throw 'Could not enable compression on the new copy'
        }
    }
    robocopy.exe "$from\AvevaMarineSample" $dest /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP|Out-Null
    if($LASTEXITCODE -ge 8){throw 'Copy failed'}
    Assert-ProjectParityLiveEvars $dest "$Root\$name" AMS
    if((@(Get-ReconnectHashes "$Root\$name") -join ',') -ne (@(Get-ReconnectHashes $from) -join ',')){throw 'Copy mismatch'}
    if((Get-ProjectLatestSession $desc "$Root\$name\$($databases.design)") -ne 1216 -or
       (Get-ProjectLatestSession $desc "$Root\$name\$($databases.peer)") -ne 525){throw 'Unexpected base'}
}
$checks=@{copied=Get-ReconnectSources @{native=$native;writer=$io}}
$baseline=@(Get-ReconnectHashes $copies.short)
$common=@('project-apply','--project','AMS','--mdb','/ALL','--schema',$schema,'--target','/IO-EQUIP-065/B1')
$short="$Root\short"
$bad=Get-Content "$PSScriptRoot/reconnect_rotate.json" -Raw|ConvertFrom-Json
$bad.expected_old='24381/57801'
$bad|ConvertTo-Json|Set-Content "$Root\short-input.json" -Encoding utf8NoBOM
$before=@(Get-ReconnectHashes $short)
& $exe @common --root $short --ops "$Root\short-input.json" --report "$Root\short.json" *> "$Root\short.log"
$rc=$LASTEXITCODE
$after=@(Get-ReconnectHashes $short)
if(($baseline -join ',') -ne ($before -join ',')){throw 'Short-tube source changed'}
if($rc -ne 1 -or ($before -join ',') -ne ($after -join ',') -or (Get-Content "$Root\short.json" -Raw) -notmatch 'minimum'){
    throw 'Short run was not rejected cleanly'
}
$shortProof=@{before=$before;after=$after;exit_code=$rc;source=$baseline}
$macro=Get-Content "$PSScriptRoot/rotate_create.mac" -Raw
$export=Get-Content "$PSScriptRoot/rotate_export.mac" -Raw
Invoke-DemoPipeMacro $short change ROTATED ($macro.Replace('57802','57801')) -CheckedRuntime $checkedRuntime
Invoke-DemoPipeMacro $short export PIPE-EXPORTED ($export.Replace('57802','57801').Replace('57710','57711')) -CheckedRuntime $checkedRuntime
Copy-Item "$short\export\check.log" "$Root\short-check.log"
foreach($dir in $native,$io){Save-NozzleMaps $dir before}
$params=$common+@('--root',$io,'--ops',"$PSScriptRoot\reconnect_rotate.json")
& $exe @params --dry-run --report "$Root\preview.json"
if($LASTEXITCODE){throw 'Preview failed'}
$checks.after_preview=@(Get-ReconnectHashes $io)
if(($checks.after_preview -join ',') -ne "$($original['writer-design']),$($original['writer-peer'])"){
    throw 'Preview modified the fixture'
}
& $exe @params --report "$Root\commit.json"
if($LASTEXITCODE){throw 'Inspect both DBs before any further write'}
$checks.after_commit=@(Get-ReconnectHashes $io)
if((Get-ProjectLatestSession $desc "$io\$($databases.design)") -ne 1217 -or
   (Get-ProjectLatestSession $desc "$io\$($databases.peer)") -ne 526){throw 'Inspect committed sessions'}
& $desc verify-recovery --root $io --schema $schema --report "$Root\commit.json" > "$Root\recovery.json"
if($LASTEXITCODE){throw 'Reconnect read-back failed'}
$publication=Get-Content -LiteralPath "$Root\commit.json" -Raw | ConvertFrom-Json
if (!$publication.journal) { throw 'Missing rotation journal' }
& $desc verify-recovery --root $io --schema $schema --journal $publication.journal > "$Root\journal-before-open.json"
if ($LASTEXITCODE) { throw 'Rotation journal failed verification' }
$proof=Get-Content -LiteralPath "$Root\journal-before-open.json" -Raw | ConvertFrom-Json
if ($proof.status -cne 'verified' -or $proof.journal_format -cne 'project/3' -or $proof.replay_allowed -ne $false) {
    throw 'Unexpected rotation journal verdict'
}
& $exe @params --report "$Root\refused.json" *> "$Root\repeat.log"
$rc=$LASTEXITCODE
$repeat=@(Get-ReconnectHashes $io)
if(!$rc -or (Get-Content "$Root\refused.json" -Raw) -notmatch 'stale, unchanged or shared endpoint' -or
   ($checks.after_commit -join ',') -ne ($repeat -join ',')){throw 'Replay protection failed'}
@{before=$checks.after_commit;after=$repeat;exit_code=$rc}|ConvertTo-Json|Set-Content "$Root\repeat.json" -Encoding utf8NoBOM
Invoke-DemoPipeMacro $native change ROTATED $macro -CheckedRuntime $checkedRuntime
$creation=Get-Content "$Root\commit.json" -Raw|ConvertFrom-Json
foreach($side in $native,$io){
    $db="$side\$($databases.design)"
    $peer="$side\$($databases.peer)"
    if((Get-ProjectLatestSession $desc $db) -ne 1217 -or (Get-ProjectLatestSession $desc $peer) -ne 526){
        throw 'Unexpected sessions after reconnect'
    }
    $before=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
    Invoke-DemoPipeMacro $side verified-export PIPE-EXPORTED $export -CheckedRuntime $checkedRuntime
    $after=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
    @{before=$before;after=$after}|ConvertTo-Json -Depth 5|Set-Content "$side\verified-export\states.json" -Encoding utf8NoBOM
    for($i=0;$i -lt 2;$i++){
        if($before[$i].sha256_except_expng -ne $after[$i].sha256_except_expng -or
           $before[$i].expng -gt $after[$i].expng){throw 'Unexpected export mutation'}
    }
    Save-NozzleMaps $side after
    $cat=@()
    foreach($f in $creation.catalogues_mounted){$cat+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $f -Leaf)))}
    & $desc spamap-check --input $db --schema $schema --refno $creation.branch --rules confirmed @cat > "$side\spatial.json"
    if($LASTEXITCODE){throw 'SPAMAP read failed'}
    Assert-ProjectSpamap (Get-Content "$side\spatial.json" -Raw|ConvertFrom-Json) $db $creation.branch 1217 5
}
foreach($key in $databases.Keys){
    $path=$databases[$key]
    $ses=if($key -eq 'design'){1217}else{526}
    & $desc session-diff --input-a "$native\$path" --session-a $ses --input-b "$io\$path" --session-b $ses --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\$key.json"
    $rc=$LASTEXITCODE
    $diff=Get-Content "$Root\$key.json" -Raw|ConvertFrom-Json
    Assert-ProjectParityInputs $diff "$native\$path" "$io\$path" $ses
    $null=Get-ProjectParityScopes $diff $rc
}
$checks.original_after=Get-ReconnectSources $source
$shortProof.original_after=@(Get-ReconnectHashes $copies.short)
$shortProof|ConvertTo-Json|Set-Content "$Root\short-state.json" -Encoding utf8NoBOM
$checks|ConvertTo-Json -Depth 5|Set-Content "$Root\integrity.json" -Encoding utf8NoBOM
$result=& python -B "$PSScriptRoot/compare_rotate.py" $Root
if($LASTEXITCODE){throw 'Reconnect comparison failed'}
$result|Set-Content "$Root\comparison.json" -Encoding utf8NoBOM
$result
