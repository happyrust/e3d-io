# Repeat only on a fresh private pair. -Summarize never launches E3D or writes a file.
[CmdletBinding(DefaultParameterSetName='Run')]
param(
    [Parameter(Mandatory)][string]$Scratch,
    [Parameter(Mandatory,ParameterSetName='Read')][switch]$Summarize,
    [Parameter(Mandatory,ParameterSetName='Run')][string]$Bin,
    [Parameter(Mandatory,ParameterSetName='Run')][string]$Project,
    [Parameter(Mandatory,ParameterSetName='Run')][string]$InstallDir,
    [Parameter(Mandatory,ParameterSetName='Run')][string]$Runner,
    [Parameter(ParameterSetName='Run')][string]$Preflight,
    [Parameter(ParameterSetName='Run')][switch]$PrepareVariant,
    [Parameter(ParameterSetName='Run')][ValidateRange(1,1000)][int]$Repeat=20,
    [Parameter(ParameterSetName='Run')][ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message)"); exit 2 }
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/project_runtime.ps1"
$Scratch=[IO.Path]::GetFullPath($Scratch)
Assert-NoReparse $Scratch
if ($Summarize) {
    $summary = Get-V2Summary $Scratch
    $summary | ConvertTo-Json -Depth 10
    exit $summary.exit
}

. "$PSScriptRoot/x5_runtime.ps1"
$Project=(Resolve-Path -LiteralPath $Project).ProviderPath
$Bin=(Resolve-Path -LiteralPath $Bin).ProviderPath
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).ProviderPath
$Runner=(Resolve-Path -LiteralPath $Runner).ProviderPath
$case = Join-Path $PSScriptRoot 'parity_cases\project\x5-v2'
if ((Test-Path -LiteralPath $Scratch) -or (Test-PathOverlap $Project $Scratch) -or
    (Test-PathOverlap "$PSScriptRoot\..\.." $Scratch) -or $Scratch -notmatch '^[A-Za-z]:\\[a-zA-Z0-9 _\\.-]+$') {
    throw 'Use a fresh local scratch outside the source and checkout'
}
foreach ($p in $Scratch,$Project,$Bin,$InstallDir,$Runner,$env:TEMP,$env:TMP,$env:TMPDIR) { Assert-X5Environment $p }
if ([IO.Path]::GetTempPath().TrimEnd('\') -ine $env:TEMP.TrimEnd('\') -or $env:TEMP -ine $env:TMP -or
    $env:TMP -ine $env:TMPDIR) { throw 'Unexpected temporary directory' }
Assert-X5Outputs
$proof = $null
if ($PrepareVariant -and (!$Preflight -or $Repeat -ne 20)) {throw 'Independent X5 preparation requires a preflight and 20 rounds'}
if ($Preflight) {
    . "$PSScriptRoot/demo_runtime.ps1"
    $proof = New-DemoRuntimeCheck $Preflight $Project $InstallDir $Runner $Bin
}
if (Get-ChildItem -LiteralPath $Project -Force -Recurse -Attributes ReparsePoint | Select-Object -First 1) {
    throw 'Unexpected link inside X5 project'
}
$bytes=(Get-ChildItem -LiteralPath $Project -Force -File -Recurse | Measure-Object Length -Sum).Sum
if ([IO.DriveInfo]::new($Scratch.Substring(0,3)).AvailableFreeSpace -lt 6*$bytes + 1GB) {
    throw 'Insufficient disk space for a live pair and both first-result pairs'
}
Assert-ProjectWriteRuntime $InstallDir
Assert-NoReparse $Project
Assert-ProjectParityLiveEvars $Project (Split-Path $Project -Parent) AMS
if ((Get-ProjectLatestSession "$Bin\e3d-descriptor.exe" "$Project\ams000\ams7999_0001") -ne 242) { throw 'Expected AMS 7999 session 242' }
$files = @("$Project\ams000\ams7999_0001","$Project\ams000\amssys","$Project\ams000\amscom",
    "$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll",$Runner,
    "$Bin\e3d-write.exe","$Bin\e3d-descriptor.exe","$case\project.json","$case\e3d.pml","$case\dbs.txt","$PSScriptRoot\parity_exempt.tsv")
function Get-InputHashes { (Get-FileHash -LiteralPath $files).Hash -join ' ' }
$hashes=Get-InputHashes
$null=New-Item -ItemType Directory -Path $Scratch
$inputs=[ordered]@{repeat=$Repeat; install=$InstallDir; version=(Get-Item -LiteralPath "$InstallDir\des.exe").VersionInfo.FileVersion
    files=$files; sha256=$hashes.Split(' '); base=242; extraction_session=243; evidence_version=2}
if ($proof) {
    if ($PrepareVariant) {$inputs['prepare_variant']=$true}
    $inputs['preflight'] = [ordered]@{}
    foreach ($file in $proof.Files) {
        $inputs.preflight[[IO.Path]::GetFileName($file)] = (Get-FileHash -LiteralPath $file).Hash.ToLowerInvariant()
    }
}
$inputs | ConvertTo-Json -Depth 4 | Set-Content "$Scratch\inputs.json" -Encoding utf8NoBOM
$manifestHash=(Get-FileHash -LiteralPath "$Scratch/inputs.json").Hash
$live=Join-Path $Scratch 'live'
$kept=@{}
for ($i=1; $i -le $Repeat; $i++) {
    if ((Get-InputHashes) -cne $hashes) { throw 'Inputs changed between rounds' }
    if ($proof) { Assert-DemoRuntimeCheck $proof $InstallDir $Runner }
    $log = Join-Path $Scratch "driver-$i.txt"
    pwsh -NoProfile -File "$PSScriptRoot\project_parity.ps1" -Case $case -Scratch $live -Project $Project -Bin $Bin -InstallDir $InstallDir -Runner $Runner -WaitForIdleSeconds $WaitForIdleSeconds *> $log
    $code=$LASTEXITCODE
    $outputs=@(Get-Content -LiteralPath $log | Where-Object { $_ -clike 'outputs: *' })
    if ($code -notin 0,1 -or $outputs.Count -ne 1) { throw "Stop at round $i (exit $code). Preserve $live and check $log" }
    $relative=[IO.Path]::GetRelativePath($live, $outputs[0].Substring(9))
    [ordered]@{round=$i;exit=$code;directory=$relative;inputs_sha256=$manifestHash} | ConvertTo-Json | Set-Content "$Scratch\round-$i.json" -Encoding utf8NoBOM
    $row=Read-V2Result $Scratch $i
    if ($proof) {
        Assert-DemoRuntimeCheck $proof $InstallDir $Runner
        $runPath = Join-Path $live $relative
        Assert-X5RuntimeTrace $runPath $proof.Core $proof.Core3D 'e3d.mac' "runner-$($row.token).pid"
    }
    if ((Get-InputHashes) -cne $hashes) { throw 'Inputs changed during a run' }
    if (!$kept.ContainsKey($code)) {
        Wait-ProjectDesignIdle $WaitForIdleSeconds
        foreach($side in 'e3d','io') {
            $from="$live\$side\AvevaMarineSample"
            $to="$Scratch\first-$code\$side\AvevaMarineSample"
            $null=New-Item -ItemType Directory -Path $to
            robocopy $from $to /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
            if ($LASTEXITCODE -ge 8) { throw "Cannot preserve round $i. Keep $live" }
            foreach ($source in Get-ChildItem -LiteralPath $from -File -Recurse) {
                $saved=Join-Path $to ([IO.Path]::GetRelativePath($from,$source.FullName))
                if ((Get-FileHash -LiteralPath $source.FullName).Hash -cne (Get-FileHash -LiteralPath $saved).Hash) {
                    throw "Incomplete archive $saved"
                }
            }
        }
        if($PrepareVariant -and $code -eq 1){
            $pin=& python -s -B "$PSScriptRoot/write_x5_seed.py" capture --project "$Scratch\first-1\e3d\AvevaMarineSample"
            if($LASTEXITCODE){throw 'Cannot bind independent X5 preparation'}
            $material=($pin -join [Environment]::NewLine) | ConvertFrom-Json
            [ordered]@{round=$i;token=$row.token;project=$material.project;database=$material.database} |
                ConvertTo-Json | Set-Content "$Scratch\first-1\native-seed.json" -Encoding utf8NoBOM
        }
        $kept[$code]=$i
    }
    "round $i/$Repeat exit=$code E3D=$($row.e3d) IO=$($row.io)"
}
$summary=Get-V2Summary $Scratch
$summary | ConvertTo-Json -Depth 10 | Set-Content "$Scratch\summary.json" -Encoding utf8NoBOM
exit $summary.exit
