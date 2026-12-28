# Run a non-editing TTY macro against a fresh private copy before any X5 comparisons.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$Scratch,
    [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][switch]$IsolatedCrashReporting,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=0
)
$ErrorActionPreference='Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message)"); exit 2 }
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
Assert-X5Outputs
$Scratch=[IO.Path]::GetFullPath($Scratch)
$Project=(Resolve-Path -LiteralPath $Project).ProviderPath
$Bin=(Resolve-Path -LiteralPath $Bin).ProviderPath
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).ProviderPath
$Runner=(Resolve-Path -LiteralPath $Runner).ProviderPath
if(!$IsolatedCrashReporting -or (Test-Path -LiteralPath $Scratch) -or
    (Test-PathOverlap $Scratch $Project) -or (Test-PathOverlap $Scratch "$PSScriptRoot/../..") -or
    $Scratch -notmatch '^[D-Z]:\\[A-Za-z0-9_.\\-]+$'){throw 'Expected a fresh isolated non-system location and a guarded launcher'}
foreach($d in $Scratch,$Project,$Bin,$InstallDir,$Runner,$env:TEMP,$env:TMP,$env:TMPDIR,
    $env:USERPROFILE,$env:LOCALAPPDATA,$env:APPDATA,$env:AVEVA_DESIGN_USER,$env:AVEVA_DESIGN_WORK,
    $env:AVEVA_DESIGN_DFLTS,$env:AVEVA_APPLICATION_DATA){
    if(!$d -or $d -notmatch '^[D-Z]:\\' -or (Get-PSDrive $d[0]).DisplayRoot -or
        [IO.DriveInfo]::new($d.Substring(0,3)).DriveType -ne 'Fixed'){throw "Unsafe output or drive: $d"}
    Assert-NoReparse $d
    if($d -ne $Scratch -and !(Test-Path -LiteralPath $d)){throw "Missing $d"}
}
if([IO.Path]::GetTempPath().TrimEnd('\') -ine $env:TEMP.TrimEnd('\') -or $env:TEMP -ne $env:TMP -or
    $env:TMP -ne $env:TMPDIR){throw 'Inconsistent temporary paths'}
Assert-ProjectWriteRuntime $InstallDir
Assert-ProjectParityLiveEvars $Project (Split-Path $Project -Parent) AMS
Wait-ProjectDesignIdle $WaitForIdleSeconds
Assert-GuardedWriteLaunch $InstallDir $Runner $Project
if(Get-ChildItem $Project -Recurse -Force -Attributes ReparsePoint|Select-Object -First 1){throw 'Linked project entry'}
$desc="$Bin\e3d-descriptor.exe"
$names='ams7999_0001','amssys','amscom'
$files=@("$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll",$Runner,$desc,"$Bin\e3d-write.exe","$Project\evarsAvevaMarineSample.bat")
foreach($n in $names){$files+="$Project\ams000\$n"}
foreach($path in $files){Assert-NoReparse $path}
$hashes=Get-FileHash -LiteralPath $files
$reviewed = $env:E3DIO_G1_RUNNER_SHA256
if ($hashes[3].Hash -ine $reviewed -or @($hashes | Where-Object Hash -eq $reviewed).Count -ne 1) {
    throw 'Launcher differs from reviewed file or duplicates another input'
}
if((Get-ProjectLatestSession $desc $files[7]) -ne 242){throw 'Expected 7999 session 242'}
$size=(Get-ChildItem $Project -File -Recurse -Force|Measure-Object Length -Sum).Sum
if([IO.DriveInfo]::new($Scratch.Substring(0,3)).AvailableFreeSpace -lt $size+1GB){throw 'Insufficient space for preflight'}
$dst=Join-Path $Scratch 'AvevaMarineSample'
$null=New-Item -ItemType Directory -Path $dst
$hashes|Select-Object Path,Hash|ConvertTo-Json|Set-Content "$Scratch\inputs.json" -Encoding utf8NoBOM
robocopy $Project $dst /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP|Out-Null
if($LASTEXITCODE -ge 8){throw 'Copy failed'}
Assert-ProjectParityLiveEvars $dst $Scratch AMS
foreach($n in $names){if((Get-FileHash "$Project\ams000\$n").Hash -cne (Get-FileHash "$dst\ams000\$n").Hash){throw 'Bad copy'}}
$nonce=[guid]::NewGuid().ToString('N')
$log="$Scratch\read.log".Replace('\','/')
@('ONERROR CONTINUE',('ALPHA LOG "'+$log+'" OVER'),('$P PARITY-BEGIN '+$nonce),'=24383/66458','Q REFNO','Q TYPE',('$P PARITY-END '+$nonce),'ALPHA LOG END','FINISH')|Set-Content "$Scratch\read.mac" -Encoding ascii
$env:L3_E3D_INSTALL_DIR=$InstallDir
$env:L3_E3D_PROJECTS_DIR=$Scratch
$env:L3_E3D_PROJECT='AMS'
$env:L3_E3D_PROJECT_NAME='AvevaMarineSample'
$env:L3_E3D_PROJECT_EVAR="$dst\evarsAvevaMarineSample.bat"
$env:L3_E3D_MDB='/ALL'
$env:L3_E3D_PID_FILE="$Scratch\runner.pid"
Wait-ProjectDesignIdle $WaitForIdleSeconds
if ($env:E3DIO_G1_RUNNER_SHA256 -ine $reviewed) { throw 'Launcher pin changed during copy' }
Assert-GuardedWriteLaunch $InstallDir $Runner $dst
Push-Location $Scratch
try { & $Runner "$Scratch\read.mac" *> "$Scratch\runner.txt";$rc=$LASTEXITCODE } finally {Pop-Location}
if(((Get-FileHash -LiteralPath $files).Hash -join ',') -cne ($hashes.Hash -join ',')){throw 'Input changed'}
$s=Get-ProjectLatestSession $desc "$dst\ams000\ams7999_0001"
$raw=if(Test-Path $log){Get-Content $log -Raw}else{''}
$ok=$rc -eq 0 -and $s -eq 242 -and (Test-X5ReadLog $raw $nonce)
if($ok){Assert-X5RuntimeTrace $Scratch $hashes[1].Hash $hashes[2].Hash}
[ordered]@{ready=$ok;session=$s;token=$nonce;runner_exit=$rc;install=$InstallDir;core_sha256=$hashes[1].Hash;core3d_sha256=$hashes[2].Hash;runner_sha256=$reviewed}|
    ConvertTo-Json|Set-Content "$Scratch\preflight.json" -Encoding utf8NoBOM
if(!$ok){throw "No valid TTY preflight. Inspect $Scratch"}
"PASS isolated AMS TTY preflight on $InstallDir"
