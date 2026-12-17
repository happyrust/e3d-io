# Run with pwsh -NoProfile -File. Both AMS projects are newly allocated private copies.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$Runner,
    [ValidateSet('Straight','Elbow','Valve','Nozzle')][string]$Shape = 'Straight',
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds = 0
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/demo_elements.ps1"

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
Wait-ProjectDesignIdle $WaitForIdleSeconds
$null = Get-Command python -CommandType Application
$writer = Join-Path $Root 'writer'
$native = Join-Path $Root 'native'
$db = 'AvevaMarineSample\ams000\ams8000_0001'
$descriptor = Join-Path $Bin 'e3d-descriptor.exe'
$fixture = if ($Shape -eq 'Straight') { 'demo_pipe' } else { "demo_$($Shape.ToLowerInvariant())" }
$databases = [ordered]@{ design = $db }
if ($Shape -eq 'Nozzle') { $databases.peer = 'AvevaMarineSample\ams000\ams7997_0001' }
$original = @{}
foreach ($name in $databases.Keys) {
    $source = Join-Path "$Project\ams000" (Split-Path $databases[$name] -Leaf)
    $original[$name] = (Get-FileHash -LiteralPath $source).Hash
}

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
    Wait-ProjectDesignIdle $WaitForIdleSeconds
    $copy = Join-Path $Sandbox 'AvevaMarineSample'
    Assert-ProjectParityLiveEvars $copy $Sandbox AMS
    foreach ($relative in $databases.Values) { Assert-NoReparse "$Sandbox\$relative" }
    $out = Join-Path $Sandbox $Step
    $null = New-Item -ItemType Directory -Path $out
    $template = Get-Content -LiteralPath "$PSScriptRoot/$($fixture)_$Step.mac" -Raw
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

function Export-DemoSpatial([string]$Sandbox, $Commit, $Refs) {
    $path = Join-Path $Sandbox $db
    $refno = $Refs.BRAN
    $session = Get-ProjectLatestSession $descriptor $path
    $catalogues = @()
    foreach ($catalogue in $Commit.catalogues_mounted) {
        $catalogues += @('--catalogue', (Join-Path (Split-Path $path) (Split-Path $catalogue -Leaf)))
    }
    $check = & $descriptor spamap-check --input $path --schema $schema --refno $refno --rules confirmed @catalogues
    if ($LASTEXITCODE) { throw "SPAMAP check failed for $path" }
    $check | Set-Content "$Sandbox/spamap-check.json" -Encoding utf8NoBOM
    $report = $check -join [Environment]::NewLine | ConvertFrom-Json
    $keys = @($Refs.Keys | Where-Object { $_ -notin 'PIPE','N1','N4' })
    $members = $keys.Count - 1
    $expectedEntries = @{ Straight = 1; Elbow = 3; Valve = 11; Nozzle = 15 }[$Shape]
    Assert-ProjectSpamap $report $path $refno $session ($members + 1)
    $stats = $report.databases[0]
    if ($stats.authored_elements -ne ($members + 1) -or $stats.entries -ne $expectedEntries -or
        $stats.branch.tube.total -ne $members -or $stats.branch.member_built_in.total -ne $members) {
        throw "Unexpected $Shape spatial coverage in $path"
    }
    $entries = [ordered]@{}
    foreach ($key in $keys) {
        $ref = $Refs[$key]
        $map = & $descriptor spamap --db $path --refno $ref | ConvertFrom-Json
        if ($LASTEXITCODE -or $map.db -cne $path -or $map.refno -cne $ref -or
            $map.sesno -ne $session -or !$map.entries) { throw "Invalid spatial readback for $key" }
        $entries[$key] = $map.entries
    }
    $entries | ConvertTo-Json -Depth 6 | Set-Content "$Sandbox/spamap.json" -Encoding utf8NoBOM
}

# A saved native reference is reopened in a separate session, exactly like the writer output.
& "$PSScriptRoot/write_demo_pipe.ps1" -Project $Project -Root $writer -Bin $Bin -Shape $Shape
$commit = Get-Content "$writer/commit.json" -Raw | ConvertFrom-Json
$copy = Join-Path $native 'AvevaMarineSample'
$null = New-Item -ItemType Directory -Path $copy
robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw 'Reference copy failed' }
$refs = Get-DemoElements $Shape $commit
$sessions = @{ design = $commit.commit.written.sesno }
foreach ($name in $databases.Keys) {
    $path = Join-Path $native $databases[$name]
    if ((Get-FileHash -LiteralPath $path).Hash -ne $original[$name]) { throw "Reference copy failed for $name" }
}
if ($Shape -eq 'Nozzle') {
    Assert-DemoNozzlesFree $descriptor $schema (Join-Path $native $databases.peer)
    $sessions.peer = $commit.peer_commits[0].written_sesno
}
Invoke-DemoPipeMacro $native create CREATE-DONE
$changes = [ordered]@{}
foreach ($sandbox in $native, $writer) {
    $side = Split-Path $sandbox -Leaf
    $before = @{}
    foreach ($name in $databases.Keys) {
        $path = Join-Path $sandbox $databases[$name]
        if ((Get-ProjectLatestSession $descriptor $path) -ne $sessions[$name] -or
            (Get-FileHash -LiteralPath $path).Hash -eq $original[$name]) { throw "Unexpected session in $path" }
        $before[$name] = Get-DemoDatabaseState $path
    }
    Invoke-DemoPipeMacro $sandbox export PIPE-EXPORTED
    foreach ($name in $databases.Keys) {
        $path = Join-Path $sandbox $databases[$name]
        $after = Get-DemoDatabaseState $path
        $key = if ($name -eq 'design') { $side } else { "$side-$name" }
        $changes[$key] = @{ before = $before[$name]; after = $after }
        $changes | ConvertTo-Json -Depth 5 | Set-Content "$Root\database-check.json" -Encoding utf8NoBOM
        if ($after.sha256_except_expng -ne $before[$name].sha256_except_expng -or $after.expng -lt $before[$name].expng) {
            throw "Unexpected database change during export of $path"
        }
    }
    Export-DemoSpatial $sandbox $commit $refs
}
Export-DemoDescriptors $refs $native $descriptor $schema
foreach ($name in $databases.Keys) {
    $source = Join-Path "$Project\ams000" (Split-Path $databases[$name] -Leaf)
    if ((Get-FileHash -LiteralPath $source).Hash -ne $original[$name]) { throw "Source changed for $name" }
}
$report = & python -B "$PSScriptRoot/compare_demo_pipe.py" $native $writer --shape $Shape --tty-report "$Root/tty-comparison.json"
$compareExit = $LASTEXITCODE
# Compare the session in which the PIPE was created. In the nozzle case
# this is the first SAVEWORK, before the separate cross-database connection.
$creation = if ($Shape -eq 'Nozzle') {
    Get-Content "$writer/pipe-commit.json" -Raw | ConvertFrom-Json
} else { $commit }
$sesno = $creation.commit.written.sesno
$nativeDb = Join-Path $native $db
$writerDb = Join-Path $writer $db
$diff = & $descriptor session-diff --input-a $nativeDb --session-a $sesno --input-b $writerDb --session-b $sesno --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv"
$diffExit = $LASTEXITCODE
$diff | Set-Content "$Root/pipe-session-diff.json" -Encoding utf8NoBOM
Assert-DemoPipeOrder ($diff -join [Environment]::NewLine | ConvertFrom-Json -NoEnumerate) $diffExit $nativeDb $writerDb $sesno
if ($compareExit -or ($report -join [Environment]::NewLine | ConvertFrom-Json).result -ne 'PASS') { throw 'Pipe comparison failed' }
$report | Set-Content -LiteralPath "$Root\comparison.json" -Encoding utf8NoBOM
$report
