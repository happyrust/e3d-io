function Assert-ProjectWriteRuntime([string]$InstallDir) {
    foreach ($name in 'des.exe', 'core.dll') {
        $path = Join-Path $InstallDir $name
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "Missing E3D runtime file $path"
        }
    }
}

# The default remains an immediate refusal. Never stop or attach to another session.
function Wait-ProjectDesignIdle([ValidateRange(0, 3600)][int]$Seconds) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (Get-Process -Name des -ErrorAction SilentlyContinue) {
        $left = $Seconds * 1000 - $timer.ElapsedMilliseconds
        if ($left -le 0) { throw 'An E3D design session is already running; no process was started or stopped.' }
        Start-Sleep -Milliseconds ([Math]::Min([long]1000, $left))
    }
}

# Re-read the system WER locations and pinned installation before each native start.
# A preflight receipt or -IsolatedCrashReporting alone is not current host evidence.
function Assert-GuardedWriteLaunch([string]$InstallDir, [string]$Runner, [string]$Project) {
    $expected = $env:E3DIO_G1_RUNNER_SHA256
    if (!$expected -or $expected -cnotmatch '\A[0-9a-fA-F]{64}\z') {
        throw 'Set E3DIO_G1_RUNNER_SHA256 from the independent launcher review'
    }
    if (!$Project) { throw 'Missing isolated project for TTY launch' }
    . (Join-Path $PSScriptRoot 'x5_runtime.ps1')
    Assert-X5Outputs
    $python = (Get-Command python.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
    $check = Join-Path $PSScriptRoot '..\mission\check_write_readiness.py'
    $lines = & $python -I -B -X utf8 $check --check-launch $InstallDir --runner $Runner --runner-sha256 $expected --launch-project $Project 2>&1
    if ($LASTEXITCODE -ne 0) { throw "TTY launch blocked: $($lines -join ' ')" }
    $proof = ($lines -join ' ') | ConvertFrom-Json -ErrorAction Stop
    if ($proof.format -cne 'e3d-g1-launch-check/1' -or $proof.status -cne 'INSPECTED' -or
        $proof.runner_sha256 -ine $expected -or $proof.active_design_processes -ne 0 -or
        $proof.native_started -ne $false) { throw 'Unexpected TTY launch inventory' }
    if ((Get-FileHash -LiteralPath $Runner -Algorithm SHA256).Hash -ine $expected) {
        throw 'Launcher changed after TTY inspection'
    }
    if (Get-Process -Name des -ErrorAction SilentlyContinue) { throw 'A design session appeared during inspection' }
}
