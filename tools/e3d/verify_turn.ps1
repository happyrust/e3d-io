# Create the two routes independently. The native control never consumes a writer report.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [string]$Preflight,
    [string]$PreflightProject,
    [ValidateSet('head','tail')][string]$End='head',
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$Root=[IO.Path]::GetFullPath($Root)
$Project=(Resolve-Path -LiteralPath $Project).Path
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
$desc="$Bin\e3d-descriptor.exe"
$exe="$Bin\e3d-write.exe"
foreach($p in $Project,$Root,$Bin,$Runner,$InstallDir){Assert-NoReparse $p}
if((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Project $Root) -or
    (Test-PathOverlap "$PSScriptRoot/../.." $Root) -or $Root -notmatch '^[D-Z]:\\[a-zA-Z0-9 _\\.-]+$' -or
    (Get-PSDrive -Name $Root[0]).DisplayRoot -or ((subst.exe) -match ('^'+$Root.Substring(0,2)))){
    throw 'Choose a new independent directory on a local non-system drive'
}
foreach($p in $exe,$desc){
    if(!(Test-Path -LiteralPath $p -PathType Leaf) -or (Get-Item -LiteralPath $p).Attributes -band [IO.FileAttributes]::ReparsePoint){throw "Missing executable $p"}
}
$disk=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($Root))
if($disk.DriveType -ne 'Fixed' -or (Get-ChildItem -LiteralPath $Project -Force -Recurse -Attributes ReparsePoint|Select-Object -First 1)){throw 'Unsafe project location'}
Assert-ProjectWriteRuntime $InstallDir
$checkedRuntime = $null
if ($Preflight -or $PreflightProject) {
    $checkedRuntime = New-DemoRuntimeCheck $Preflight $PreflightProject $InstallDir $Runner $Bin
}
Wait-ProjectDesignIdle $WaitForIdleSeconds
$databases=[ordered]@{design='AvevaMarineSample\ams000\ams8000_0001';peer='AvevaMarineSample\ams000\ams7997_0001'}
function Get-TurnHashes([string]$dir){
    foreach($key in $databases.Keys){
        $path=Join-Path $dir $databases[$key]
        Assert-NoReparse $path
        (Get-FileHash -LiteralPath $path).Hash
    }
}
function Assert-EqualHashes($a,$b){
    if(($a -join ',') -ne ($b -join ',')){throw 'Unexpected change to one of the two databases'}
}
function Assert-TurnSessions([string]$folder,[int]$number){
    if((Get-ProjectLatestSession $desc "$folder\$($databases.design)") -ne (1214+$number) -or
       (Get-ProjectLatestSession $desc "$folder\$($databases.peer)") -ne (523+$number)){
        throw "Unexpected sessions $folder step $number"
    }
}
$source=Split-Path -Parent $Project
Assert-ProjectParityLiveEvars $Project $source AMS
$original=@(Get-TurnHashes $source)
$size=(Get-ChildItem -LiteralPath $Project -Recurse -File -Force|Measure-Object Length -Sum).Sum
$native="$Root\native"
$io="$Root\writer"
foreach($side in $native,$io){
    if($disk.AvailableFreeSpace -lt ($size+400MB)){throw "Insufficient space in $Root"}
    $dest="$side\AvevaMarineSample"
    $null=New-Item -ItemType Directory -Path $dest
    if($disk.DriveFormat -eq 'NTFS'){
        & compact.exe /C /Q $dest |Out-Null
        if($LASTEXITCODE){throw 'Compression failed'}
    }
    robocopy.exe $Project $dest /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP|Out-Null
    if($LASTEXITCODE -ge 8){throw 'Project copy failed'}
    Assert-ProjectParityLiveEvars $dest $side AMS
    Assert-EqualHashes $original @(Get-TurnHashes $side)
    Assert-TurnSessions $side 0
}
Save-DemoPreflightHashes $checkedRuntime $Root
& python.exe -B "$PSScriptRoot/compare_turn.py" $Root --end $End --prepare
if($LASTEXITCODE){throw 'Failed to prepare inputs'}
$catalogues=@()
$number=0
foreach($step in 'create','turn','return'){
    $number++
    $folder="$Root\$step"
    $target=if($step -eq 'create'){'/1RX03-MSUP'}else{'/IO-EQUIP-065/B1'}
    $params=@('project-apply','--project','AMS','--mdb','/ALL','--schema',$schema,'--target',$target,
              '--root',$io,'--ops',"$folder\ops.json")
    $before=@(Get-TurnHashes $io)
    & $exe @params --dry-run --report "$folder\preview.json"
    if($LASTEXITCODE){throw "Preview failed at $step"}
    $preview=@(Get-TurnHashes $io)
    Assert-EqualHashes $before $preview
    & $exe @params --report "$folder\commit.json"
    if($LASTEXITCODE){throw "Inspect both databases at $step before further writes"}
    $written=@(Get-TurnHashes $io)
    Assert-TurnSessions $io $number
    & $desc verify-recovery --root $io --schema $schema --report "$folder\commit.json" > "$folder\recovery.json"
    if($LASTEXITCODE){throw "Recovery failed at $step"}
    $after=@(Get-TurnHashes $io)
    Assert-EqualHashes $written $after
    if($step -ne 'create'){
        & $exe @params --report "$folder\refused.json" *> "$folder\refused.log"
        if($LASTEXITCODE -ne 1 -or (Get-Content "$folder\refused.json" -Raw) -notmatch 'stale, unchanged or shared endpoint'){throw 'Expected stale rejection'}
        Assert-EqualHashes $written @(Get-TurnHashes $io)
    }
    @{before=$before;preview=$preview;written=$written;after=@(Get-TurnHashes $io)}|ConvertTo-Json|Set-Content "$folder\hashes.json" -Encoding utf8NoBOM
    Invoke-DemoPipeMacro $native "$step-change" TURN-DONE (Get-Content "$folder\change.mac" -Raw) -CheckedRuntime $checkedRuntime
    Assert-TurnSessions $native $number
    $catalogues=(Get-Content "$folder\commit.json" -Raw|ConvertFrom-Json).catalogues_mounted
    foreach($side in $native,$io){
        $db="$side\$($databases.design)"
        $peer="$side\$($databases.peer)"
        $start=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
        Invoke-DemoPipeMacro $side $step PIPE-EXPORTED (Get-Content "$folder\export.mac" -Raw) -CheckedRuntime $checkedRuntime
        $endState=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
        for($i=0;$i -lt 2;$i++){
            if($start[$i].sha256_except_expng -ne $endState[$i].sha256_except_expng -or $start[$i].expng -gt $endState[$i].expng){throw 'Reopen mutated project'}
        }
        @{before=$start;after=$endState}|ConvertTo-Json -Depth 5|Set-Content "$side\$step\states.json" -Encoding utf8NoBOM
        $cat=@()
        foreach($f in $catalogues){$cat+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $f -Leaf)))}
        & $desc spamap-check --input $db --schema $schema --refno 24384/26732 --rules confirmed @cat > "$side\$step\spatial.json"
        if($LASTEXITCODE){throw 'SPAMAP failed'}
        Assert-ProjectSpamap (Get-Content "$side\$step\spatial.json" -Raw|ConvertFrom-Json) $db '24384/26732' (1214+$number) 5
        foreach($id in 57710,57717,57801){
            & $desc spamap --db $peer --refno "24381/$id" > "$side\$step\$id.json"
            if($LASTEXITCODE){throw 'Missing nozzle'}
        }
    }
    foreach($key in $databases.Keys){
        $path=$databases[$key]
        $ses=if($key -eq 'design'){1214+$number}else{523+$number}
        & $desc session-diff --input-a "$native\$path" --session-a $ses --input-b "$io\$path" --session-b $ses --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$folder\$key.json"
        $rc=$LASTEXITCODE
        $diff=Get-Content "$folder\$key.json" -Raw|ConvertFrom-Json
        Assert-ProjectParityInputs $diff "$native\$path" "$io\$path" $ses
        $null=Get-ProjectParityScopes $diff $rc
    }
    Assert-EqualHashes $original @(Get-TurnHashes $source)
}
& python.exe -B "$PSScriptRoot/compare_turn.py" $Root --end $End > "$Root\comparison.json"
if($LASTEXITCODE){throw 'Inspect the saved evidence, do not repeat the write'}
Get-Content "$Root\comparison.json"
