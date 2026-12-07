<#
.SYNOPSIS
  Claim probe: runs live E3D 3.1 control scenarios (tools/e3d/claim_probe_scenarios.json)
  one at a time, each on a fresh copy of the frozen ams8000_0001, and reports every
  CLAIM entry E3D's SAVEWORK session changed against the session it started from.

.DESCRIPTION
  Drives E3D the way parity_gate.ps1 does (gen-model's l3_suite --check-driver on a
  scratch project copy, three attempts against the shadow install's dirty exit, the
  database as the verdict). For each scenario:
  1. resets $Scratch\<project>\ams000\ams8000_0001 from the frozen sample;
  2. renders claim_probe.mac.template with the scenario's PML lines, each followed by
     a handler that logs an error by line number, then SAVEWORK;
  3. picks E3D's newest session whose tail reason is not 15 (the open/quit meta
     sessions) and runs session-diff --content between the start session and it, on
     E3D's own file;
  4. writes $Scratch\<name>.diff.json and prints the elements the session changed and
     every CLAIM entry whose value differs, appears or disappears.
  A scenario E3D wrote no session for (the PML failed, or changed nothing) is
  reported as such and the next one runs.

  $Project is only read.

.EXAMPLE
  pwsh -File tools/e3d/claim_probe.ps1 -Only a-zone-desc,c-new-box
  pwsh -File tools/e3d/claim_probe.ps1 -ScenariosFile tools/e3d/live_probe_scenarios.json -Scratch D:\e3dio-live-probes
#>
[CmdletBinding()]
param(
    [string[]]$Only = @(),
    [string]$ScenariosFile = (Join-Path $PSScriptRoot 'claim_probe_scenarios.json'),
    [string]$Project = $(if (Test-Path -LiteralPath 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000') { 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample' } else { 'D:\AVEVA\Projects\E3D3.1\AvevaMarineSample' }),
    [string]$Scratch = 'D:\e3dio-claim-probe',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$DbRelative = 'ams000\ams8000_0001'
)

$ErrorActionPreference = 'Stop'
# cmd.exe expands no variable longer than 8191 characters, and E3D's launcher batch
# then cannot find powershell (measured: exit 9009 with an 8443-character PATH).
$seen = @{}
$env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
if ($env:PATH.Length -gt 7000) { throw ('PATH is still ' + $env:PATH.Length + ' characters after de-duplication; cmd.exe in the E3D launcher would see it empty') }
if (-not (Test-Path $L3Exe)) {
    $fallback = @(
        'D:\Rust\target-l3\debug\l3_suite.exe',
        'D:\Rust\target\release\l3_suite.exe',
        (Join-Path $GenModel 'target\debug\l3_suite.exe'),
        (Join-Path $GenModel 'target\release\l3_suite.exe')
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($fallback) { Write-Output "l3_suite not at $L3Exe; using $fallback"; $L3Exe = $fallback }
}
if (-not $env:L3_E3D_INSTALL_DIR) { $env:L3_E3D_INSTALL_DIR = $InstallDir }
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$sourceDb = Join-Path $Project $DbRelative
$copy = Join-Path $Scratch (Split-Path $Project -Leaf)
$e3dDb = Join-Path $copy $DbRelative
$logDir = Join-Path $Scratch 'logs'
$exemptFile = Join-Path $PSScriptRoot 'parity_exempt.tsv'
$forward = { param([string]$p) $p.Replace('\', '/') }
foreach ($required in @($Project, $sourceDb, $GenModel, $L3Exe, $exemptFile, (Join-Path $env:L3_E3D_INSTALL_DIR 'des.exe'))) {
    if (-not (Test-Path $required)) { throw "missing: $required" }
}

$build = & cargo build --quiet --bin e3d-descriptor --manifest-path (Join-Path $crate 'Cargo.toml') 2>&1 | Out-String
if ($LASTEXITCODE) { throw ('cargo build failed:' + [Environment]::NewLine + $build) }
$descriptor = Join-Path $crate 'target\debug\e3d-descriptor.exe'

if (-not (Test-Path (Join-Path $copy 'ams000\amssys'))) {
    New-Item -ItemType Directory -Force $copy | Out-Null
    robocopy $Project $copy /E /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    Write-Output "project copied to $copy"
}
New-Item -ItemType Directory -Force $logDir | Out-Null

# pwsh -File passes -Only a,b as the single string 'a,b'.
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
$all = (Get-Content $ScenariosFile -Raw | ConvertFrom-Json).scenarios
$selected = @($all | Where-Object { -not $Only -or $Only -contains $_.name })
if (-not $selected) { throw "no scenario named $($Only -join ', ')" }
$templateText = Get-Content (Join-Path $PSScriptRoot 'claim_probe.mac.template') -Raw

foreach ($scenario in $selected) {
    $name = $scenario.name
    Write-Output "=== $($name) - $($scenario.why)"
    Copy-Item $sourceDb $e3dDb -Force
    if ((Get-FileHash $e3dDb).Hash -ne (Get-FileHash $sourceDb).Hash) { throw "$($name): the reset copy differs from the frozen sample" }
    $preRunSes = (& $descriptor sessions --db $e3dDb | ConvertFrom-Json).sessions[0].sesno

    $lines = for ($i = 0; $i -lt $scenario.body.Count; $i++) {
        $scenario.body[$i]
        'handle any'
        ('  $P CLAIM-PROBE-ERROR line ' + ($i + 1) + ' $!!error.text')
        'endhandle'
    }
    $macroPath = Join-Path $Scratch "claim_probe_$name.mac"
    $macroLog = Join-Path $logDir "claim_probe_$name.log"
    Remove-Item $macroLog -ErrorAction SilentlyContinue
    $text = $templateText.Replace('{{LOGDIR}}', (& $forward $logDir)).Replace('{{MACROLOG}}', (& $forward ([IO.Path]::ChangeExtension($macroPath, '.log'))))
    $text = $text.Replace('{{NAME}}', $name).Replace('{{BODY}}', ($lines -join [Environment]::NewLine))
    if ($text -match '\{\{[^}]+\}\}') { throw "unresolved macro placeholder: $($Matches[0])" }
    Set-Content -Path $macroPath -Value $text -Encoding ASCII

    $e3dSes = $null
    foreach ($attempt in 1..3) {
        $out = Join-Path $Scratch "driver-out-$name-$attempt"
        New-Item -ItemType Directory -Force $out | Out-Null
        $driverArgs = @('--check-driver', $macroPath, '--project-dir', $copy, '--output', $out, '--target-db-file', $e3dDb, '--aios-project', 'e3dio-parity-gate')
        $previous = $env:L3_ALLOW_EXISTING_E3D_SESSION
        $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
        Push-Location $GenModel
        $prevEap = $ErrorActionPreference
        try {
            # The shadow install dies dirty during DLL_PROCESS_DETACH and says so on
            # stderr; the database is the verdict (parity_gate.ps1).
            $ErrorActionPreference = 'Continue'
            & $L3Exe @driverArgs 2>&1 | Out-File -FilePath (Join-Path $out 'l3_suite.stdout.txt')
            $ErrorActionPreference = $prevEap
        } finally {
            Pop-Location
            if ($null -eq $previous) { Remove-Item Env:\L3_ALLOW_EXISTING_E3D_SESSION -ErrorAction SilentlyContinue } else { $env:L3_ALLOW_EXISTING_E3D_SESSION = $previous }
        }
        $newest = @((& $descriptor sessions --db $e3dDb | ConvertFrom-Json).sessions | Where-Object { $_.tail.reason -ne 15 } | Select-Object -First 1)
        if ($newest -and $newest.sesno -gt $preRunSes) { $e3dSes = $newest; break }
        # A logged PML error is an answer, not flake: retrying cannot change it.
        if ((Test-Path $macroLog) -and ((Get-Content $macroLog -Raw) -match 'CLAIM-PROBE-(ERROR|SAVED)')) { break }
        Write-Output "     (attempt $($attempt): no session newer than $preRunSes - retrying)"
    }
    if (Test-Path $macroLog) { Get-Content $macroLog | Where-Object { $_ -match 'CLAIM-PROBE-(ERROR|SAVE-ERROR|SAVED)' } | ForEach-Object { Write-Output "  log: $_" } }
    if (-not $e3dSes) { Write-Output "  RESULT $($name): E3D wrote no session newer than $preRunSes"; continue }
    Write-Output "  E3D session $($e3dSes.sesno) (start $preRunSes)"
    # Kept so each element's record can be compared with the frozen sample afterwards.
    Copy-Item $e3dDb (Join-Path $Scratch ($name + '.ams8000_0001')) -Force

    $diffOut = & $descriptor session-diff --input-a $e3dDb --session-a $preRunSes --input-b $e3dDb --session-b $e3dSes.sesno --content --exempt-file $exemptFile 2>&1 | Out-String
    $diffExit = $LASTEXITCODE
    $diffFile = Join-Path $Scratch "$name.diff.json"
    Set-Content -Path $diffFile -Value $diffOut -Encoding UTF8
    if ($diffExit -notin 0, 1) { Write-Output "  RESULT $($name): session-diff could not compare (exit $diffExit), see $diffFile"; continue }
    $report = $diffOut | ConvertFrom-Json
    foreach ($difference in @($report.content.elements.diffs)) { Write-Output ('  element: {0}' -f ($difference | ConvertTo-Json -Depth 4 -Compress)) }
    foreach ($difference in @($report.content.record.diffs)) { Write-Output ('  record:  {0}' -f ($difference | ConvertTo-Json -Depth 3 -Compress)) }
    foreach ($difference in @($report.content.table.diffs | Where-Object { $_.table -eq 'CLAIM' })) { Write-Output ('  CLAIM:   {0}' -f ($difference | ConvertTo-Json -Depth 4 -Compress)) }
    Write-Output "  RESULT $($name): done, $diffFile"
}
