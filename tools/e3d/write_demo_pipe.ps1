param([Parameter(Mandatory)][string]$Project,[Parameter(Mandatory)][string]$Root,[Parameter(Mandatory)][string]$Bin)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
$Root=[IO.Path]::GetFullPath($Root)
$Project=(Resolve-Path $Project).Path
Assert-NoReparse $Root
Assert-NoReparse $Project
if((Test-Path $Root) -or (Test-PathOverlap $Root $Project)){throw 'Use a fresh private root'}
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
$copy="$Root/AvevaMarineSample"
$target="$copy/ams000/ams8000_0001"
$inputDb="$Project/ams000/ams8000_0001"
$hash=(Get-FileHash $inputDb).Hash
foreach($exe in "e3d-descriptor.exe","e3d-write.exe"){if(!(Test-Path -LiteralPath "$Bin/$exe" -PathType Leaf)){throw "Missing $exe"}}
$null=New-Item -ItemType Directory $copy
robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP|Out-Null
if($LASTEXITCODE -ge 8 -or (Get-FileHash $target).Hash -ne $hash){throw 'copy failed'}
Assert-ProjectParityLiveEvars $copy $Root AMS
$ops=@{ops=@(@{op='insert';owner='24384/47';noun='PIPE';id='p';attrs=@{NAME='/IO-DEMO-065';PSPE='=13245/838763';DELDSG='TRUE'}})}
$branch=(Get-Content "$PSScriptRoot/parity_cases/project/x5-v2/project.json" -Raw|ConvertFrom-Json).ops.ops[0]
$branch.owner='@p'
$branch.attrs.NAME='/IO-DEMO-065/B1'
$branch.attrs.HPOS='50000 50000 50000'
$branch.attrs.TPOS='54000 50000 50000'
$ops.ops+=$branch
$ops|ConvertTo-Json -Depth 12|Set-Content "$Root/pipe.ops.json"
$arguments=@('project-apply','--root',$Root,'--project','AMS','--mdb','/ALL','--schema',$schema,'--ops',"$Root/pipe.ops.json")
foreach($phase in 'preview','commit'){
 $extra=@(); if($phase -eq 'preview'){ $extra+= '--dry-run' }
 $file="$Root/$phase.json"
 & "$Bin/e3d-write.exe" @arguments --report $file @extra
 if($LASTEXITCODE){throw "Inspect $file before any further write"}
 $result=Get-Content $file -Raw|ConvertFrom-Json
 if($result.error -or $result.dry_run -ne ($phase -eq 'preview') -or [IO.Path]::GetFullPath($result.primary_path) -ne [IO.Path]::GetFullPath($target)){throw 'wrong result'}
 if($phase -eq 'preview' -and (Get-FileHash $target).Hash -ne $hash){throw 'preview changed bytes'}
}
foreach($item in $result.ops){
 & "$Bin/e3d-descriptor.exe" extract --db $target --schema $schema --refno $item.refno > "$Root/$($item.noun).json"
 if($LASTEXITCODE){throw 'extract'}
}
if((Get-FileHash $inputDb).Hash -ne $hash){throw 'source changed'}
@('/IO-DEMO-065','ADD CE','LIMITS CE','Q NAME')|Set-Content "$Root/show.mac" -Encoding ascii
