# Keep the original location on a fresh scratch. Never reuse a previous run's files.
function New-E3dRunDirectory([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        $Path = Join-Path $Path ('run-' + [guid]::NewGuid().ToString('N'))
    }
    (New-Item -ItemType Directory -Path $Path -ErrorAction Stop).FullName
}

function Get-E3dReportPath([string]$Directory, [string]$Name) {
    $path = Join-Path $Directory "$Name.report.json"
    if (Test-Path -LiteralPath $path) {
        $path = Join-Path $Directory "$Name.$([guid]::NewGuid().ToString('N')).report.json"
    }
    $path
}
