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
    # All failure probes use tiny, private files. The invalid switch pair stops
    # a gate missing the overlap check before it can build or copy anything.
    $alias = Join-Path $root 'alias'
    $null = New-Item -ItemType Junction -Path $alias -Target $project
    $work = Join-Path $alias 'inside-project'
    $gate = Join-Path $PSScriptRoot 'project_write_gate.ps1'
    $result = & (Get-Process -Id $PID).Path -NoProfile -NonInteractive -File $gate -WorkRoot $work -OriginalProject $project -Offline -IncludeGui 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -or $result -notmatch 'Reparse point not permitted' -or (Test-Path -LiteralPath $work)) {
        throw "Gate did not reject the junction before other checks: $result"
    }
    Write-Output 'OK gate refused a junction above WorkRoot.'
    $side = Join-Path $scratch 'io'
    $ready = Join-Path $side '.copy-complete'
    $token = [IO.File]::ReadAllText($ready)
    $sandboxDb = Join-Path $side 'TinyProject\ams000\ams8000_0001'
    # Faults restoring the system DB must leave the old file in place and
    # stop before setup. A subsequent run must restore a complete database.
    $systemDb = Join-Path $side 'TinyProject\ams000\amssys'
    $sourceDb = Join-Path $project 'ams000\amssys'
    [IO.File]::WriteAllText($systemDb, 'previous system database')
    $scenario = 'success'
    function Copy-Item {
        [CmdletBinding()]
        param([string]$LiteralPath, [string]$Destination, [switch]$Force)
        if ($LiteralPath -eq $sourceDb -and $copyFault) {
            [IO.File]::WriteAllText($Destination, 'am')
            if ($copyFault -eq 'interrupted') { throw 'injected copy interruption' }
            return
        }
        Microsoft.PowerShell.Management\Copy-Item @PSBoundParameters
    }
    $caseResults = Join-Path $scratch (Split-Path -Leaf $case)
    $setupCount = @(Get-ChildItem -LiteralPath $caseResults -Recurse -Filter 'setup.*.json').Count
    foreach ($copyFault in 'interrupted', 'short') {
        $expected = if ($copyFault -eq 'interrupted') { 'injected copy interruption' } else { 'Incomplete database copy' }
        $stderr = [Console]::Error
        $diagnostic = [IO.StringWriter]::new()
        try {
            [Console]::SetError($diagnostic)
            $prepared = & $runner -Case $case -Project $project -Scratch $scratch -PrepareOnly -PassThru
        } finally { [Console]::SetError($stderr) }
        if ([IO.File]::ReadAllText($systemDb) -cne 'previous system database') { throw "Lost old system database on $copyFault copy" }
        if ($LASTEXITCODE -ne 2 -or $prepared -or $diagnostic.ToString() -notmatch $expected) {
            throw "Failed to refuse $copyFault copy: $diagnostic"
        }
        if (@(Get-ChildItem -LiteralPath $caseResults -Recurse -Filter 'setup.*.json').Count -ne $setupCount) {
            throw "Setup ran after $copyFault copy"
        }
        if (@(Get-ChildItem -LiteralPath (Split-Path -LiteralPath $systemDb) -Force -Filter '*.tmp').Count) {
            throw "Temporary database left after $copyFault copy"
        }
        Write-Output "OK preserved previous system database on $copyFault copy."
    }
    $copyFault = $null
    $prepared = & $runner -Case $case -Project $project -Scratch $scratch -PrepareOnly -PassThru
    if ($LASTEXITCODE -or $prepared.Target -ne $expectedTarget -or [IO.File]::ReadAllText($systemDb) -cne 'amssys' -or
        [IO.File]::ReadAllText($sourceDb) -cne 'amssys') { throw 'System database restore failed' }
    Write-Output 'OK restored system database after copy failures.'
    $sentinel = Join-Path $root 'outside-copy'
    [IO.File]::WriteAllText($sentinel, 'keep these bytes')
    $scenario = 'success'
    foreach ($issue in 'wrong owner', 'incomplete copy', 'hard link') {
        if ($issue -eq 'wrong owner') {
            [IO.File]::WriteAllText($ready, 'another project')
            $expected = 'different sample'
        } elseif ($issue -eq 'incomplete copy') {
            Move-Item -LiteralPath $ready -Destination (Join-Path $root 'previous-marker')
            $expected = 'incomplete copy'
        } else {
            [IO.File]::WriteAllText($ready, $token)
            Move-Item -LiteralPath $sandboxDb -Destination (Join-Path $root 'original-copy')
            $null = New-Item -ItemType HardLink -Path $sandboxDb -Target $sentinel
            $expected = 'Hard link not permitted'
        }
        $stderr = [Console]::Error
        $diagnostic = [IO.StringWriter]::new()
        try {
            [Console]::SetError($diagnostic)
            $prepared = & $runner -Case $case -Project $project -Scratch $scratch -PrepareOnly -PassThru
        } finally { [Console]::SetError($stderr) }
        if ($LASTEXITCODE -ne 2 -or $prepared -or $diagnostic.ToString() -notmatch $expected) {
            throw "Failed to refuse $issue before copying: $diagnostic"
        }
        if ([IO.File]::ReadAllText($sentinel) -cne 'keep these bytes') { throw "Modified $sentinel" }
        Write-Output "OK scratch refused $issue."
    }
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
