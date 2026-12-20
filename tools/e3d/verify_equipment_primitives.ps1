# Exercise all supported primitives with the guarded CLI and native TTY after
# the three-cycle BOX gate. Never create or overwrite an existing trial.
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$Project,
 [Parameter(Mandatory)][string]$Root,
 [Parameter(Mandatory)][string]$Bin,
 [Parameter(Mandatory)][string]$Runner,
 [Parameter(Mandatory)][string]$InstallDir,
 [Parameter(Mandatory)][string]$Preflight,
 [switch]$Extended,
 [ValidateRange(0,3600)][int]$WaitForIdleSeconds=30
)
$ErrorActionPreference='Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber)");exit 2 }
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
$Root=(Resolve-Path -LiteralPath $Root).Path
$Project=(Resolve-Path -LiteralPath $Project).Path
$Bin=(Resolve-Path -LiteralPath $Bin).Path
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
$design='AvevaMarineSample\ams000\ams8000_0001'
$databases=@{design=$design}
$io="$Root\writer"
$native="$Root\native"
$writer="$Bin\e3d-write.exe"
$desc="$Bin\e3d-descriptor.exe"
foreach($path in $Root,$Project,$Bin,$Runner,$InstallDir,$Preflight,$env:TEMP,$env:TMP,$env:TMPDIR,
 $env:AVEVA_DESIGN_USER,$env:AVEVA_DESIGN_WORK,$env:AVEVA_APPLICATION_DATA,$env:AVEVA_DESIGN_DFLTS,
 $env:APPDATA,$env:USERPROFILE,$env:LOCALAPPDATA){Assert-X5Environment $path}
if((Test-PathOverlap $Root $Project) -or (Test-PathOverlap $Root "$PSScriptRoot/../..") -or
 (Test-Path "$Root\primitives") -or $Root -notmatch '^[D-Z]:\\[A-Za-z0-9_.\\-]+$'){throw 'Expected unextended equipment acceptance pair'}
Assert-X5Outputs
Assert-X5Preflight $Preflight $InstallDir $Runner $Project $Bin
$prior=Read-V2Json "$Root\summary.json"
if($prior.Count -ne 3){throw 'No confirmed BOX baseline'}
foreach($index in 0..2){
 $row=$prior[$index]
 if($row.round -ne ($index+1) -or $row.session -ne (1215+2*$index) -or $row.resumed -ne (1216+2*$index) -or
    $row.strict -ne 0 -or $row.length -ne (300+100*$index)){throw 'Unverified BOX round'}
}
if($Extended){
 $verifier=Join-Path $PSScriptRoot 'verify_primitive_evidence.py'
 Assert-NoReparse $verifier
 if(!(Test-Path -LiteralPath $verifier -PathType Leaf)){throw 'Missing primitive verifier'}
 $python=(Get-Command python.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
 & $python -B -c "import sys; sys.exit(int(sys.version_info < (3, 11)))"
 if($LASTEXITCODE){throw 'Python 3.11 or later is required'}
}
$inputs=@(Get-FileHash -LiteralPath @("$Project\ams000\ams8000_0001",$writer,$desc,$Runner,"$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll","$PSScriptRoot\parity_exempt.tsv"))
foreach($side in $native,$io){
 Assert-ProjectParityLiveEvars "$side\AvevaMarineSample" $side AMS
 Assert-NoReparse "$side\$design"
 if((Get-ProjectLatestSession $desc "$side\$design") -ne 1220 -or
    (Get-ChildItem -LiteralPath "$side\AvevaMarineSample" -Force -Recurse -Attributes ReparsePoint|Select-Object -First 1)){throw 'Unexpected input project'}
}
# The extended verifier checks the latest common ancestor of both databases.
# Two independent BOX runs can end at 1220 with different session histories.
if($Extended){
 $left=(Get-FileHash -LiteralPath "$native\$design").Hash
 $right=(Get-FileHash -LiteralPath "$io\$design").Hash
 if($left -cne $right){throw 'Both extended trials must start from the same verified session 1220 backup. Prepare a fresh pair before any native edits.'}
}
$save="$Root\primitives"
$null=New-Item -ItemType Directory -Path $save
$inputs|Select-Object Path,Hash|ConvertTo-Json|Set-Content "$save\inputs.json" -Encoding utf8NoBOM
$shapes=[ordered]@{
 BOX=[ordered]@{XLEN='40';YLEN='30';ZLEN='50'}
 CYLI=[ordered]@{DIAM='40';HEIG='60'}
 CONE=[ordered]@{DBOT='60';DTOP='40';HEIG='80'}
 DISH=[ordered]@{DIAM='80';HEIG='40';RADI='10'}
 SNOU=[ordered]@{DBOT='60';DTOP='40';HEIG='80';XOFF='5';YOFF='10'}
 PYRA=[ordered]@{XBOT='80';YBOT='60';XTOP='20';YTOP='10';HEIG='90';XOFF='5';YOFF='3'}
 CTOR=[ordered]@{RINS='50';ROUT='100';ANGL='90'}
 RTOR=[ordered]@{RINS='50';ROUT='100';ANGL='90';HEIG='30'}
}
$rootDb="$io\$design"
$reference="$native\$design"
$results=@()
$ids=@{}
function Invoke-EquipmentMacro([string]$Side,[string]$Name,[string[]]$Commands){
 $marker='PRIMITIVES-'+[guid]::NewGuid().ToString('N')
 $lines=@('ONERROR CONTINUE','ALPHA LOG "@DIR@/attributes.log" OVER')
 foreach($line in $Commands){$lines+=@($line,'handle any','  $P PML-ERR $!!error.text','endhandle')}
 $lines+=@(('$P '+$marker),'ALPHA LOG END','FINISH')
 Invoke-DemoPipeMacro $Side $Name $marker ($lines -join [Environment]::NewLine)
}
$resize=[ordered]@{BOX=@{XLEN='55'};CYLI=@{DIAM='52'};CONE=@{DBOT='70'};DISH=@{DIAM='90'};
 SNOU=@{HEIG='92'};PYRA=@{XBOT='96'};CTOR=@{ROUT='120'};RTOR=@{HEIG='48'}}
$steps=if($Extended){'create','resize','rotate','position','remove'}else{'create','position','remove'}
$saved=@{}
foreach($step in $steps){
 $work="$save\$step"
 $null=New-Item -ItemType Directory -Path $work
 $before=Get-ProjectLatestSession $desc $rootDb
 if((Get-ProjectLatestSession $desc $reference) -ne $before){throw 'Different next sessions'}
 # Reserve space for preview, backups and the remaining saves before either side advances.
 $remaining = $steps.Count - $results.Count
 $free = [IO.DriveInfo]::new($Root.Substring(0,3)).AvailableFreeSpace
 if($free -lt (([long](Get-Item -LiteralPath $rootDb).Length * ($remaining+1)) + 256MB)){
  throw "Insufficient space before $step on either copy"
 }
 $cmds=@()
 $ops=@()
 if($step -eq 'create'){
  $cmds+=@('/EQ-ROUNDTRIP','NEW SUBE /PRIM-GROUP')
  $ops+=@{op='insert';owner='/EQ-ROUNDTRIP';noun='SUBE';name='/PRIM-GROUP';id='group';at='first'}
 }
 $i=0
 foreach($type in $shapes.Keys){
  $label="/PRIM-$type"
  if($step -eq 'create'){
   $cmds+="NEW $type $label"
   $spec=$shapes[$type]
   foreach($name in $spec.Keys){$cmds+="$name $($spec[$name])"}
   $ops+=@{op='insert';noun=$type;owner='@group';name=$label;attrs=$spec}
  }elseif($step -eq 'resize'){
   $attr=$resize[$type]
   foreach($key in $attr.Keys){$cmds+=@($label,"$key $($attr[$key])")}
   $ops+=@{op='set';refno=$label;attrs=$attr}
  }elseif($step -eq 'rotate'){
   $cmds+=@($label,'ORI Y IS W AND Z IS U')
   $ops+=@{op='set';refno=$label;attrs=@{ORI='0 0 90'}}
  }elseif($step -eq 'position'){
   $pos=($i+1)*300
   $cmds+=@($label,"POS E $pos N 100 U 100")
   $ops+=@{op='set';refno=$label;attrs=@{POS="$pos 100 100"}}
  }else{
   $cmds+=@($label,"DELETE $type")
   $ops+=@{op='delete';refno=$label}
  }
  $i++
 }
 $cmds+='SAVEWORK'
 Invoke-EquipmentMacro $native "primitives-$step" $cmds
 $history=& $desc sessions --db $reference|ConvertFrom-Json
 if($LASTEXITCODE){throw 'no history'}
 $session=Get-ProjectParitySession $history $reference $before -E3d
 [ordered]@{user=$session.user;comment=$session.comment;ops=$ops}|ConvertTo-Json -Depth 9|Set-Content "$work\ops.json" -Encoding utf8NoBOM
 $hash=(Get-FileHash $rootDb).Hash
 & $writer equipment-preview --schema $schema --db $rootDb --ops "$work\ops.json" --state-dir $work > "$work\preview.json"
 if($LASTEXITCODE -or (Get-FileHash $rootDb).Hash -cne $hash){throw 'bad preview'}
 $p=Read-V2Json "$work\preview.json"
 & $writer equipment-commit --db $rootDb --plan $p.plan > "$work\commit.json"
 if($LASTEXITCODE){throw 'commit failed, check journal'}
 $c=Read-V2Json "$work\commit.json"
 if($c.session -ne $session.sesno -or $c.status -cne 'verified' -or (Get-FileHash -LiteralPath $c.backup).Hash -cne $hash){throw 'backup or session mismatch'}
 & $desc verify-recovery --db $rootDb --journal $c.journal > "$work\verified.json"
 if($LASTEXITCODE){throw 'readback failed'}
 & $desc session-diff --input-a $reference --session-a $session.sesno --input-b $rootDb --session-b $c.session --content --page0 --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$work\diff.json"
 $strict=$LASTEXITCODE
 $diff=Read-V2Json "$work\diff.json"
 Assert-ProjectParityInputs $diff $reference $rootDb $c.session
 $null=Get-ProjectParityScopes $diff $strict
 $queries=@('/PRIM-GROUP','Q MEM')
 $i=0
 foreach($type in $shapes.Keys){
  if($step -eq 'create'){$ids[$type]=$c.changes.inserted[$i+1].refno}
  if($step -ne 'remove'){$queries+=@("/PRIM-$type",'Q TYPE','Q POS','Q REFNO')}
  foreach($side in $io,$native){
   $tag=Split-Path $side -Leaf
   $out="$work\$tag-$type.json"
   & $desc extract --db "$side\$design" --schema $schema --refno $ids[$type] --session $c.session > $out 2> "$work\$tag-$type.err"
   if($step -eq 'remove'){
    if($LASTEXITCODE -ne 2 -or (Get-Content "$work\$tag-$type.err" -Raw) -notmatch 'not found|absent|not indexed|no element|不存在|not present|missing'){throw "deletion not confirmed for $type"}
   }else{
    if($LASTEXITCODE){throw "missing $type"}
    $record=Read-V2Json $out
    if($record.selected_session_number -ne $c.session -or $record.noun_name -cne $type -or
       ($record.attributes|Where-Object name -ceq NAME).value -cne "/PRIM-$type"){throw 'unexpected primitive'}
    if($Extended -and $step -ne 'create'){
     foreach($key in $resize[$type].Keys){
      $actual=@($record.attributes|Where-Object name -ceq $key)
      if($actual.Count -ne 1 -or $actual[0].value -ne [double]$resize[$type][$key]){throw "bad dimension $type $key"}
     }
     if($step -in 'rotate','position'){
      $ori=($record.attributes|Where-Object name -ceq ORI).value
      if($ori.Count -ne 3 -or [math]::Abs($ori[0]) -gt 0.00001 -or [math]::Abs($ori[1]) -gt 0.00001 -or [math]::Abs($ori[2]-90) -gt 0.00001){throw "bad rotation $type $ori"}
     }
    }
    if($step -eq 'position' -and (($record.attributes|Where-Object name -ceq POS).value -join ',') -cne "$(($i+1)*300),100,100"){throw "bad position $type"}
   }
  }
  $i++
 }
 $queries+=@('/PRIM-GROUP',"DESC 'CHECK-$step'",'SAVEWORK')
 foreach($side in $io,$native){
  Invoke-EquipmentMacro $side "primitives-resume-$step" $queries
  if((Get-ProjectLatestSession $desc "$side\$design") -ne ($c.session+1)){throw 'native edit did not save'}
 }
 $saved[$step]=$c.session
 $results+=[pscustomobject]@{step=$step;strict=$strict;session=$c.session;resumed=$c.session+1;objects=8;scopes=$diff.summary.scopes}
 $results|ConvertTo-Json -AsArray -Depth 7|Set-Content "$save\results.json" -Encoding utf8NoBOM
 "step=$step strict=$strict verified=$($c.session)"
}
if($Extended){
 $historyPath="$save\history"
 $null=New-Item -ItemType Directory -Path $historyPath
 foreach($side in $io,$native){
  $tag=Split-Path $side -Leaf
  $last=Get-ProjectLatestSession $desc "$side\$design"
  $beforeHash=(Get-FileHash -LiteralPath "$side\$design").Hash
  foreach($step in 'create','resize','rotate','position'){
   foreach($type in $shapes.Keys){
    $expected=Read-V2Json "$save\$step\$tag-$type.json"
    $dest="$historyPath\$tag-$step-$type.json"
    & $desc extract --db "$side\$design" --schema $schema --refno $ids[$type] --session $saved[$step] > $dest
    if($LASTEXITCODE){throw "history missing $step $tag $type"}
    $actual=Read-V2Json $dest
    if($actual.selected_session_number -ne $saved[$step] -or $actual.refno.display -cne $ids[$type] -or $actual.noun_name -cne $type){throw 'history identity'}
    foreach($key in @('POS','ORI','NAME')+@($shapes[$type].Keys)){
     $a=@($actual.attributes|Where-Object name -ceq $key)
     $b=@($expected.attributes|Where-Object name -ceq $key)
     if($a.Count -ne 1 -or $b.Count -ne 1 -or (ConvertTo-Json $a[0].value -Compress) -cne (ConvertTo-Json $b[0].value -Compress)){throw "history mismatch $step $tag $type $key"}
    }
   }
  }
  if($last -ne ($saved['remove']+1) -or $beforeHash -cne (Get-FileHash -LiteralPath "$side\$design").Hash){throw 'history read changed database'}
 }
 if(@(Get-ChildItem $historyPath -Filter '*.json').Count -ne 64){throw 'missing history output'}
 & $python -B $verifier $Root --capture $desc --schema $schema > "$save\audit.json"
 $auditExit=$LASTEXITCODE
 if($auditExit -notin 0,1){throw 'Incomplete primitive evidence'}
 $audit=Read-V2Json "$save\audit.json"
 $passCount=@($results | Where-Object strict -eq 0).Count
 if($audit.strict -ne $passCount -or $audit.total -ne 5 -or $audit.historical -ne 64 -or
    $audit.latest -ne 1230 -or (($auditExit -eq 0) -ne ($passCount -eq 5))){throw 'Inconsistent primitive audit'}
 "PASS 64 historical element reads from two final files"
}
if(((Get-FileHash -LiteralPath $inputs.Path).Hash -join ' ') -cne ($inputs.Hash -join ' ')){throw 'input changed'}
if(@($results|Where-Object strict -ne 0).Count){exit 1}
exit 0
