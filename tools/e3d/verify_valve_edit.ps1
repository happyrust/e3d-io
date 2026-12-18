# Swap the saved valve on independent copies. The IO side edits the native model and vice versa.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Demos,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
$Demos=(Resolve-Path -LiteralPath $Demos).Path
$Root=[IO.Path]::GetFullPath($Root)
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $Root
Assert-NoReparse $Demos
if((Test-Path $Root) -or (Test-PathOverlap $Demos $Root) -or (Test-PathOverlap "$PSScriptRoot/../.." $Root) -or
   $Root -notmatch '^[d-zD-Z]:\\[a-zA-Z0-9 ._\\-]+$'){throw 'Expected fresh isolated root'}
Assert-ProjectWriteRuntime $InstallDir
Wait-ProjectDesignIdle $WaitForIdleSeconds
$writer="$Bin\e3d-write.exe"
$descriptor="$Bin\e3d-descriptor.exe"
$relDb='AvevaMarineSample\ams000\ams8000_0001'
$databases=@{design=$relDb}
$sourcePlan=Get-Content "$Demos\Valve\writer\commit.json" -Raw|ConvertFrom-Json
if($sourcePlan.pipe -ne '24384/26731' -or $sourcePlan.branch -ne '24384/26732' -or
   $sourcePlan.members[3].refno -ne '24384/26736' -or $sourcePlan.members[3].noun -ne 'VALV'){throw 'Unexpected valve input'}
$ops=@(
    @{op='delete';refno=$sourcePlan.members[3].refno},
    @{op='insert';owner=$sourcePlan.branch;id='v';noun='VALV'
        attrs=[ordered]@{DELDSG='FALSE';NAME='/IO-V-065/B1/V1';POSI='true';ORIL='true'
            SPRE='=13245/844877';LSTU='=13245/838807';ARRI='1';LEAV='2';POS='52000 50000 50000';ORI='0 0 0'}},
    @{op='reorder';refno='@v';at=@{after=$sourcePlan.members[2].refno}}
)
$macro=@'
ALPHA LOG "@DIR@/attributes.log" OVER
/IO-V-065/B1/V1
DELETE VALV
/IO-V-065/B1/F2
NEW VALV /IO-V-065/B1/V1
SPRE =13245/844877
LSTU =13245/838807
ARRI 1
LEAV 2
POS E 52000 N 50000 U 50000
ORI Y IS N AND Z IS U
SAVEWORK
Q REFNO
/IO-V-065/B1
Q MEM
$P CREATE-DONE
ALPHA LOG END
FINISH
'@
foreach($side in 'native','writer'){
    $other=if($side -eq 'native'){'writer'}else{'native'}
    $source="$Demos\Valve\$other"
    $sandbox="$Root\$side"
    $db="$sandbox\$relDb"
    Assert-NoReparse "$source\$relDb"
    $copy="$sandbox\AvevaMarineSample"
    $null=New-Item -ItemType Directory -Path $copy
    $original=(Get-FileHash "$source\$relDb").Hash
    robocopy "$source\AvevaMarineSample" $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP |Out-Null
    if($LASTEXITCODE -ge 8 -or (Get-FileHash $db).Hash -ne $original){throw 'Copy mismatch'}
    Assert-ProjectParityLiveEvars $copy $sandbox AMS
    if((Get-ProjectLatestSession $descriptor $db) -ne 1215){throw 'Unexpected base session'}
    if($side -eq 'native'){
        Invoke-DemoPipeMacro $sandbox replace CREATE-DONE $macro
    }else{
        @{ops=$ops}|ConvertTo-Json -Depth 12|Set-Content "$sandbox\ops.json" -Encoding utf8NoBOM
        $params=@('project-apply','--root',$sandbox,'--project','AMS','--mdb','/ALL','--schema',$schema,'--target',$sourcePlan.pipe,'--ops',"$sandbox\ops.json")
        & $writer @params --dry-run --report "$sandbox\preview.json"
        if($LASTEXITCODE -or $original -ne (Get-FileHash $db).Hash){throw 'Unexpected preview'}
        & $writer @params --report "$sandbox\commit.json"
        if($LASTEXITCODE){throw 'Valve replacement failed'}
    }
    if((Get-ProjectLatestSession $descriptor $db) -ne 1216){throw 'Replacement did not commit'}
    $state=Get-DemoDatabaseState $db
    Invoke-DemoPipeMacro $sandbox export PIPE-EXPORTED (Get-Content "$PSScriptRoot/demo_valve_export.mac" -Raw)
    $end=Get-DemoDatabaseState $db
    if($state.sha256_except_expng -ne $end.sha256_except_expng -or $end.expng -lt $state.expng){throw 'Unexpected export mutation'}
    $catalogues=@()
    foreach($c in $sourcePlan.catalogues_mounted){$catalogues+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $c -Leaf)))}
    & $descriptor spamap-check --input $db --schema $schema --refno $sourcePlan.branch --rules confirmed @catalogues > "$sandbox\spatial.json"
    if($LASTEXITCODE){throw 'SPAMAP failed'}
    $check=Get-Content "$sandbox\spatial.json" -Raw|ConvertFrom-Json
    Assert-ProjectSpamap $check $db $sourcePlan.branch 1216 8
    foreach($n in 26736,26740) {
        & $descriptor spamap --db $db --refno "24384/$n" > "$sandbox\map-$n.json"
        if($LASTEXITCODE){throw 'Missing spatial results'}
    }
    if((Get-FileHash "$source\$relDb").Hash -ne $original){throw 'Original changed'}
}
& $descriptor session-diff --input-a "$Root\native\$relDb" --session-a 1216 --input-b "$Root\writer\$relDb" --session-b 1216 --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\session-1216.json"
if($LASTEXITCODE -notin 0,1){throw 'Comparison incomplete'}
$result=& python -B "$PSScriptRoot/compare_valve_edit.py" $Root "$Demos\Valve"
if($LASTEXITCODE){throw 'Inspect edited valve evidence'}
$result | Set-Content "$Root/comparison.json" -Encoding utf8NoBOM
$result
