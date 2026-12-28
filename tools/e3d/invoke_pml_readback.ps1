# One checked, read-only Design TTY. Called only with a private e3dio-pml-* scratch.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Sandbox,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$Preflight,
    [Parameter(Mandatory)][string]$PreflightProject,
    [Parameter(Mandatory)][string]$Case,
    [Parameter(Mandatory)][ValidatePattern('\A[a-f0-9]{32}\z')][string]$Token
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
$WaitForIdleSeconds = 0
Assert-X5Environment $Sandbox
$dir = [IO.Path]::GetFullPath($Sandbox)
if ($dir -cnotmatch '\A[D-Z]:\\[A-Za-z0-9 _\\.-]+\\e3dio-pml-[a-z0-9_]+\z' -or
    (Split-Path $dir -Parent) -ine [IO.Path]::GetTempPath().TrimEnd('\') -or
    (Test-PathOverlap $dir $PreflightProject) -or (Test-PathOverlap $dir $InstallDir)) {
    throw 'Expected the private PML scratch under the current temporary directory'
}
$databases = @{design='AvevaMarineSample\ams000\ams8000_0001';peer='AvevaMarineSample\ams000\ams7997_0001'}
if ($Case -cnotmatch '\A(?:create|(?:head|tail)(?:-offset)?(?:-return)?)\z') { throw 'Unexpected PML case' }
$check = New-DemoRuntimeCheck $Preflight $PreflightProject $InstallDir $Runner $Bin
# Do not execute a macro from the evidence bundle or from the user's input.
$python = (Get-Command python.exe -CommandType Application | Select-Object -First 1).Source
$lines = & $python -I -B -X utf8 "$PSScriptRoot/check_pml_readback.py" template --case $Case --token $Token
if ($LASTEXITCODE -ne 0) { throw 'Failed to generate read-only PML' }
$step = "read-$Token"
Invoke-DemoPipeMacro $dir $step "E3DIO-READ-END $Token" ($lines -join [char]10) -CheckedRuntime $check
Save-DemoPreflightHashes $check "$dir\$step"
