# Two independent AMS copies. Use only with a separate guarded TTY launcher.
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$Source,
 [Parameter(Mandatory)][string]$Project,
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][string]$Bin,
 [Parameter(Mandatory)][string]$Runner,
 [Parameter(Mandatory)][string]$InstallDir,
 [Parameter(Mandatory)][string]$Preflight,
 [Parameter(Mandatory)][switch]$IsolatedCrashReporting,
 # Only after all eight comparisons, with the writer's last export still absent.
 [switch]$FinishReadback,
 [ValidatePattern('^[0-9a-f]{64}$')][string]$FirstSaveSha256,
 [ValidateRange(0,3600)][int]$WaitForIdleSeconds=180
)
$ErrorActionPreference='Stop'
trap { [Console]::Error.WriteLine("UNJUDGED at line $($_.InvocationInfo.ScriptLineNumber) $($_.Exception.Message)");exit 2 }
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
if([bool]$FinishReadback -ne [bool]$FirstSaveSha256){
 throw 'For -FinishReadback supply the original independent -FirstSaveSha256, only on resume'
}
$Root=[IO.Path]::GetFullPath($Root)
$source=(Resolve-Path -LiteralPath $Source).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
$native="$Root\native"
$io="$Root\writer"
$desc="$Bin\e3d-descriptor.exe"
$writer="$Bin\e3d-write.exe"
$databases=@{design='AvevaMarineSample\ams000\ams8000_0001';peer='AvevaMarineSample\ams000\ams7997_0001'}
$invariant=[Globalization.CultureInfo]::InvariantCulture
if(!$IsolatedCrashReporting -or ((Test-Path -LiteralPath $Root) -ne [bool]$FinishReadback) -or
 $Root -notmatch '^[D-Z]:\\[a-zA-Z0-9_\\.-]+$' -or
 !(Test-Path -LiteralPath (Split-Path $Root -Parent) -PathType Container)){throw 'expected fresh scratch or an explicit interrupted readback and guarded launcher'}
foreach($d in $Project,$source,$Bin,$Runner,$InstallDir,$Preflight,$schema){
 Assert-X5Environment $d
 if(Test-PathOverlap $Root $d){throw 'overlapping scratch'}
}
if(Test-PathOverlap $Root "$PSScriptRoot/../.."){throw 'scratch inside checkout'}
Assert-X5Outputs
Assert-X5Environment $Root
$checkedRuntime=New-DemoRuntimeCheck $Preflight $Project $InstallDir $Runner $Bin
Assert-ProjectParityLiveEvars "$source\AvevaMarineSample" $source AMS
if(Get-ChildItem -LiteralPath $source -Force -Recurse -Attributes ReparsePoint |Select-Object -First 1){throw 'unexpected reparse point'}
$all=@(Get-ChildItem -File -Recurse -Force -LiteralPath $source)
$size=($all |Measure-Object Length -Sum).Sum
function Test-MoveFree([long]$Need){
 if([IO.DriveInfo]::new($Root.Substring(0,3)).AvailableFreeSpace -lt $Need+5GB){throw 'less than 5 GiB after operation'}
}
if($FinishReadback){
 Test-MoveFree 128MB
 Assert-NoReparse $Root
 if(!(Test-Path -LiteralPath "$native\export-3\map-26736.json" -PathType Leaf) -or
    (Test-Path -LiteralPath "$io\export-3") -or
    (Get-ChildItem -LiteralPath $Root -Force -Recurse -Attributes ReparsePoint |Select-Object -First 1)){
  throw 'Expected an interrupted last readback with no writer export directory'
 }
 foreach($side in $native,$io){
  Assert-ProjectParityLiveEvars "$side\AvevaMarineSample" $side AMS
  foreach($rel in $databases.Values){Assert-NoReparse "$side\$rel"}
  if(Get-ChildItem -LiteralPath $side -Recurse -Force -File |Where-Object {
     $_.Name -like 'historical-*.json' -or $_.Name -like '*.e3dio-pending' -or $_.LinkType -eq 'HardLink'
  }|Select-Object -First 1){throw 'Unexpected history, pending edit or linked file'}
 }
}else{
 Test-MoveFree ($size*2+1GB)
 Wait-ProjectDesignIdle $WaitForIdleSeconds
 $null=New-Item -ItemType Directory -Path $Root
}
$preflightPins=[ordered]@{}
foreach($file in $checkedRuntime.Files){
 $preflightPins[[IO.Path]::GetFileName($file)]=(Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()
}
if($FinishReadback){
 $savedPreflight=Read-X5PreflightJson "$Root\preflight-sha256.json"
 if(@($savedPreflight.PSObject.Properties).Count -ne $preflightPins.Count){throw 'Incomplete move preflight'}
 foreach($name in $preflightPins.Keys){
  if($savedPreflight.$name -cne $preflightPins[$name]){throw 'Changed move preflight'}
 }
}else{
 $preflightPins|ConvertTo-Json|Set-Content "$Root\preflight-sha256.json" -Encoding utf8NoBOM
}
$hashes=Get-FileHash -LiteralPath $all.FullName
$fixed=@($writer,$desc,$Runner,"$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll","$PSScriptRoot\parity_exempt.tsv","$PSScriptRoot\equipment_export.mac")
$pins=Get-FileHash -LiteralPath $fixed
if($FinishReadback){
 # Never use paths from evidence as input files.
 foreach($entry in 'inputs','pins'){
  $actual=if($entry -eq 'pins'){$pins}else{$hashes}
  $saved=Read-V2Json "$Root\$entry.json"
  if($actual.Count -ne $saved.Count -or (Compare-Object $actual $saved -Property Path,Hash)){
   throw "Changed $entry since the interrupted capture"
  }
 }
}else{
 $hashes|Select-Object Path,Hash|ConvertTo-Json|Set-Content "$Root\inputs.json" -Encoding utf8NoBOM
 $pins|Select-Object Path,Hash|ConvertTo-Json|Set-Content "$Root\pins.json" -Encoding utf8NoBOM
}
function Assert-MoveRuntime([string]$folder) {
 if(((Get-FileHash -LiteralPath $fixed).Hash -join ',') -cne ($pins.Hash -join ',')){throw 'runtime changed'}
 Assert-DemoRuntimeCheck $checkedRuntime $InstallDir $Runner $folder
}
Assert-MoveRuntime
function Get-MoveSession([string]$Path){
 $v=& $desc sessions --db $Path |ConvertFrom-Json
 if($LASTEXITCODE -or !$v.sessions -or $v.sessions[0].sesno -ne $v.newest){throw 'invalid session list'}
 $v.sessions[0]
}
function Invoke-MoveMacro([string]$side,[string]$label,[string[]]$commands){
 Test-MoveFree 128MB
 $marker='MOVE-'+[guid]::NewGuid().ToString('N')
 $macro=@('ONERROR CONTINUE','ALPHA LOG "@DIR@/attributes.log" OVER','PREC 6 DP')
 foreach($line in $commands){$macro+=@($line,'handle any','  $P PML-ERR $!!error.text','endhandle')}
 $macro+=@(('$P '+$marker),'ALPHA LOG END','FINISH')
 Invoke-DemoPipeMacro $side $label $marker ($macro -join [Environment]::NewLine) -CheckedRuntime $checkedRuntime
 Assert-MoveRuntime "$side\$label"
}
function Get-MoveCommands([int]$lift,[string]$note){
 $eq=(5111-$lift).ToString($invariant)
 $z=([decimal]::Parse('3966.8',$invariant)-$lift).ToString('F1',$invariant)
 $lines=@('=24381/57737',"POS E 596.16 S 9475.14 D $eq")
 if($note){$lines+="DESC '$note'"}
 $lines+=@('/IO-EQUIP-065/B1',"TPOS E 3114.392535356683 S 13150.270902140908 D $z")
 if($note){$lines+="DESC '$note'"}
 $lines+=@('/IO-EQUIP-065/B1/E4',"POS E 7528.578337 S 12872.553871 D $z",'SAVEWORK',
        '=24381/57737','Q POS','Q DESC','/IO-EQUIP-065/B1','Q TPOS','Q DESC')
 $lines
}
function Save-MoveExport([string]$side,[int]$i){
 $folder="$side\export-$i"
 $db="$side\$($databases.design)"
 $peer="$side\$($databases.peer)"
 $start=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
 Test-MoveFree 128MB
 Invoke-DemoPipeMacro $side "export-$i" 'PIPE-EXPORTED' (Get-Content "$PSScriptRoot\equipment_export.mac" -Raw) -CheckedRuntime $checkedRuntime
 Assert-MoveRuntime $folder
 $after=@(Get-DemoDatabaseState $db;Get-DemoDatabaseState $peer)
 @{before=$start;after=$after}|ConvertTo-Json -Depth 6|Set-Content "$folder\states.json" -Encoding utf8NoBOM
 foreach($k in 0,1){
  if($start[$k].sha256_except_expng -ne $after[$k].sha256_except_expng -or
     $start[$k].expng -gt $after[$k].expng){throw 'export altered DB content'}
 }
 $lines=@(Get-Content "$folder\check.log")
 if($lines[-1] -cne 'CHECK-DONE' -or @($lines -match 'NO DATA INCONSISTENCIES').Count -ne 3 -or
    $lines -match 'PML-ERR|^\s*\(\d+,\d+\)|\b[DE][0-9]{3}\b'){throw 'CHECK CE failed'}
 $cat=@()
 foreach($n in 7000,6890,5052,5053,7351,5054){$cat+=@('--catalogue',("$side\AvevaMarineSample\ams000\ams" + $n + '_0001'))}
 & $desc spamap-check --input $db --schema $schema --refno 24384/26732 --rules confirmed @cat > "$folder\spatial.json"
 if($LASTEXITCODE){throw 'SPAMAP check failed'}
 Assert-ProjectSpamap (Read-V2Json "$folder\spatial.json") $db '24384/26732' (1216+$i) 5
 foreach($rid in 57737,57738,57798,57801,57820,57710,26732,26736){
  $a=if($rid -gt 50000){@($peer,"24381/$rid",(525+$i))}else{@($db,"24384/$rid",(1216+$i))}
  & $desc extract --db $a[0] --schema $schema --refno $a[1] --session $a[2] > "$folder\$rid.json"
  if($LASTEXITCODE){throw "extract failed $rid"}
  Assert-V2ExtractSession (Read-V2Json "$folder\$rid.json") $a[2]
  & $desc spamap --db $a[0] --refno $a[1] > "$folder\map-$rid.json"
  if($LASTEXITCODE){throw "map failed $rid"}
 }
}
$pre=@{design=1215;peer=524}
foreach($key in $databases.Keys){
 $f="$source\$($databases[$key])"
 if((Get-ProjectLatestSession $desc $f) -ne $pre[$key]){throw "wrong base session $key"}
}
function Confirm-MoveFirstSave([string]$Digest, [switch]$BeforeExport) {
 if($Digest -cnotmatch '^[0-9a-f]{64}$' -or
     (Read-X5PreflightJson "$Root\first-save-pin.json").sha256 -cne $Digest){throw 'Missing or changed first-save digest'}
 $extra = @()
 if($BeforeExport){$extra += '--before-export'}
 & python -s -B "$PSScriptRoot\move_first_save.py" verify $Root --sha256 $Digest @extra | Out-Null
 if($LASTEXITCODE){throw 'Unverified first-save archive. Preserve both copies.'}
}
function Assert-MoveReadback {
 $events=Read-V2Json "$Root\events.json"
 $commit=Read-V2Json "$Root\commit.json"
 $receipt=Read-V2Json "$Root\recovery.json"
 $plan=Read-V2Json "$Root\preview.json"
 if($events.Count -ne 8 -or $commit.status -cne 'verified' -or $receipt.status -cne 'verified' -or
  $receipt.finalised -ne $true -or $receipt.operation_id -cne $commit.operation_id -or
  $plan.operation_id -cne $commit.operation_id -or $plan.status -cne 'previewed' -or
  $plan.equipment -cne '24381/57737' -or ($plan.delta_mm -join ',') -cne '0,0,50'){
  throw 'Missing completed publication or comparison evidence'
 }
 foreach($key in $databases.Keys){
  $rel=$databases[$key]
  foreach($i in 0..3){
   $event=@($events|Where-Object {$_.db -ceq $key -and $_.round -eq $i})
   $expected=$pre[$key]+1+$i
   if($event.Count -ne 1 -or $event[0].session -ne $expected){throw 'Incomplete comparison sequence'}
   $diff=Read-V2Json "$Root\$key-$i.json"
   Assert-ProjectParityInputs $diff "$native\$rel" "$io\$rel" $expected
   $null=Get-ProjectParityScopes $diff $event[0].strict
  }
  foreach($name in 'native','writer'){
   $path="$Root\$name\$rel"
   $observed=Get-MoveSession $path
   $expectedSession=$event[0].$name
   foreach($field in 'sesno','page','previous_page','end_page','index_root','user','comment'){
    if($observed.$field -cne $expectedSession.$field){throw "Changed $name $key $field"}
   }
   if($observed.sesno -ne $expected){throw "Unexpected latest session $name $key"}
  }
 }
 foreach($i in 0..3){
  Assert-MoveRuntime "$native\move-$i"
  Assert-MoveRuntime "$native\export-$i"
  if($i -gt 0){Assert-MoveRuntime "$io\move-$i"}
  if($i -lt 3){Assert-MoveRuntime "$io\export-$i"}
 }
}
if($FinishReadback){
 Wait-ProjectDesignIdle $WaitForIdleSeconds
 Assert-MoveReadback
 $events=Read-V2Json "$Root\events.json"
 $firstSaveHash=$FirstSaveSha256
 Confirm-MoveFirstSave $firstSaveHash
 Save-MoveExport $io 3
 Write-Output 'Completed only the missing final export. No edit or SAVEWORK was issued.'
}else{
 & python -B "$PSScriptRoot\copy_project_compressed.py" "$source\AvevaMarineSample" "$native\AvevaMarineSample"
 if($LASTEXITCODE){throw 'failed to create independent native reference'}
 foreach($rel in $databases.Values){
  if((Get-FileHash "$source\$rel").Hash -cne (Get-FileHash "$native\$rel").Hash){throw 'initial DB mismatch'}
 }
 Invoke-MoveMacro $native 'move-0' (Get-MoveCommands 50 '')
 $session=Get-MoveSession "$native\$($databases.peer)"
 if($session.sesno -ne 525 -or (Get-MoveSession "$native\$($databases.design)").sesno -ne 1216){
  throw 'Expected both original first SAVEWORK sessions'
 }
 # Capture before any other TTY can change EXPNG, the tail or CLAIM.
 $firstSaveHash=& python -s -B "$PSScriptRoot\move_first_save.py" capture $Root
 if($LASTEXITCODE -or $firstSaveHash -isnot [string] -or $firstSaveHash -cnotmatch '^[a-f0-9]{64}$'){
  throw 'No verified original pair. Stop before export or continuation.'
 }
 [ordered]@{sha256=$firstSaveHash}|ConvertTo-Json|Set-Content "$Root\first-save-pin.json" -Encoding utf8NoBOM
 Write-Output "Retain independently before continuing. First SAVEWORK SHA-256 $firstSaveHash"
 & $writer project-move-preview --root $source --project AMS --mdb /ALL --target 24381/57737 --delta-mm '0 0 50' --schema $schema --state-dir "$Root\state" --user $session.user --comment $session.comment > "$Root\preview.json"
 if($LASTEXITCODE){throw 'preview failed'}
 $p=Read-V2Json "$Root\preview.json"
 if($p.in_place -or $p.databases.Count -ne 2){throw 'not the connected two-DB plan'}
 Test-MoveFree ($size+512MB)
 & $writer project-move-copy --root $source --plan $p.plan --output $io > "$Root\commit.json"
 if($LASTEXITCODE){throw 'copy did not complete; inspect journal'}
 $c=Read-V2Json "$Root\commit.json"
 & $desc verify-recovery --root $io --journal $c.journal --schema $schema > "$Root\recovery.json"
 if($LASTEXITCODE){throw 'recovery verification failed'}
 $events=@()
 foreach($i in 0..3){
  $lift=@(50,100,25,0)[$i]
  if($i -gt 0){
   Confirm-MoveFirstSave $firstSaveHash
   foreach($side in $native,$io){Invoke-MoveMacro $side "move-$i" (Get-MoveCommands $lift "MOVE-CONTINUE-$i")}
  }
  foreach($key in $databases.Keys){
   $rel=$databases[$key]
   $a="$native\$rel"
   $b="$io\$rel"
   $ses=$pre[$key]+1+$i
   $left=Get-MoveSession $a
   $right=Get-MoveSession $b
   if($left.sesno -ne $ses -or $right.sesno -ne $ses){throw "unexpected $key session $ses"}
   & $desc session-diff --input-a $a --input-b $b --session-a $ses --session-b $ses --page0 --content --exempt-file "$PSScriptRoot\parity_exempt.tsv" > "$Root\$key-$i.json"
   $rc=$LASTEXITCODE
   $d=Read-V2Json "$Root\$key-$i.json"
   Assert-ProjectParityInputs $d $a $b $ses
   $null=Get-ProjectParityScopes $d $rc
   $event=[ordered]@{round=$i;lift=$lift;db=$key;session=$ses;strict=$rc;native=$left;writer=$right}
   if($i -eq 0){$event['first_save_sha256']=$firstSaveHash}
   $events+=$event
   Write-Output "round=$i lift=$lift db=$key session=$ses strict=$rc"
  }
  $events|ConvertTo-Json -AsArray -Depth 10|Set-Content "$Root\events.json" -Encoding utf8NoBOM
  if($i -eq 0){Confirm-MoveFirstSave $firstSaveHash -BeforeExport}
  foreach($side in $native,$io){Save-MoveExport $side $i}
 }
}
foreach($side in $native,$io){
 foreach($i in 0..2){
  foreach($rid in 57737,57801,26732,26736){
   $a=if($rid -gt 50000){@("$side\$($databases.peer)","24381/$rid",(525+$i))}else{@("$side\$($databases.design)","24384/$rid",(1216+$i))}
   & $desc extract --db $a[0] --schema $schema --refno $a[1] --session $a[2] > "$side\export-$i\historical-$rid.json"
   if($LASTEXITCODE){throw 'history failed'}
   Assert-V2ExtractSession (Read-V2Json "$side\export-$i\historical-$rid.json") $a[2]
  }
 }
}
Confirm-MoveFirstSave $firstSaveHash
$afterFiles=@(Get-ChildItem -File -Recurse -Force -LiteralPath $source)
if($afterFiles.Count -ne $all.Count -or ((Get-FileHash -LiteralPath $all.FullName).Hash -join ',') -cne ($hashes.Hash -join ',')){throw 'source changed'}
if($FinishReadback){
 [ordered]@{mode='finish-readback';export='writer/export-3';saved=$false;history=24}|
  ConvertTo-Json|Set-Content "$Root\readback-completion.json" -Encoding utf8NoBOM
}
if(@($events|Where-Object strict -ne 0).Count){exit 1}
exit 0
