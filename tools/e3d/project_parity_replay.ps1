<#
.SYNOPSIS
  Compare four actual project-apply commits against pinned, read-only archived A sessions.
  No E3D executable, PML, or file from the archive is executed. This is not a live gate.
  Requires the four 2026-12-08 prototype A case subdirectories under -Archive, each holding
  e3d_db, diff.json and e3d_pml.log. -Scratch must be a new directory. No data is deleted.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$Scratch,
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample'
)
$ErrorActionPreference = 'Stop'
trap { [Console]::Error.WriteLine("REPLAY UNJUDGED: $($_.Exception.Message)"); exit 2 }
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')
$env:CARGO_NET_OFFLINE = 'true'
$Archive = (Resolve-Path -LiteralPath $Archive).ProviderPath
$Project = (Resolve-Path -LiteralPath $Project).ProviderPath
$Scratch = [IO.Path]::GetFullPath($Scratch)
if (Test-Path -LiteralPath $Scratch) { throw 'Replay requires a new scratch directory' }
$archiveDir = $Archive.TrimEnd('\') + '\'
if (($Scratch.TrimEnd('\')+'\').StartsWith($archiveDir, [StringComparison]::OrdinalIgnoreCase)) { throw 'Scratch cannot be in the archive' }
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).ProviderPath
$utf8 = [Text.UTF8Encoding]::new($false)
$database = 'ams000\ams8000_0001'
$sourceHash = (Get-FileHash -LiteralPath (Join-Path $Project $database)).Hash
if ($sourceHash -cne 'B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56') { throw 'Different frozen design database; replay not comparable' }
$archiveHashes = [ordered]@{
    'a-wide-pipe-1-member'     = '1093F6B06B742611D77125AD2A50095975CA51C2048035AA60A0AA0F275B2DD4'
    'a-wide-pipe-20-members'  = '90635DE0C1F1A9B2FD7E50E4E47828B064F12D77E9E4F63C5FBAB749F7103559'
    'a-pipe-cascade-observe'  = '7E2FD686A6152476DDAF62E61EFD09E2F313F947723698D176B89A63218A80A6'
    'a-pipe-cascade-e3d-set'  = 'FADF21877BFCD64CC6DFC3E1C21DBF291A44B71344976507A737DA2100EB45D5'
}
$exe = (Get-Process -Id $PID).Path
$summary = @()
$unmatched = $false
foreach ($name in $archiveHashes.Keys) {
    $old = Join-Path $Archive $name
    $oracle = Join-Path $old 'e3d_db'
    if ((Get-FileHash -LiteralPath $oracle).Hash -cne $archiveHashes[$name]) { throw "Archive hash mismatch: $name" }
    $oldDiff = [IO.File]::ReadAllText((Join-Path $old 'diff.json')) | ConvertFrom-Json
    $oldRef = if ($name -like 'a-wide-*') { 1215 } else { 1216 }
    if ($oldDiff.session_a -ne $oldRef -or (Split-Path $oldDiff.input_a -Leaf) -cne 'e3d_db' -or
        (Split-Path (Split-Path $oldDiff.input_a -Parent) -Leaf) -cne $name) { throw "Archive does not identify the expected reference session: $name" }
    $log = @([IO.File]::ReadAllLines((Join-Path $old 'e3d_pml.log')) | ForEach-Object { $_.Trim() })
    if ($log -cnotcontains "PARITY-MATRIX-BEGIN $name" -or $log -cnotcontains 'PARITY-MATRIX-END' -or @($log -match '^PARITY-MATRIX-ERROR\b').Count) { throw "Historical PML evidence missing/failed: $name" }
    $case = Join-Path (Join-Path $PSScriptRoot 'parity_cases\project') $name
    & $exe -NoProfile -NonInteractive -File (Join-Path $PSScriptRoot 'project_parity.ps1') -Case $case -Project $Project -Scratch $Scratch -PrepareOnly
    if ($LASTEXITCODE) { throw "Current project preparation failed: $name" }
    $cargo = if ($env:FORGE_CARGO) { $env:FORGE_CARGO } else { 'cargo' }
    $metadata = & $cargo metadata --offline --format-version 1 --no-deps --manifest-path (Join-Path $crate 'Cargo.toml')
    if ($LASTEXITCODE) { throw 'Cannot locate the binaries just built from this worktree' }
    $bins = Join-Path (($metadata | ConvertFrom-Json).target_directory) 'debug'
    $descriptor = Join-Path $bins 'e3d-descriptor.exe'
    $writer = Join-Path $bins 'e3d-write.exe'
    $listing = & $descriptor sessions --db $oracle
    if ($LASTEXITCODE) { throw "Cannot read archived sessions: $name" }
    $sessions = @(($listing | ConvertFrom-Json).sessions)
    $ref = @($sessions | Where-Object { $_.sesno -eq $oldRef -and $_.tail.reason -ne 15 })
    if ($ref.Count -ne 1 -or -not @($sessions | Where-Object { $_.sesno -gt $oldRef -and $_.tail.reason -eq 15 }).Count) { throw "Archive missing SAVEWORK/normal exit sessions: $name" }
    $out = Join-Path $Scratch $name
    $fill = @{}
    $setupReport = Join-Path $out 'setup.report.json'
    if (Test-Path -LiteralPath $setupReport) {
        foreach ($op in ([IO.File]::ReadAllText($setupReport) | ConvertFrom-Json).ops) {
            if ($op.op -eq 'insert') { $fill["SETUP$($fill.Count)"] = [string]$op.refno }
        }
    }
    $fixture = Resolve-ProjectParityFixture $case $fill
    $io = Join-Path (Join-Path (Join-Path $Scratch 'io') (Split-Path $Project -Leaf)) $database
    # Compare the previous sessions as well. In particular, a fixture created by
    # an older writer can already have a different explicit stream order.
    $baseline = Join-Path $out 'replay.baseline.diff.json'
    & $descriptor session-diff --input-a $oracle --session-a ($oldRef-1) --input-b $io --session-b ($oldRef-1) --content --exempt-file (Join-Path $PSScriptRoot 'parity_exempt.tsv') > $baseline
    if ($LASTEXITCODE -notin 0, 1) { throw "Could not compare previous sessions: $name" }
    $before = [IO.File]::ReadAllText($baseline) | ConvertFrom-Json
    if ($null -eq $before.content.record.unexempted_count) { throw "Previous sessions not comparable: $name" }
    $outReport = Join-Path $out 'replay.commit.json'
    & $writer project-apply --root (Join-Path $Scratch 'io') --project AMS --mdb /ALL --schema (Join-Path $crate 'schema\e3d31') --target $fixture.Target --ops (Join-Path $out 'project.ops.json') --user ([string]$ref[0].user) --comment ([string]$ref[0].comment) --report $outReport *> (Join-Path $out 'replay.commit.txt')
    if ($LASTEXITCODE) { throw "Current project commit failed: $name" }
    $written = [IO.File]::ReadAllText($outReport) | ConvertFrom-Json
    if ($written.dry_run -ne $false -or $written.error -or $written.commit.written.sesno -ne $oldRef -or
        [IO.Path]::GetFullPath(([string]$written.primary_path -replace '^\\\\\?\\','')) -ine [IO.Path]::GetFullPath($io)) { throw "Unexpected commit path or session: $name" }
    # Keep each actual commit independently inspectable after the next case reset.
    $retained = Join-Path $out 'replay.current.db'
    Copy-Item -LiteralPath $io -Destination $retained
    if ((Get-FileHash -LiteralPath $retained).Hash -cne (Get-FileHash -LiteralPath $io).Hash) { throw "Cannot retain current commit: $name" }
    $diffPath = Join-Path $out 'replay.diff.json'
    & $descriptor session-diff --input-a $oracle --session-a $oldRef --input-b $retained --session-b $written.commit.written.sesno --page0 --content --exempt-file (Join-Path $PSScriptRoot 'parity_exempt.tsv') > $diffPath
    $status = $LASTEXITCODE
    $diff = [IO.File]::ReadAllText($diffPath) | ConvertFrom-Json
    $counts = @(Get-ProjectParityScopes $diff $status)
    if ((Get-FileHash -LiteralPath $oracle).Hash -cne $archiveHashes[$name] -or (Get-FileHash -LiteralPath (Join-Path $Project $database)).Hash -cne $sourceHash) { throw "Frozen or historical input changed: $name" }
    $unmatched = $unmatched -or $status -eq 1
    $summary += [pscustomobject]@{case=$name; reference_session=$oldRef; committed_session=$written.commit.written.sesno; archive_sha256=$archiveHashes[$name]; exit_code=$status; previous_record_unexempted=$before.content.record.unexempted_count; scopes=$diff.summary.scopes}
    Write-Output "HISTORICAL REPLAY $name (not live): $($counts -join '  ')"
}
[IO.File]::WriteAllText((Join-Path $Scratch 'historical-replay.json'), ([ordered]@{mode='pinned-historical-replay-not-live'; source_sha256=$sourceHash; cases=$summary} | ConvertTo-Json -Depth 8), $utf8)
if ($unmatched) { exit 1 }; exit 0
