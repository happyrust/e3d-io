# Verify edits on two fresh, independent copies of the generated straight pipe.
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
   $Root -notmatch '^[a-zA-Z]:\\[a-zA-Z0-9 ._\\-]+$'){throw 'Expected fresh isolated root'}
Assert-ProjectWriteRuntime $InstallDir
Wait-ProjectDesignIdle $WaitForIdleSeconds
$writer="$Bin\e3d-write.exe"
$descriptor="$Bin\e3d-descriptor.exe"
$relDb='AvevaMarineSample\ams000\ams8000_0001'
$databases=@{design=$relDb}
$branch='24384/26732'
$pipe='24384/26731'
$original=@{}
$plan=Get-Content "$Demos\Straight\writer\commit.json" -Raw|ConvertFrom-Json
if($plan.pipe -ne $pipe -or $plan.branch -ne $branch -or $plan.commit.written.sesno -ne 1215){throw 'Unexpected base design'}
foreach($side in 'native','writer'){
    # Native editing of a writer-created project, and IO editing of an E3D-created project.
    $other=if($side -eq 'native'){'writer'}else{'native'}
    $source="$Demos\Straight\$other"
    Assert-NoReparse "$source\$relDb"
    $copy="$Root\$side\AvevaMarineSample"
    $null=New-Item -ItemType Directory -Path $copy
    $original[$other]=(Get-FileHash "$source\$relDb").Hash
    robocopy "$source\AvevaMarineSample" $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP |Out-Null
    if($LASTEXITCODE -ge 8 -or (Get-FileHash "$Root\$side\$relDb").Hash -ne $original[$other]){throw 'Copy mismatch'}
    Assert-ProjectParityLiveEvars $copy "$Root\$side" AMS
}
$edits=@(
    @{name='rename'; mac=@("NAME /IO-LIFE-065","DESC 'IO-EDIT'"); ops=@(@{op='set';refno=$pipe;attrs=[ordered]@{NAME='/IO-LIFE-065';DESC='IO-EDIT'}})},
    @{name='extend'; mac=@("=$branch",'TPOS E 56500 N 50000 U 50000'); ops=@(@{op='set';refno=$branch;attrs=@{TPOS='56500 50000 50000'}})},
    @{name='shorten'; mac=@("=$branch",'TPOS E 53000 N 50000 U 50000'); ops=@(@{op='set';refno=$branch;attrs=@{TPOS='53000 50000 50000'}})},
    @{name='turn'; mac=@("=$branch",'TPOS E 54000 N 52000 U 50000','TDIR S','NEW ELBO /IO-LIFE-065/E1',
        'SPRE /UAC1/CPE00508:EL,65,65','LSTU /UAC1/CPP00124:P,65','ARRI 1','LEAV 2',
        'POS E 54000 N 50000 U 50000','ORI Y IS N AND Z IS U'); ops=@(
        @{op='set';refno=$branch;attrs=[ordered]@{TPOS='54000 52000 50000';TDIR='0 -1 0'}},
        @{op='insert';owner=$branch;id='el';noun='ELBO';attrs=[ordered]@{DELDSG='FALSE';NAME='/IO-LIFE-065/E1';POSI='true';ORIL='true';SPRE='=13245/838941';LSTU='=13245/838807';ARRI='1';LEAV='2';POS='54000 50000 50000';ORI='0 0 0'}})},
    @{name='remove'; mac=@('=24384/26733','DELETE ELBO',"=$branch",'TPOS E 54000 N 50000 U 50000','TDIR W'); ops=@(
        @{op='delete';refno='24384/26733'},@{op='set';refno=$branch;attrs=[ordered]@{TPOS='54000 50000 50000';TDIR='-1 0 0'}})}
)
$expected=1215
foreach($step in $edits){
    $expected++
    $name=$step.name
    foreach($side in 'native','writer'){
        $sandbox="$Root\$side"
        $db="$sandbox\$relDb"
        if((Get-ProjectLatestSession $descriptor $db) -ne ($expected-1)){throw "Unexpected base session at $db"}
        $out="$sandbox\$name"
        if($side -eq 'native'){
            $lines=@('ALPHA LOG "@DIR@/attributes.log" OVER',"=$pipe")+$step.mac+@("=$pipe",'SAVEWORK','Q NAME','Q DESC','$P CREATE-DONE','ALPHA LOG END','FINISH')
            Invoke-DemoPipeMacro $sandbox $name CREATE-DONE ($lines -join [char]10)
        }else{
            $null=New-Item -ItemType Directory -Path $out
            @{ops=$step.ops}|ConvertTo-Json -Depth 10|Set-Content "$out\ops.json" -Encoding utf8NoBOM
            $params=@('project-apply','--root',$sandbox,'--project','AMS','--mdb','/ALL','--schema',$schema,'--target',$pipe,'--ops',"$out\ops.json")
            $hash=(Get-FileHash "$db").Hash
            & $writer @params --dry-run --report "$out\preview.json" *> "$out\preview.txt"
            if($LASTEXITCODE -or (Get-FileHash $db).Hash -ne $hash){throw "preview failed at $out"}
            & $writer @params --report "$out\commit.json" *> "$out\commit.txt"
            if($LASTEXITCODE){throw "commit failed at $out"}
        }
        if((Get-ProjectLatestSession $descriptor $db) -ne $expected){throw "Unexpected session at $out"}
        $ids=@($pipe,$branch)
        if($name -eq 'turn'){$ids+='24384/26733'}
        $lines=@('ALPHA LOG "@DIR@/attributes.log" OVER','$P LIFE-BEGIN','/IO-LIFE-065','Q REFNO','Q ATT','Q MEM',"=$branch",'Q REFNO','Q ATT','Q MEM')
        if($name -eq 'turn'){$lines+=@('/IO-LIFE-065/E1','Q REFNO','Q ATT','Q P1 POS WRT /*','Q P2 POS WRT /*')}
        $lines+=@('$P GEOMETRY-START','REPRE INSU OFF','REPRE OBST OFF','REPRE TUBE ON','EXPORT IMPLIED TUBE INTO SEPARATE CONTAINERS',
            'EXPORT SYSTEM /expdri.so','EXPORT FILE "@DIR@/pipe.rvm"',"EXPORT FILENOTE 'IO edit'",'EXPORT HOLES ON',
            'EXPORT AUTOCOLOUR DISPLAYEXPORT ON','EXPORT REPR ON','EXPORT /IO-LIFE-065','EXPORT FINISH','$P PIPE-EXPORTED',
            'ALPHA LOG END','ALPHA LOG "@DIR@/check.log" OVER',"=$branch",'CHECK CE','$P CHECK-DONE','ALPHA LOG END','FINISH')
        $state=Get-DemoDatabaseState $db
        Invoke-DemoPipeMacro $sandbox "export-$name" PIPE-EXPORTED ($lines -join [char]10)
        $end=Get-DemoDatabaseState $db
        if($end.sha256_except_expng -ne $state.sha256_except_expng -or $end.expng -lt $state.expng){throw 'Unexpected export mutation'}
        foreach($id in $ids){
            & $descriptor extract --db $db --schema $schema --refno $id > "$out\$($id.Split('/')[1]).json"
            if($LASTEXITCODE){throw "Missing $id"}
        }
        $catalogues=@()
        foreach($c in $plan.catalogues_mounted){$catalogues+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $c -Leaf)))}
        & $descriptor spamap-check --input $db --schema $schema --refno $branch --rules confirmed @catalogues > "$out\spatial.json"
        if($LASTEXITCODE){throw 'SPAMAP unavailable'}
        $spatial=Get-Content "$out\spatial.json" -Raw|ConvertFrom-Json
        Assert-ProjectSpamap $spatial $db $branch $expected ($ids.Count-1)
        "$side $name session $expected SPAMAP $($spatial.databases[0].entries)"
        if((Get-FileHash "$Demos\Straight\$side\$relDb").Hash -ne $original[$side]){throw "Original changed"}
    }
    & $descriptor session-diff --input-a "$Root\native\$relDb" --session-a $expected --input-b "$Root\writer\$relDb" --session-b $expected --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\session-$expected.json"
    if($LASTEXITCODE -notin 0,1){throw 'Comparison incomplete'}
}
$result=& python -B "$PSScriptRoot/compare_pipe_edits.py" $Root
if($LASTEXITCODE){throw 'Inspect the saved comparison pair'}
$result|Set-Content "$Root/comparison.json" -Encoding utf8NoBOM
$result
