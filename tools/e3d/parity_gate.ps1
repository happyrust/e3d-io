<#
.SYNOPSIS
  Commit-parity gate (spec .kiro/specs/write-path-commit-parity, T5): a real E3D 3.1
  Design TTY session inserts EQUI /E3DIO-PARITY under /1RX03-MSUP and SAVEWORKs on a
  scratch copy of ams8000_0001 while e3d-write commits the same insert on a
  byte-identical second copy; then `e3d-descriptor session-diff --page0 --content`
  compares the two session pages and page 0 word by word, and what the two sessions
  hold: the elements each changed, their records, every table and page 1. Every
  difference must be in tools/e3d/parity_exempt.tsv.

.DESCRIPTION
  1. Copies the sample project (minus amspic/amsdrg) to $Scratch\AvevaMarineSample and
     resets its ams8000_0001 from the original; copies the same original file to
     $Scratch\e3d_db — the two databases start byte-identical.
  2. Renders parity_e3d.mac.template and runs it through gen-model's l3_suite
     `--check-driver` like write_gate.ps1: E3D navigates by refno to the owner ZONE,
     creates NEW EQUI /E3DIO-PARITY and SAVEWORKs. Its open/quit meta sessions
     (reason 15) are skipped by picking its newest session whose tail reason is not 15,
     and that session's USER/comment feed the e3d-write call.
  3. `e3d-write apply` commits the same insert (tools/e3d/parity_ops.json) on the
     e3d-io copy.
  4. session-diff on the two sessions, page 0 and the sessions' content. Exit 0 iff
     every difference is exempted — the exemption table covers timestamps, the DBVRSN
     engine tag, RUNUM, the session-page pointers whose absolute page numbers differ by
     allocation order (LASTSP/CLAIM), the page-0 words E3D's exit meta-session moves
     after the measured SAVEWORK (LSPGNO/CLCCNT/HCCNT), and the claim E3D holds on its
     own meta-data elements while its session is open. The whole report is written to
     $Scratch\parity.diff.json and its per-scope counts are printed.

  Other E3D sessions may be running: L3_ALLOW_EXISTING_E3D_SESSION=1 is set for the
  driver call, same as write_gate.ps1.

  $Project is only read. It defaults to the frozen copy of the sample project
  (tools/mission/sample-freeze.json) when this machine has one, so that two runs
  start from the same bytes; $Scratch is where everything is written, and it is
  not where the frozen copy lives.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools/e3d/parity_gate.ps1
#>
[CmdletBinding()]
param(
    [string]$Project = $(if (Test-Path -LiteralPath 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000') { 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample' } else { 'D:\AVEVA\Projects\E3D3.1\AvevaMarineSample' }),
    [string]$Scratch = 'D:\e3dio-parity',
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$L3Exe = 'D:\Rust\target\debug\l3_suite.exe',
    [string]$InstallDir = 'E:\reverse\e3d\shadow_e3d31_gen_model_test',
    [string]$DbRelative = 'ams000\ams8000_0001',
    # Refno of the ZONE both sides insert EQUI /E3DIO-PARITY under — /1RX03-MSUP in
    # the sample (refno recovered with `e3d-write apply --dry-run`; the E3D macros
    # navigate by refno: ={{OWNER}}).
    [string]$OwnerRefno = '24384/47'
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'write_output.ps1')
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
# The copy keeps the project's own directory name: l3_suite looks for
# evars<dirname>.bat inside it (ensure_e3d_project_control_files).
$copy = Join-Path $Scratch (Split-Path $Project -Leaf)
$e3dDb = Join-Path $copy $DbRelative
$e3dioDb = Join-Path $Scratch 'e3d_db'
$logDir = Join-Path $Scratch 'logs'
$exemptFile = Join-Path $PSScriptRoot 'parity_exempt.tsv'
$forward = { param([string]$p) $p.Replace('\', '/') }

foreach ($required in @($Project, $sourceDb, $GenModel, $L3Exe, $exemptFile, (Join-Path $env:L3_E3D_INSTALL_DIR 'des.exe'))) {
    if (-not (Test-Path $required)) { throw "missing: $required" }
}

function Invoke-Native([scriptblock]$command) {
    $out = & $command 2>&1 | Out-String
    [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = $out }
}

$build = Invoke-Native { cargo build --quiet --bin e3d-write --bin e3d-descriptor --manifest-path (Join-Path $crate 'Cargo.toml') }
if ($build.ExitCode) { throw "cargo build failed:`n$($build.Output)" }
$exe = Join-Path $crate 'target\debug\e3d-write.exe'
$descriptor = Join-Path $crate 'target\debug\e3d-descriptor.exe'
if (-not (Test-Path $exe)) { $exe = 'D:\Rust\target\debug\e3d-write.exe'; $descriptor = 'D:\Rust\target\debug\e3d-descriptor.exe' }

# 1. The two byte-identical databases.
if (-not (Test-Path (Join-Path $copy 'ams000\amssys'))) {
    New-Item -ItemType Directory -Force $copy | Out-Null
    robocopy $Project $copy /E /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
    Write-Output "project copied to $copy"
}
Write-Output "parity source: $sourceDb"
Copy-Item $sourceDb $e3dDb -Force
New-Item -ItemType Directory -Force (Split-Path $e3dioDb) | Out-Null
Copy-Item $sourceDb $e3dioDb -Force
$hashA = (Get-FileHash $e3dDb).Hash
$hashB = (Get-FileHash $e3dioDb).Hash
if ($hashA -ne $hashB) { throw "the two parity copies differ before the run: $hashA vs $hashB" }
New-Item -ItemType Directory -Force $logDir | Out-Null

# 2. E3D's half runs first: e3d-io needs the login name E3D records in the
# session page's USER field (words 30..39) to write the same one. The shadow
# install dies during DLL_PROCESS_DETACH often enough that the driver reports
# the run Indeterminate and E3D never reaches L3-DONE; that is infrastructure
# flake, so retry it. The verdict is the database: E3D's SAVEWORK session must
# be newer than the latest session the two byte-identical copies started with.
$preRunSes = (& $descriptor sessions --db $e3dDb | ConvertFrom-Json).sessions[0].sesno
$macroPath = Join-Path $Scratch 'parity_e3d.mac'
$text = Get-Content (Join-Path $PSScriptRoot 'parity_e3d.mac.template') -Raw
$text = $text.Replace('{{LOGDIR}}', (& $forward $logDir)).Replace('{{MACROLOG}}', (& $forward ([IO.Path]::ChangeExtension($macroPath, '.log'))))
$text = $text.Replace('{{OWNER}}', $OwnerRefno)
if ($text -match '\{\{[^}]+\}\}') { throw "unresolved macro placeholder: $($Matches[0])" }
Set-Content -Path $macroPath -Value $text -Encoding ASCII
$e3dSes = $null
foreach ($attempt in 1..3) {
    $out = Join-Path $Scratch "driver-out-parity-$attempt"
    New-Item -ItemType Directory -Force $out | Out-Null
    $driverArgs = @('--check-driver', $macroPath, '--project-dir', $copy, '--output', $out, '--target-db-file', $e3dDb, '--aios-project', 'e3dio-parity-gate')
    $previous = $env:L3_ALLOW_EXISTING_E3D_SESSION
    $env:L3_ALLOW_EXISTING_E3D_SESSION = '1'
    Push-Location $GenModel
    $prevEap = $ErrorActionPreference
    try {
        # The shadow install reliably dies dirty during DLL_PROCESS_DETACH (gen-model
        # e3d_query.rs documents it) and reports that on stderr; under
        # $ErrorActionPreference='Stop' a native stderr line would terminate the script.
        # The driver's exit code + the macro logs are the verdict, not that diagnostic.
        $ErrorActionPreference = 'Continue'
        & $L3Exe @driverArgs 2>&1 | Tee-Object -FilePath (Join-Path $out 'l3_suite.stdout.txt') | Select-Object -First 5
        $driverExit = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
    } finally {
        Pop-Location
        if ($null -eq $previous) { Remove-Item Env:\L3_ALLOW_EXISTING_E3D_SESSION -ErrorAction SilentlyContinue } else { $env:L3_ALLOW_EXISTING_E3D_SESSION = $previous }
    }
    if ($driverExit) { Write-Output "     (attempt $attempt driver exit $driverExit — dirty DLL-detach is expected; the DB is the verdict)" }
    $e3dSessions = (& $descriptor sessions --db $e3dDb | ConvertFrom-Json).sessions
    $newest = @($e3dSessions | Where-Object { $_.tail.reason -ne 15 } | Select-Object -First 1)
    if ($newest -and $newest.sesno -gt $preRunSes) { $e3dSes = $newest; break }
    Write-Output "     (attempt ${attempt}: no session newer than $preRunSes in E3D's database — retrying)"
}
if (-not $e3dSes) { throw "E3D wrote no session newer than $preRunSes after 3 attempts; see $out" }
$macroLog = Join-Path $logDir 'parity_e3d.log'
$savedMarker = (Test-Path $macroLog) -and ((Get-Content $macroLog -Raw) -match 'PARITY-E3D-SAVED')
if (-not $savedMarker) { Write-Output "     (parity_e3d.log has no PARITY-E3D-SAVED marker — log lost on dirty exit or SAVEWORK failed; trusting the database)" }
Write-Output "E3D committed session $($e3dSes.sesno): '$($e3dSes.comment)' as '$($e3dSes.user)'"

# 4. e3d-io's half: the same insert on its copy, under the same login and
# comment E3D recorded (USER words 30..39 differ by text, not by right).
$report = Get-E3dReportPath $Scratch 'parity'
Write-Output "write report: $report"
$run = Invoke-Native { & $exe apply --db $e3dioDb --ops (Join-Path $PSScriptRoot 'parity_ops.json') --report $report --user $e3dSes.user --comment $e3dSes.comment }
if ($run.ExitCode) { throw "e3d-write apply failed:`n$($run.Output)" }
$e3dioSes = (& $descriptor sessions --db $e3dioDb | ConvertFrom-Json).sessions[0].sesno
Write-Output "e3d-io committed session $e3dioSes"

# 5. The diff: the two session pages and page 0 word by word, and what the two
# sessions hold. Exit code 1 is an unexempted difference; 2 is a comparison that
# could not be made, which is not a verdict on the content.
$diff = Invoke-Native { & $descriptor session-diff --input-a $e3dDb --session-a $e3dSes.sesno --input-b $e3dioDb --session-b $e3dioSes --page0 --content --exempt-file $exemptFile }
$diffFile = Join-Path $Scratch 'parity.diff.json'
Set-Content -Path $diffFile -Value $diff.Output -Encoding UTF8
if ($diff.ExitCode -notin 0, 1) { throw "session-diff could not compare the two sessions (exit $($diff.ExitCode)):`n$($diff.Output)" }
$report = $diff.Output | ConvertFrom-Json
foreach ($scope in @('session', 'page0', 'base', 'elements', 'record', 'table', 'page1')) {
    $counts = $report.summary.scopes.$scope
    Write-Output ('{0,-9} diffs={1,-5} unexempted={2}' -f $scope, $counts.diffs, $counts.unexempted)
}
foreach ($scope in @('elements', 'record', 'table')) {
    foreach ($difference in @($report.content.$scope.diffs | Where-Object { -not $_.exempt })) {
        Write-Output ('  {0}: {1}' -f $scope, ($difference | ConvertTo-Json -Depth 5 -Compress))
    }
}
foreach ($scope in @('session', 'page0')) {
    foreach ($word in @($report.$scope.unexempted)) { Write-Output "  ${scope}: word $word" }
}
foreach ($word in @($report.content.page1.unexempted)) { Write-Output "  page1: word $word" }
if ($report.content.base.unexempted_count) { Write-Output "  base: pages $($report.content.base.first_unexempted_pages -join ', ') differ between the two copies" }
Write-Output "report: $diffFile"
if ($diff.ExitCode) {
    Write-Output "FAIL parity — the unexempted differences between E3D's session $($e3dSes.sesno) and e3d-io's $e3dioSes are listed above"
    exit 1
}
Write-Output "PASS parity — every difference between E3D's session $($e3dSes.sesno) and e3d-io's $e3dioSes (session page, page 0 and content) is exempted"
