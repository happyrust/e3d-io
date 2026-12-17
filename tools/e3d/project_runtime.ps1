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
