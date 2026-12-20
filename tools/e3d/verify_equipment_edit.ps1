# Independent E3D and equipment API edits on a pair of private AMS copies.
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$Project,
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][string]$Bin,
 [Parameter(Mandatory)][string]$Runner,
 [Parameter(Mandatory)][string]$InstallDir,
 [Parameter(Mandatory)][string]$Preflight,
 [switch]$CompressedCopies,
 [ValidateRange(0,3600)][int]$WaitForIdleSeconds=20
)
$ErrorActionPreference='Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber)");exit 2 }
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
$Root=[IO.Path]::GetFullPath($Root)
$Project=(Resolve-Path -LiteralPath $Project).Path
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
foreach($path in $Root,$Project,$Bin,$Runner,$InstallDir,$Preflight,$env:TEMP,$env:TMP,$env:TMPDIR,
 $env:AVEVA_DESIGN_USER,$env:AVEVA_DESIGN_WORK,$env:AVEVA_APPLICATION_DATA,$env:AVEVA_DESIGN_DFLTS,
 $env:APPDATA,$env:USERPROFILE,$env:LOCALAPPDATA){Assert-X5Environment $path}
if((Test-Path $Root) -or (Test-PathOverlap $Root $Project) -or (Test-PathOverlap $Root "$PSScriptRoot/../..") -or
 $Root -notmatch '^[D-Z]:\\[A-Za-z0-9_.\\-]+$'){throw 'Use a fresh scratch outside checkout and original'}
Assert-X5Outputs
Assert-X5Preflight $Preflight $InstallDir $Runner $Project $Bin
if(Get-ChildItem $Project -Recurse -Force -Attributes ReparsePoint |Select-Object -First 1){throw 'unexpected reparse point'}
$size=(Get-ChildItem $Project -Recurse -File -Force|Measure-Object Length -Sum).Sum
$needed=if($CompressedCopies){$size+1GB}else{$size*2+2GB}
if([IO.DriveInfo]::new($Root.Substring(0,3)).AvailableFreeSpace -lt $needed){throw 'insufficient space'}
$writer=Join-Path $Bin e3d-write.exe
$descriptor=Join-Path $Bin e3d-descriptor.exe
$native="$Root\native"
$io="$Root\writer"
$databases=@{design='AvevaMarineSample\ams000\ams8000_0001'}
$source="$Project\ams000\ams8000_0001"
$files=@($source,$writer,$descriptor,$Runner,"$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll","$PSScriptRoot\parity_exempt.tsv")
$inputs=Get-FileHash -LiteralPath $files
if((Get-ProjectLatestSession $descriptor $source) -ne 1214){throw 'unexpected base'}
Wait-ProjectDesignIdle $WaitForIdleSeconds
foreach($side in $native,$io){
 $copy="$side\AvevaMarineSample"
 if($CompressedCopies){
  & python -B "$PSScriptRoot/copy_project_compressed.py" $Project $copy
  if($LASTEXITCODE){throw 'Compressed copy failed'}
 }else{
  $null=New-Item -ItemType Directory -Path $copy
  robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP |Out-Null
  if($LASTEXITCODE -ge 8){throw 'copy failed'}
 }
 Assert-ProjectParityLiveEvars $copy $side AMS
 if((Get-FileHash "$side\$($databases.design)").Hash -cne $inputs[0].Hash){throw 'wrong DB copy'}
}
$inputs|Select-Object Path,Hash|ConvertTo-Json|Set-Content "$Root\inputs.json" -Encoding utf8NoBOM
function Invoke-ReadEdit([string]$Side,[string]$Label,[string[]]$Body){
 $marker='EQUIPMENT-'+[guid]::NewGuid().ToString('N')
 $macro=@('ONERROR CONTINUE','ALPHA LOG "@DIR@/attributes.log" OVER')
 foreach($line in $Body){$macro+=@($line,'handle any','  $P PML-ERR $!!error.text','endhandle')}
 $macro+=@(('$P '+$marker),'ALPHA LOG END','FINISH')
 Invoke-DemoPipeMacro $Side $Label $marker ($macro -join [Environment]::NewLine)
}
$design="$io\$($databases.design)"
$reference="$native\$($databases.design)"
$base=1214
$events=@()
foreach($round in 1..3){
 $start=Get-ProjectLatestSession $descriptor $design
 if($start -ne $base -or (Get-ProjectLatestSession $descriptor $reference) -ne $base){throw 'wrong start session'}
 $state="$Root\edit-$round"
 $null=New-Item -ItemType Directory -Path $state
 $x=200+100*$round
 if($round -eq 1){
  $ops=@(@{op='insert';owner='24384/47';noun='EQUI';id='eq';name='/EQ-ROUNDTRIP';at='first'},
   @{op='insert';owner='@eq';noun='BOX';name='/BOX-ROUNDTRIP';attrs=[ordered]@{XLEN='300';YLEN='400';ZLEN='500';POS='1000 2000 3000'}})
  $commands=@('=24384/47','NEW EQUI /EQ-ROUNDTRIP','NEW BOX /BOX-ROUNDTRIP','XLEN 300','YLEN 400','ZLEN 500','POS E 1000 N 2000 U 3000')
 }else{
  $ops=@(@{op='set';refno='/BOX-ROUNDTRIP';attrs=@{XLEN="$x"}})
  $commands=@('/BOX-ROUNDTRIP',"XLEN $x")
 }
 Invoke-ReadEdit $native "native-$round" ($commands+@('SAVEWORK'))
 $hist=& $descriptor sessions --db $reference | ConvertFrom-Json
 if($LASTEXITCODE){throw 'session listing'}
 $session=Get-ProjectParitySession $hist $reference $start -E3d
 [ordered]@{user=$session.user;comment=$session.comment;ops=$ops}|ConvertTo-Json -Depth 7|Set-Content "$state\ops.json" -Encoding utf8NoBOM
 $before=(Get-FileHash $design).Hash
 & $writer equipment-preview --db $design --ops "$state\ops.json" --schema $schema --state-dir $state > "$state\preview.json"
 if($LASTEXITCODE -or (Get-FileHash $design).Hash -ne $before){throw "preview failed at $round"}
 $plan=Read-V2Json "$state\preview.json"
 & $writer equipment-commit --db $design --plan $plan.plan > "$state\commit.json"
 if($LASTEXITCODE){throw "commit failed, inspect journal at $state"}
 $c=Read-V2Json "$state\commit.json"
 if($c.session -ne ($start+1) -or $c.session -ne $plan.changes.written -or
    $c.status -cne 'verified' -or $c.operation_id -cne $plan.operation_id -or
    (Get-FileHash -LiteralPath $c.backup).Hash -cne $before -or
    (Get-FileHash -LiteralPath $design).Hash -ine $c.sha256){throw 'commit did not match preview'}
 & $descriptor verify-recovery --db $design --journal $c.journal > "$state\verify.json"
 if($LASTEXITCODE){throw 'verification failed'}
 & $descriptor session-diff --input-a $reference --session-a $session.sesno --input-b $design --session-b $c.session --page0 --content --exempt-file "$PSScriptRoot\parity_exempt.tsv" > "$state\diff.json"
 $diffExit=$LASTEXITCODE
 $diff=Read-V2Json "$state\diff.json"
 Assert-ProjectParityInputs $diff $reference $design ($start+1)
 $null=Get-ProjectParityScopes $diff $diffExit
 if($round -eq 1){$eq=$c.changes.inserted[0].refno;$box=$c.changes.inserted[1].refno}
 foreach($side in $native,$io){
  $path="$side\$($databases.design)"
  $beforeEdit=Get-ProjectLatestSession $descriptor $path
  $name=Split-Path $side -Leaf
  & $descriptor extract --db $path --schema $schema --refno $box --session $c.session > "$state\$name-box.json"
  if($LASTEXITCODE){throw 'branch not readable'}
  $el=Read-V2Json "$state\$name-box.json"
  if((($el.attributes|Where-Object name -ceq POS).value -join ',') -cne '1000,2000,3000' -or
   ($el.attributes|Where-Object name -ceq YLEN).value -ne 400 -or ($el.attributes|Where-Object name -ceq ZLEN).value -ne 500 -or
   $el.noun_name -cne 'BOX' -or ($el.attributes|Where-Object name -ceq XLEN).value -ne $x -or
   ($el.attributes|Where-Object name -ceq NAME).value -cne '/BOX-ROUNDTRIP' -or
   $el.selected_session_number -ne $c.session){throw 'unexpected box'}
  Invoke-ReadEdit $side "resume-$round" @('/BOX-ROUNDTRIP','Q REFNO','Q XLEN','Q POS','Q OWNER',"/EQ-ROUNDTRIP","DESC 'EQUIPMENT-RESUME-$round'",'SAVEWORK')
  $afterEdit=Get-ProjectLatestSession $descriptor $path
  if($afterEdit -ne ($beforeEdit+1)){throw 'native save did not advance one session'}
  & $descriptor extract --db $path --schema $schema --refno $eq --session $afterEdit > "$state\$name-equipment.json"
  if($LASTEXITCODE){throw 'native resume verification failed'}
  $result=Read-V2Json "$state\$name-equipment.json"
  if(($result.attributes|Where-Object name -ceq DESC).value -cne "EQUIPMENT-RESUME-$round"){throw 'native save missing'}
 }
 $base=$start+2
 if(((Get-FileHash -LiteralPath $files).Hash -join ',') -cne ($inputs.Hash -join ',')){throw 'immutable inputs changed'}
 $events += [pscustomobject]@{round=$round;session=$c.session;resumed=$base;strict=$diffExit;box=$box;equipment=$eq;length=$x;scopes=$diff.summary.scopes}
 $events|ConvertTo-Json -AsArray -Depth 8|Set-Content "$Root\summary.json" -Encoding utf8NoBOM
 "Round $round readback=$base strict=$diffExit length=$x"
}
foreach($side in $native,$io){
 Invoke-ReadEdit $side 'reopen' @('/EQ-ROUNDTRIP','Q DESC','/BOX-ROUNDTRIP','Q REFNO','Q XLEN')
 if(!(Select-String -LiteralPath "$side\reopen\attributes.log" -SimpleMatch 'EQUIPMENT-RESUME-3' -Quiet)){throw 'final reopen failed'}
}
if(@($events|Where-Object strict -ne 0).Count){exit 1}
exit 0
