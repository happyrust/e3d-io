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

function New-DemoRuntimeCheck([string]$Preflight, [string]$Project, [string]$Install, [string]$Launcher, [string]$Bin) {
    if (!$Preflight -or !$Project) { throw 'Supply both -Preflight and -PreflightProject for a checked run' }
    Assert-X5Outputs
    Assert-X5Environment $Preflight
    Assert-X5Environment $Project
    $folder = (Resolve-Path -LiteralPath $Preflight).ProviderPath
    $sample = (Resolve-Path -LiteralPath $Project).ProviderPath
    Assert-X5Preflight $folder $Install $Launcher $sample $Bin
    $files = @('inputs.json','preflight.json','runner.pid','runtime.jsonl','read.log') |
        ForEach-Object { Join-Path $folder $_ }
    $pins = @(Read-X5PreflightJson "$folder\inputs.json" | ForEach-Object { $_ })
    return [pscustomobject]@{
        Folder=$folder; Project=$sample; Install=$Install; Launcher=$Launcher; Bin=$Bin
        Core=$pins[1].Hash; Core3D=$pins[2].Hash; Files=$files
        Hashes=((Get-FileHash -LiteralPath $files).Hash -join ',')
    }
}

function Assert-DemoRuntimeCheck($Check, [string]$Install, [string]$Launcher, [string]$Output) {
    if ($Install -ine $Check.Install -or $Launcher -ine $Check.Launcher) { throw 'Unexpected TTY launcher or installation' }
    Assert-X5Outputs
    Assert-X5Preflight $Check.Folder $Install $Launcher $Check.Project $Check.Bin
    if (((Get-FileHash -LiteralPath $Check.Files).Hash -join ',') -cne $Check.Hashes) {
        throw 'Preflight changed during capture'
    }
    if ($Output) { Assert-X5RuntimeTrace $Output $Check.Core $Check.Core3D 'run.mac' 'tty.pid' }
}

function Save-DemoPreflightHashes($Check, [string]$Folder) {
    if (!$Check) { return }
    $proof = [ordered]@{}
    foreach ($file in $Check.Files) {
        $proof[[IO.Path]::GetFileName($file)] = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    if (($proof.Values -join ',') -ine $Check.Hashes) { throw 'Preflight changed before capture' }
    $proof | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Folder 'preflight-sha256.json') -Encoding utf8NoBOM
}

function Invoke-DemoPipeMacro([string]$Sandbox, [string]$Step, [string]$Marker, [string]$template, $CheckedRuntime = $null) {
    Wait-ProjectDesignIdle $WaitForIdleSeconds
    if ($CheckedRuntime) { Assert-DemoRuntimeCheck $CheckedRuntime $InstallDir $Runner }
    $copy = Join-Path $Sandbox 'AvevaMarineSample'
    Assert-ProjectParityLiveEvars $copy $Sandbox AMS
    foreach ($relative in $databases.Values) { Assert-NoReparse "$Sandbox\$relative" }
    $out = Join-Path $Sandbox $Step
    Assert-NoReparse $out
    if ([IO.Path]::GetPathRoot($out) -ieq 'C:\') {throw "Use a non-system volume for E3D runs"}
    $null = New-Item -ItemType Directory -Path $out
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
        TMPDIR = $out
    }
    $previous = @{}
    Push-Location $out
    try {
        foreach ($key in $settings.Keys) {
            $previous[$key] = [Environment]::GetEnvironmentVariable($key)
            [Environment]::SetEnvironmentVariable($key, $settings[$key])
        }
        if ([IO.Path]::GetTempPath().TrimEnd('\') -ine $out.TrimEnd('\')) { throw "Unexpected temporary folder" }
        Assert-GuardedWriteLaunch $InstallDir $Runner $copy
        & $Runner ($macro.Replace('\','/')) *> "$out\runner.txt"
        if ($LASTEXITCODE) { throw "TTY failed. Inspect $out before any further writes" }
    } finally {
        foreach ($key in $previous.Keys) { [Environment]::SetEnvironmentVariable($key, $previous[$key]) }
        Pop-Location
    }
    if ($CheckedRuntime) { Assert-DemoRuntimeCheck $CheckedRuntime $InstallDir $Runner $out }
    $lines = @(Get-Content -LiteralPath "$out\attributes.log")
    if (!$lines.Count -or $lines[-1] -cne $Marker -or @($lines -ceq $Marker).Count -ne 1 -or $lines -match '^\s*\(\d+,\d+\)|PML-ERR') {
        throw "Incomplete E3D $Step. Inspect $out before any further writes"
    }
}
