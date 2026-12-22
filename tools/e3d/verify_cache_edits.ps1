# Restartable by sample. Each invocation writes only to a new scratch directory.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [string]$Preflight,
    [string]$PreflightProject,
    [switch]$CompressedCopies,
    [switch]$OriginalGeometry,
    [string]$BaselinePin,
    [string]$VariantSource,
    [string]$VariantPin,
    [ValidateSet('first-0','first-1','both')][string]$Sample='both',
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber)"); exit 2 }
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
Assert-X5Outputs
$rel=(Resolve-Path -LiteralPath $Bin).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
$Source=(Resolve-Path -LiteralPath $Source).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$pairRoot=[IO.Path]::GetFullPath($Root)
$samples=if ($Sample -eq 'both') { 'first-1','first-0' } else { $Sample }
foreach ($path in $Source,$pairRoot,$InstallDir,$Runner,$rel) {Assert-X5Environment $path}
if([bool]$VariantSource -ne [bool]$VariantPin){throw 'Supply both -VariantSource and -VariantPin'}
if($Preflight -and $samples -contains 'first-1' -and !$VariantSource){throw 'Missing independently frozen X5 variant'}
if($Preflight -and $samples -contains 'first-0' -and !$BaselinePin){throw 'Missing independently frozen X5 baseline'}
if($BaselinePin){
    $BaselinePin=(Resolve-Path -LiteralPath $BaselinePin).ProviderPath
    Assert-X5Environment $BaselinePin
    if(Test-PathOverlap $pairRoot $BaselinePin){throw 'Overlapping X5 baseline and output'}
    $baselineHash=(Get-FileHash -LiteralPath $BaselinePin).Hash
}
$variantProof=$null
if($VariantSource){
    $VariantSource=(Resolve-Path -LiteralPath $VariantSource).ProviderPath
    $VariantPin=(Resolve-Path -LiteralPath $VariantPin).ProviderPath
    foreach($file in $VariantSource,$VariantPin){
        Assert-X5Environment $file
        if(Test-PathOverlap $pairRoot $file){throw 'Overlapping X5 variant and output'}
    }
    $variantProof=& python -s -B "$PSScriptRoot/write_x5_seed.py" check --project $VariantSource --pin $VariantPin
    if($LASTEXITCODE){throw 'Invalid X5 variant'}
    $variantHash=(Get-FileHash -LiteralPath $VariantPin).Hash
}
function Get-ContinuationInput([string]$Label){
    if($Label -eq 'first-1' -and $VariantSource){return $VariantSource}
    return "$Source\$Label\e3d\AvevaMarineSample"
}
$bytes=0L
foreach ($label in $samples) {
    $inputProject=Get-ContinuationInput $label
    Assert-X5Environment $inputProject
    if (Get-ChildItem -LiteralPath $inputProject -Recurse -Force -Attributes ReparsePoint | Select-Object -First 1) {
        throw 'Linked project entry'
    }
    $bytes+=2L*(Get-ChildItem -LiteralPath $inputProject -Recurse -Force -File | Measure-Object Length -Sum).Sum
}
$needed=if ($CompressedCopies) { 1GB + [long]($bytes / 2) } else { $bytes+1GB }
if ([IO.DriveInfo]::new($pairRoot.Substring(0,3)).AvailableFreeSpace -lt $needed) {
    throw 'Insufficient disk space for independent native and writer copies'
}
if((Test-Path -LiteralPath $pairRoot) -or (Test-PathOverlap $Source $pairRoot) -or
    (Test-PathOverlap "$PSScriptRoot/../.." $pairRoot) -or $pairRoot -notmatch '^[A-Za-z]:\\[a-zA-Z0-9 _\\.-]+$') {throw 'Use a fresh independent scratch root'}
Assert-ProjectWriteRuntime $InstallDir
$checkedRuntime = $null
if ($Preflight -or $PreflightProject) {
    $checkedRuntime = New-DemoRuntimeCheck $Preflight $PreflightProject $InstallDir $Runner $rel
}
Wait-ProjectDesignIdle $WaitForIdleSeconds
$databases=@{design='AvevaMarineSample\ams000\ams7999_0001'}
$descriptor="$rel\e3d-descriptor.exe"
$writer="$rel\e3d-write.exe"
$branch='24383/101743'
$branchName='/E3DIO-X5-V2-BRAN'
$leaf='AvevaMarineSample'
$relDb='ams000\ams7999_0001'
$elbow='24383/101744'
function Read-EditedBranch([string]$out,[int]$expected) {
    $history=& $descriptor sessions --db $db | ConvertFrom-Json -NoEnumerate
    if($LASTEXITCODE -or $history.newest -ne $expected){throw "incorrect session $expected at $db"}
    $saved=Get-ProjectParitySession $history $db ($expected-1)
    $saved | ConvertTo-Json -Depth 8 | Set-Content "$out\session.json" -Encoding utf8NoBOM
    & $descriptor extract --db $db --schema $schema --refno $branch --session $expected > "$out\BRAN.json"
    if($LASTEXITCODE){throw 'extract failed'}
    $r=Read-V2Json "$out\BRAN.json"
    Assert-V2ExtractSession $r $expected
    $v=Get-V2BranchCache $r $branch
    if(($r.attributes|Where-Object name -eq NAME).value -ne $branchName){throw 'wrong object'}
    & $descriptor spamap --db $db --refno $branch > "$out\map.json"
    if($LASTEXITCODE){throw 'map failed'}
    $files=@()
    foreach($cat in 'ams7000_0001','ams6890_0001','ams5052_0001','ams5053_0001','ams5054_0001','ams7351_0001'){
        $files+=@('--catalogue',"$copy\ams000\$cat")
    }
    & $descriptor spamap-check --input $db --schema $schema --refno $branch --rules confirmed @files > "$out\check.json"
    if($LASTEXITCODE){throw 'spatial inspection failed'}
    if(!$OriginalGeometry -and $expected -in 245,247,248){
        & $descriptor spamap --db $db --refno $elbow --session $expected > "$out\elbow-map.json"
        if($LASTEXITCODE){throw 'missing historical X5 elbow spatial evidence'}
    }
    if($expected -eq 246){
        # Read both ports before the subsequent deletion can hide a bad outlet.
        & $descriptor branch-geometry --db $db --schema $schema --refno $elbow @files > "$out\elbow-geometry.json"
        if($LASTEXITCODE){throw 'missing X5 elbow geometry'}
        & $descriptor branch-geometry --db $db --schema $schema --refno $branch @files > "$out\branch-geometry.json"
        if($LASTEXITCODE){throw 'missing X5 branch geometry'}
        & $descriptor spamap --db $db --refno $elbow --session 246 > "$out\elbow-map.json"
        if($LASTEXITCODE){throw 'missing X5 elbow spatial entries'}
        if((Get-ProjectLatestSession $descriptor $db) -ne 246){throw 'X5 session changed during inspection'}
    }
    $map=Read-V2Json "$out\map.json"
    $stats=Read-V2Json "$out\check.json"
    $summary=[ordered]@{side=$side;initial=$case;session=$expected;cache=$v.value;explicit=$v.status.kind;description=($r.attributes|Where-Object name -eq DESC).value;keys=$map.entries;spatial=$stats.databases[0].coverage;entries=$stats.databases[0].entries}
    $summary | ConvertTo-Json -Depth 7|Set-Content "$out\record.json"
    "$case $side $expected CACHID=$($v.value) DESC=$($summary.description) entries=$($summary.entries)"
}
if(Test-Path $pairRoot){throw 'fresh only'}
$null=New-Item -ItemType Directory -Path $pairRoot
$pins=@("$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll",$Runner,$writer,$descriptor,"$PSScriptRoot\parity_exempt.tsv")
foreach ($file in $pins) {Assert-NoReparse $file}
$hashes=Get-FileHash -LiteralPath $pins
$hashes | Select-Object Path,Hash | ConvertTo-Json | Set-Content "$pairRoot\inputs.json" -Encoding utf8NoBOM
if ($checkedRuntime) {
    $identity = [ordered]@{}
    foreach ($file in $checkedRuntime.Files) {
        $identity[[IO.Path]::GetFileName($file)] = (Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()
    }
    $identity | ConvertTo-Json | Set-Content "$pairRoot/preflight-sha256.json" -Encoding utf8NoBOM
}
$strict=@()
foreach ($case in $samples){
    $baseProject=Get-ContinuationInput $case
    Assert-NoReparse $baseProject
    Assert-ProjectParityLiveEvars $baseProject (Split-Path $baseProject -Parent) AMS
    $digest=(Get-FileHash "$baseProject\$relDb").Hash
    $parent="$pairRoot\$case"
    $null=New-Item -ItemType Directory -Path $parent
    $seedArgs=@()
    if($case -eq 'first-0' -and $BaselinePin){
        if((Get-FileHash -LiteralPath $BaselinePin).Hash -cne $baselineHash){throw 'Changed X5 baseline pin'}
        $seedArgs=@('--pin',$BaselinePin)
    }
    if($case -eq 'first-1' -and $VariantSource){
        $seedArgs=@('--pin',$VariantPin)
        $variantProof | Set-Content "$parent\seed.json" -Encoding utf8NoBOM
    }
    if($checkedRuntime -or $seedArgs.Count){
        & python -s -B "$PSScriptRoot/write_x5_seed.py" snapshot --project $baseProject @seedArgs > "$parent\source-243.json"
        if($LASTEXITCODE){throw 'Invalid X5 initial source'}
        $sourceHash=(Get-FileHash -LiteralPath "$parent\source-243.json").Hash
    }
    foreach($side in 'native','writer'){
        $sandbox="$parent\$side"
        $copy="$sandbox\$leaf"
        $db="$copy\$relDb"
        Assert-NoReparse $copy
        if ($CompressedCopies) {
            & python -B "$PSScriptRoot/copy_project_compressed.py" $baseProject $copy
            if ($LASTEXITCODE) {throw 'Compressed copy failed'}
        } else {
            $null=New-Item -ItemType Directory -Path $copy
            robocopy $baseProject $copy /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP |Out-Null
            if($LASTEXITCODE -ge 8){throw 'copy failed'}
        }
        if((Get-FileHash $db).Hash -cne $digest){throw 'copy mismatch'}
        if($case -eq 'first-1' -and $VariantSource){
            if((Get-FileHash -LiteralPath $VariantPin).Hash -cne $variantHash){throw 'Changed X5 variant pin'}
            & python -s -B "$PSScriptRoot/write_x5_seed.py" check --project $copy --pin "$parent\seed.json" | Out-Null
            if($LASTEXITCODE){throw 'X5 variant copy mismatch'}
        }
        $null=New-Item -ItemType Directory -Path "$sandbox\243"
        if($checkedRuntime -or $seedArgs.Count){
            & python -s -B "$PSScriptRoot/write_x5_seed.py" snapshot --project $copy @seedArgs > "$sandbox\243\source-243.json"
            if($LASTEXITCODE -or (Get-FileHash -LiteralPath "$sandbox\243\source-243.json").Hash -cne $sourceHash){
                throw 'The X5 copy does not match the starting database'
            }
        }
        Read-EditedBranch "$sandbox\243" 243
        if((Get-FileHash -LiteralPath $db).Hash -cne $digest){throw 'X5 starting database changed during readback'}
        $cache=(Read-V2Json "$sandbox\243\record.json").cache
        if (($case -eq 'first-0') -ne ($cache -eq 1)) {throw "Incorrect sample class $case"}
    }
    if($case -eq 'first-0' -and $BaselinePin -and (Get-FileHash -LiteralPath $BaselinePin).Hash -cne $baselineHash){throw 'Changed X5 baseline pin'}
    $edits=@(
       @{mac="DESC 'V2-EQUAL-INPUT'";op=@{op='set';refno=$branch;attrs=@{DESC='V2-EQUAL-INPUT'}}},
       @{mac="TPOS E 13000 N 9341.29 D 4004.8";op=@{op='set';refno=$branch;attrs=@{TPOS='13000 9341.29 -4004.8'}}},
       @{mac="NEW ELBO /V2-VERIFY-ELBO__NL__SPRE =13245/838941__NL__LSTU =13245/838807__NL__ARRI 1__NL__LEAV 2__NL__POS E 10800 N 9341.29 D 4004.8__NL__ORI Y IS N AND Z IS U";op=@{op='insert';owner=$branch;id='el';noun='ELBO';attrs=[ordered]@{DELDSG='FALS';NAME='/V2-VERIFY-ELBO';POSI='true';ORIL='true';SPRE='=13245/838941';LSTU='=13245/838807';ARRI='1';LEAV='2';POS='10800 9341.29 -4004.8';ORI='0 0 0'}}},
       @{mac="/V2-VERIFY-ELBO__NL__DELETE ELBO";op=@{op='delete';refno=$elbow}},
       @{mac="DESC 'V2-REOPENED'"}
    )
    if(!$OriginalGeometry){
        # Keep one save per change. Set the branch before insertion and restore it after deletion.
        $turn=@{op='set';refno=$branch;attrs=[ordered]@{TPOS='10800 11541.29 -4004.8';TDIR='0 -1 0'}}
        $restore=@{op='set';refno=$branch;attrs=[ordered]@{TPOS='13000 9341.29 -4004.8';TDIR='-1 0 0'}}
        $edits[2].op=@($turn,$edits[2].op)
        $edits[3].op=@($edits[3].op,$restore)
        $edits[2].mac='TPOS E 10800 N 11541.29 D 4004.8__NL__TDIR S__NL__'+$edits[2].mac
        $edits[3].mac+="__NL__$branchName"+"__NL__TPOS E 13000 N 9341.29 D 4004.8__NL__TDIR W"
    }
    for($i=0;$i -lt $edits.Count;$i++) {
        $expect=244+$i
        foreach($side in 'native','writer'){
            if (((Get-FileHash -LiteralPath $pins).Hash -join ',') -cne ($hashes.Hash -join ',')) {throw 'Input changed'}
            $sandbox="$parent\$side"
            $copy="$sandbox\$leaf"
            $db="$copy\$relDb"
            $out="$sandbox\$expect"
            Assert-NoReparse $db
            if((Get-ProjectLatestSession $descriptor $db) -ne ($expect-1)){throw "unconfirmed $db"}
            if($side -eq 'native' -or $expect -eq 248){
                $lines=@('ALPHA LOG "@DIR@/attributes.log" OVER',$branchName,$edits[$i].mac,$branchName,'SAVEWORK','Q REFNO','Q DESC','Q TPOS','Q MEM',('$P X5-CE-BEGIN '+"$case $side $expect"),'CHECK CE',('$P X5-CE-END '+"$case $side $expect"),'$P CREATE-DONE','ALPHA LOG END','FINISH')
                Invoke-DemoPipeMacro $sandbox "$expect" CREATE-DONE (($lines -join [char]10).Replace('__NL__',[string][char]10)) $checkedRuntime
            }else{
                $null=New-Item -ItemType Directory -Path $out
                @{ops=@($edits[$i].op)}|ConvertTo-Json -Depth 9|Set-Content "$out\ops.json" -Encoding utf8NoBOM
                $cmdArgs=@('project-apply','--root',$sandbox,'--project','AMS','--mdb','/ALL','--schema',$schema,'--target',$branch,'--ops',"$out\ops.json")
                $nativeDb="$parent\native\$leaf\$relDb"
                $history=& $descriptor sessions --db $nativeDb | ConvertFrom-Json -NoEnumerate
                if ($LASTEXITCODE) { throw 'Native history unavailable' }
                $session=Get-ProjectParitySession $history $nativeDb ($expect-1) -E3d
                if ($session.sesno -ne $expect -or $session.user -isnot [string] -or $session.comment -isnot [string]) {
                    throw 'Missing native business session'
                }
                $cmdArgs+=@('--user',$session.user,'--comment',$session.comment)
                $before=(Get-FileHash $db).Hash
                & $writer @cmdArgs --dry-run --report "$out\preview.json" *> "$out\preview.txt"
                if($LASTEXITCODE -or (Get-FileHash $db).Hash -ne $before){throw "preview failed $out"}
                & $writer @cmdArgs --report "$out\commit.json" *> "$out\commit.txt"
                if($LASTEXITCODE){throw "commit failed $out"}
                if($expect -eq 246){
                    $inserted=@((Read-V2Json "$out\commit.json").ops | Where-Object op -CEQ 'insert')
                    if($inserted.Count -ne 1 -or $inserted[0].refno -cne $elbow){throw 'unknown elbow'}
                }
            }
            Read-EditedBranch $out $expect
        }
        $native="$parent\native\$leaf\$relDb"
        $io="$parent\writer\$leaf\$relDb"
        & $descriptor session-diff --input-a $native --session-a $expect --input-b $io --session-b $expect --page0 --content --base 243 --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$parent\diff-$expect.json"
        $exitCode=$LASTEXITCODE
        $diff=Read-V2Json "$parent\diff-$expect.json"
        Assert-ProjectParityInputs $diff $native $io $expect
        $null=Get-ProjectParityScopes $diff $exitCode
        $strict+=[ordered]@{sample=$case;session=$expect;exit=$exitCode;pass=$diff.summary.pass;scopes=$diff.summary.scopes}
        ConvertTo-Json -InputObject $strict -Depth 8|Set-Content "$pairRoot\strict.json" -Encoding utf8NoBOM
    }
    if((Get-FileHash "$baseProject\$relDb").Hash -ne $digest){throw 'source changed'}
    foreach($side in 'native','writer'){
        $sandbox="$parent\$side";$copy="$sandbox\$leaf";$db="$copy\$relDb"
        $lines=@('ALPHA LOG "@DIR@/attributes.log" OVER','$P BRAN-BEGIN',$branchName,'Q ATT','Q MEM',('$P X5-CE-BEGIN '+"$case $side export"),'CHECK CE',('$P X5-CE-END '+"$case $side export"),'$P GEOMETRY-START','REPRE INSU OFF','REPRE OBST OFF','REPRE TUBE ON','EXPORT IMPLIED TUBE INTO SEPARATE CONTAINERS','EXPORT SYSTEM /expdri.so','EXPORT FILE "@DIR@/pipe.rvm"',"EXPORT FILENOTE 'IO V2 post-edit tube'",'EXPORT HOLES ON','EXPORT AUTOCOLOUR DISPLAYEXPORT ON','EXPORT REPR ON',"EXPORT $branchName",'EXPORT FINISH','$P PIPE-EXPORTED','ALPHA LOG END','FINISH')
        Invoke-DemoPipeMacro $sandbox export PIPE-EXPORTED ($lines -join [char]10) $checkedRuntime
        Read-EditedBranch "$sandbox\export" 248
    }
}



if (((Get-FileHash -LiteralPath $pins).Hash -join ',') -cne ($hashes.Hash -join ',')) {throw 'Input changed'}
if ($checkedRuntime) { Assert-DemoRuntimeCheck $checkedRuntime $InstallDir $Runner }
$modeArgs=@()
if(!$OriginalGeometry){$modeArgs+='--aligned'}
$result=& python -B "$PSScriptRoot/compare_edits.py" $pairRoot --sample $Sample --pinned --require-ports @modeArgs
$verdict=$LASTEXITCODE
if($verdict -notin 0,1 -or !$result){throw 'Incomplete or inconsistent edit evidence'}
$checked=($result -join [char]10) | ConvertFrom-Json -NoEnumerate
if($checked.Count -ne @($samples).Count -or @($checked.steps).Count -ne $strict.Count){throw 'Missing edit results'}
$result|Set-Content "$pairRoot/comparison.json" -Encoding utf8NoBOM
$result
if ($verdict -eq 1 -or ($strict | Where-Object { !$_.pass })) { exit 1 }
exit 0
