# Run with pwsh -NoProfile -File. Both AMS projects are newly allocated private copies.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$Runner
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/project_runtime.ps1"

$Root = [IO.Path]::GetFullPath($Root)
$Project = (Resolve-Path -LiteralPath $Project).Path
$Runner = (Resolve-Path -LiteralPath $Runner).Path
$InstallDir = (Resolve-Path -LiteralPath $InstallDir).Path
$Bin = (Resolve-Path -LiteralPath $Bin).Path
$schema = (Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $Root
Assert-NoReparse $Project
if ((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Root $Project)) { throw 'Use a fresh private root' }
if ($Root -notmatch '^[A-Za-z]:\\[a-zA-Z0-9 _\\.-]+$') { throw 'Use a local ASCII path for the PML macro' }
Assert-ProjectWriteRuntime $InstallDir
Wait-ProjectDesignIdle 0
$null = Get-Command python -CommandType Application
$writer = Join-Path $Root 'writer'
$native = Join-Path $Root 'native'
$db = 'AvevaMarineSample\ams000\ams8000_0001'
$original = (Get-FileHash -LiteralPath "$Project\ams000\ams8000_0001").Hash

# On first access E3D can advance page 0 word 95 (EXPNG), even without SAVEWORK.
# Compare every other byte, including session pointers, records and spatial pages.
function Get-DemoDatabaseState([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $counter = [byte[]]$bytes[380..383]
    if ([BitConverter]::IsLittleEndian) { [Array]::Reverse($counter) }
    [Array]::Clear($bytes, 380, 4)
    return [ordered]@{
        expng = [BitConverter]::ToUInt32($counter, 0)
        sha256_except_expng = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
    }
}

function Invoke-DemoPipeMacro([string]$Sandbox, [string]$Step, [string]$Marker) {
    Wait-ProjectDesignIdle 0
    $copy = Join-Path $Sandbox 'AvevaMarineSample'
    Assert-ProjectParityLiveEvars $copy $Sandbox AMS
    Assert-NoReparse "$Sandbox\$db"
    $out = Join-Path $Sandbox $Step
    $null = New-Item -ItemType Directory -Path $out
    $template = Get-Content -LiteralPath "$PSScriptRoot/demo_pipe_$Step.mac" -Raw
    $macro = Join-Path $out 'run.mac'
    $template.Replace('@DIR@', $out.Replace('\','/')) | Set-Content -LiteralPath $macro -Encoding ascii
    $settings = @{
        L3_E3D_INSTALL_DIR = $InstallDir
        L3_E3D_PROJECTS_DIR = $Sandbox
        L3_E3D_PROJECT = 'AMS'
        L3_E3D_PROJECT_NAME = 'AvevaMarineSample'
        L3_E3D_PROJECT_EVAR = "$copy\evarsAvevaMarineSample.bat"
        L3_E3D_MDB = '/ALL'
        L3_E3D_PID_FILE = "$out\tty.pid"
        L3_E3D_LAUNCH_MODE = $null
        L3_E3D_CONSOLE_MODE = $null
        TEMP = $out
        TMP = $out
    }
    $previous = @{}
    Push-Location $out
    try {
        foreach ($key in $settings.Keys) {
            $previous[$key] = [Environment]::GetEnvironmentVariable($key)
            [Environment]::SetEnvironmentVariable($key, $settings[$key])
        }
        & $Runner ($macro.Replace('\','/')) *> "$out\runner.txt"
        if ($LASTEXITCODE) { throw "TTY failed. Inspect $out before any further writes" }
    } finally {
        foreach ($key in $previous.Keys) { [Environment]::SetEnvironmentVariable($key, $previous[$key]) }
        Pop-Location
    }
    $lines = Get-Content -LiteralPath "$out\attributes.log"
    if ($lines[-1] -cne $Marker -or $lines -match '^\s*\(\d+,\d+\)|PML-ERR') {
        throw "Incomplete E3D $Step. Inspect $out before any further writes"
    }
}

# A saved native reference is reopened in a separate session, exactly like the writer output.
& "$PSScriptRoot/write_demo_pipe.ps1" -Project $Project -Root $writer -Bin $Bin
$copy = Join-Path $native 'AvevaMarineSample'
$null = New-Item -ItemType Directory -Path $copy
robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8 -or (Get-FileHash "$native\$db").Hash -ne $original) { throw 'Reference copy failed' }
Invoke-DemoPipeMacro $native create CREATE-DONE
if ((Get-FileHash "$native\$db").Hash -eq $original) { throw 'Native SAVEWORK did not change the reference database' }
$changes = [ordered]@{}
foreach ($sandbox in $native, $writer) {
    $before = Get-DemoDatabaseState "$sandbox\$db"
    Invoke-DemoPipeMacro $sandbox export PIPE-EXPORTED
    $after = Get-DemoDatabaseState "$sandbox\$db"
    $changes[(Split-Path $sandbox -Leaf)] = @{ before = $before; after = $after }
    $changes | ConvertTo-Json -Depth 5 | Set-Content "$Root\database-check.json" -Encoding utf8NoBOM
    if ($after.sha256_except_expng -ne $before.sha256_except_expng -or $after.expng -lt $before.expng) {
        throw "Unexpected database change during export of $sandbox\$db"
    }
}
foreach ($op in (Get-Content "$writer\commit.json" -Raw | ConvertFrom-Json).ops) {
    & "$Bin\e3d-descriptor.exe" extract --db "$native\$db" --schema $schema --refno $op.refno > "$native\$($op.noun).json"
    if ($LASTEXITCODE) { throw "Cannot extract native $($op.noun)" }
}
if ((Get-FileHash "$Project\ams000\ams8000_0001").Hash -ne $original) { throw 'Source changed' }
$report = & python -B "$PSScriptRoot/compare_demo_pipe.py" $native $writer
if ($LASTEXITCODE -or ($report -join [Environment]::NewLine | ConvertFrom-Json).result -ne 'PASS') { throw 'Pipe comparison failed' }
$report | Set-Content -LiteralPath "$Root\comparison.json" -Encoding utf8NoBOM
$report
