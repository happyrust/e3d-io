function Assert-ProjectWriteRuntime([string]$InstallDir) {
    foreach ($name in 'des.exe', 'core.dll') {
        $path = Join-Path $InstallDir $name
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "Missing E3D runtime file $path"
        }
    }
}
