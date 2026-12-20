# Run only against a fresh pair of AMS copies.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Project,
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
$Project=(Resolve-Path -LiteralPath $Project).Path
$Root=[IO.Path]::GetFullPath($Root)
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$Runner=(Resolve-Path -LiteralPath $Runner).Path
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $Project
Assert-NoReparse $Root
if ((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Project $Root) -or
    (Test-PathOverlap "$PSScriptRoot/../.." $Root) -or $Root -notmatch '^[D-Z]:\\[a-zA-Z0-9 _\\.-]+$') {
    throw 'Expected a fresh isolated directory on a non-system volume'
}
Assert-ProjectWriteRuntime $InstallDir
Wait-ProjectDesignIdle $WaitForIdleSeconds
$desc="$Bin\e3d-descriptor.exe"
$databases=@{design='AvevaMarineSample\ams000\ams8000_0001';peer='AvevaMarineSample\ams000\ams7997_0001'}
$io="$Root\writer"
$native="$Root\native"
$original=@{}
foreach($key in $databases.Keys){
    $file=Join-Path "$Project\ams000" (Split-Path $databases[$key] -Leaf)
    Assert-NoReparse $file
    $original[$key]=(Get-FileHash $file).Hash
}
foreach($side in $io,$native){
    $copy="$side\AvevaMarineSample"
    $null=New-Item -ItemType Directory -Path $copy
    robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP |Out-Null
    if($LASTEXITCODE -ge 8){throw 'AMS copy failed'}
    Assert-ProjectParityLiveEvars $copy $side AMS
    foreach($key in $databases.Keys){
        if((Get-FileHash "$side\$($databases[$key])").Hash -ne $original[$key]){throw "Bad copy of $key"}
    }
}
$params=@('project-apply','--root',$io,'--project','AMS','--mdb','/ALL','--schema',$schema,
          '--target','/1RX03-MSUP','--ops',"$PSScriptRoot\pipe_equipment.json")
& "$Bin\e3d-write.exe" @params --dry-run --report "$io\preview.json"
if($LASTEXITCODE){throw 'Preview failed'}
foreach($key in $databases.Keys){
    if((Get-FileHash "$io\$($databases[$key])").Hash -ne $original[$key]){throw "Preview changed $key"}
}
& "$Bin\e3d-write.exe" @params --report "$io\commit.json"
if($LASTEXITCODE){throw 'Inspect the commit and both sessions before any further write'}
& $desc verify-recovery --root $io --report "$io\commit.json" --schema $schema > "$io\recovery.json"
if($LASTEXITCODE){throw 'Recovery verification failed'}
$c=Get-Content "$io\commit.json" -Raw|ConvertFrom-Json
# Check the physical publication before native open can advance EXPNG.
if (!$c.journal) { throw 'Missing PIPE journal' }
& $desc verify-recovery --root $io --schema $schema --journal $c.journal > "$io\journal-before-open.json"
if ($LASTEXITCODE) { throw 'Unverified PIPE journal' }
$proof=Get-Content -LiteralPath "$io\journal-before-open.json" -Raw|ConvertFrom-Json
if ($proof.status -cne 'verified' -or $proof.journal_format -cne 'project/3' -or
    $proof.hierarchy.status -cne 'matched' -or $proof.hierarchy.zone -cne $c.zone -or
    $proof.hierarchy.branches_checked -ne $c.branches.Count -or
    $proof.hierarchy.members_checked -ne ($c.branches | ForEach-Object { $_.members.Count } | Measure-Object -Sum).Sum) {
    throw 'Incomplete PIPE journal hierarchy'
}
Invoke-DemoPipeMacro $native create CREATE-DONE (Get-Content "$PSScriptRoot\equipment_create.mac" -Raw)
foreach($side in $native,$io){
    $db="$side\$($databases.design)"
    $peer="$side\$($databases.peer)"
    if((Get-ProjectLatestSession $desc $db) -ne 1215 -or (Get-ProjectLatestSession $desc $peer) -ne 524){
        throw 'Unexpected design or peer session'
    }
    $start=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
    Invoke-DemoPipeMacro $side export PIPE-EXPORTED (Get-Content "$PSScriptRoot\equipment_export.mac" -Raw)
    $after=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
    @{before=$start;after=$after}|ConvertTo-Json -Depth 5|Set-Content "$side\states.json" -Encoding utf8NoBOM
    for($i=0;$i -lt 2;$i++){
        if($start[$i].sha256_except_expng -ne $after[$i].sha256_except_expng -or
            $after[$i].expng -lt $start[$i].expng){throw 'Unexpected export mutation'}
    }
    $cat=@()
    foreach($f in $c.catalogues_mounted){$cat+=@('--catalogue',(Join-Path (Split-Path $db) (Split-Path $f -Leaf)))}
    & $desc spamap-check --input $db --schema $schema --refno $c.branch --rules confirmed @cat > "$side\spatial.json"
    if($LASTEXITCODE){throw 'SPAMAP read failed'}
    $sp=Get-Content "$side\spatial.json" -Raw|ConvertFrom-Json
    Assert-ProjectSpamap $sp $db $c.branch 1215 5
}
foreach($key in $databases.Keys){
    $path=$databases[$key]
    $ses=if($key -eq 'design'){1215}else{524}
    & $desc session-diff --input-a "$native\$path" --session-a $ses --input-b "$io\$path" --session-b $ses --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\$key.json"
    $rc=$LASTEXITCODE
    $diff=Get-Content "$Root\$key.json" -Raw|ConvertFrom-Json
    Assert-ProjectParityInputs $diff "$native\$path" "$io\$path" $ses
    $null=Get-ProjectParityScopes $diff $rc
    $source=Join-Path "$Project\ams000" (Split-Path $path -Leaf)
    if((Get-FileHash $source).Hash -ne $original[$key]){throw 'Source changed'}
}
$result=& python -B "$PSScriptRoot/compare_equipment.py" $Root
if($LASTEXITCODE){throw 'Equipment comparison failed'}
$result|Set-Content "$Root\comparison.json" -Encoding utf8NoBOM
$result
