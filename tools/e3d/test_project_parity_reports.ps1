# Run the actual -PrepareOnly script with tiny stand-ins in a fresh PowerShell process.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('parity-' + [guid]::NewGuid().ToString('N'))
$project = Join-Path $root 'TinyProject'
$scratch = Join-Path $root 'scratch'
$case = Join-Path $PSScriptRoot 'parity_cases\project\a-pipe-cascade-observe'
$runner = Join-Path $PSScriptRoot 'project_parity.ps1'

function forge.exe { $global:LASTEXITCODE = 0 }
function Get-TestMetadata { $global:LASTEXITCODE = 0; @{ target_directory = $root } | ConvertTo-Json }
$env:FORGE_CARGO = $PSCommandPath
Set-Alias -Name $env:FORGE_CARGO -Value Get-TestMetadata
function robocopy {
    Copy-Item -LiteralPath (Join-Path $args[0] 'ams000') -Destination $args[1] -Recurse
    $global:LASTEXITCODE = 1
}
function Invoke-TestWriter {
    $global:LASTEXITCODE = 0
    $report = $args[$args.IndexOf('--report') + 1]
    if (Test-Path -LiteralPath $report) { $global:LASTEXITCODE = 2; return }
    $result = @{
        primary_path = Join-Path $scratch 'io\TinyProject\ams000\ams8000_0001'
        dry_run = $args -contains '--dry-run'
        error = $null
    }
    if ($args -contains '--target') {
        if ($args[$args.IndexOf('--target') + 1] -ne $expectedTarget) { throw 'wrong setup target' }
        $result.ops_path = $args[$args.IndexOf('--ops') + 1]
        if ($scenario -eq 'refused') { $global:LASTEXITCODE = 1; return }
        if ($scenario -eq 'missing') { return }
    } elseif (-not $result.dry_run) {
        $result.commit = @{ written = @{ sesno = 1215 } }
        $result.ops = @(@{ op = 'insert'; refno = $expectedTarget })
    }
    [IO.File]::WriteAllText($report, ($result | ConvertTo-Json -Depth 5))
}
Set-Alias -Name (Join-Path $root 'debug\e3d-write.exe') -Value Invoke-TestWriter

New-Item -ItemType Directory -Path $root | Out-Null
try {
    $dbDir = New-Item -ItemType Directory -Path (Join-Path $project 'ams000')
    foreach ($db in 'ams8000_0001','amssys','amscom','ams5052_0001','ams5053_0001','ams5054_0001','ams7351_0001') {
        [IO.File]::WriteAllText((Join-Path $dbDir.FullName $db), $db)
    }
    $hashes = @{}
    $iteration = 0
    foreach ($scenario in 'success','refused','success','missing') {
        $iteration++
        $expectedTarget = "24384/$iteration"
        $stderr = [Console]::Error
        $diagnostic = [IO.StringWriter]::new()
        try {
            [Console]::SetError($diagnostic)
            $prepared = & $runner -Case $case -Project $project -Scratch $scratch -PrepareOnly -PassThru
        } finally { [Console]::SetError($stderr) }
        if ($scenario -ne 'success') {
            if ($LASTEXITCODE -ne 2 -or $prepared) { throw "accepted $scenario dry-run" }
            if ($diagnostic.ToString() -notmatch 'project\.dry-run\.(txt|json)') { throw "wrong failure on run $iteration $diagnostic" }
        } else {
            if ($LASTEXITCODE -or $prepared.Target -ne $expectedTarget) { throw "wrong preparation on run $iteration $diagnostic" }
            $dry = Get-Content -LiteralPath (Join-Path $prepared.Directory 'project.dry-run.json') -Raw | ConvertFrom-Json
            if ($dry.ops_path -ne $prepared.OpsPath -or $prepared.OpsPath -ne (Join-Path $prepared.Directory 'project.ops.json')) {
                throw 'replay input differs from this dry-run'
            }
            foreach ($file in 'setup.dry-run.json', 'setup.report.json', 'project.ops.json', 'project.dry-run.json') {
                $path = Join-Path $prepared.Directory $file
                if ($hashes.ContainsKey($path)) { throw "reused $path" }
                $hashes[$path] = (Get-FileHash -LiteralPath $path).Hash
            }
        }
        foreach ($path in $hashes.Keys) {
            if ((Get-FileHash -LiteralPath $path).Hash -cne $hashes[$path]) { throw "changed $path" }
        }
    }
    Write-Output 'OK runs kept separate files. Refused and missing dry-run reports yielded no replay input.'
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
