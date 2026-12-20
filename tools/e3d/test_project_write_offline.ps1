<#
.SYNOPSIS
  Commit and read back the eight AMS project fixtures on one disposable IO copy.

.DESCRIPTION
  Run with PowerShell 7 on Windows. Choose a new -Scratch outside the checkout and
  source project. Each case resets its listed databases and completes a dry run in
  project_parity.ps1 before committing once. The next case may replace those databases.
  Inspect the saved JSON for each case and summary.json for the complete run.
  No E3D process is started. This test does not establish E3D session parity.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Scratch,
    [string]$Project,
    [string]$Bin
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'project_parity_fixture.ps1')
$Scratch = [IO.Path]::GetFullPath($Scratch)
if (Test-Path -LiteralPath $Scratch) { throw "Use a new Scratch directory: $Scratch" }
if (-not $Project) {
    if (-not $env:E3DIO_SAMPLES_AMS000) { throw 'Supply -Project or set E3DIO_SAMPLES_AMS000' }
    $Project = Split-Path $env:E3DIO_SAMPLES_AMS000 -Parent
}
$Project = (Resolve-Path -LiteralPath $Project).ProviderPath
$io = Join-Path $Scratch 'io'
$copy = Join-Path $io (Split-Path $Project -Leaf)
$schema = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\schema\e3d31')).ProviderPath
$prepare = Join-Path $PSScriptRoot 'project_parity.ps1'
$cases = @(
    'parity_cases/project/a-wide-pipe-1-member'
    'parity_cases/project/a-wide-pipe-20-members'
    'parity_cases/project/a-pipe-cascade-observe'
    'parity_cases/project/a-pipe-cascade-e3d-set'
    'project_parity_cases/b-empty-bran-spamap'
    'project_parity_cases/b-fitted-bran-spamap'
    'project_parity_cases/d-conn-ph-nozz'
    'project_parity_cases/d-conn-pt-tee'
)

function Read-Element($Run, $Db, $RefNo, $Noun) {
    $output = Join-Path $Run.Directory "$Noun.json"
    & $Run.Descriptor extract --db $Db --refno $RefNo --schema $schema > $output
    if ($LASTEXITCODE) { throw "Cannot read $Noun $RefNo in $Db" }
    $element = Get-Content -LiteralPath $output -Raw | ConvertFrom-Json -NoEnumerate
    if ($element.noun_name -cne $Noun -or $element.refno.display -cne $RefNo) {
        throw "Expected $Noun $RefNo in $output"
    }
    $element
}

function Test-BranchCommit($Run, $ReportPath, $Report, $Ops, $Paths, $Before, $After) {
    if ($Ops.kind -cne 'create_branch' -or -not $Report.branch -or $Report.parent_pipe -cne $Run.Target -or
        $Report.peer_commits.Count -ne ($Paths.Count - 1)) {
        throw "Unexpected branch or peer list in $ReportPath"
    }
    if (!$Report.journal -or !$Report.journal.StartsWith("$ReportPath.", [StringComparison]::Ordinal) -or
        !$Report.journal.EndsWith('.journal.jsonl', [StringComparison]::Ordinal)) { throw 'Missing journal path' }
    $journalPath = Join-Path $Run.Directory 'journal-verified.json'
    & $Run.Descriptor verify-recovery --root $copy --schema $schema --journal $Report.journal > $journalPath
    if ($LASTEXITCODE) { throw "Journal did not verify: $journalPath" }
    $j = Get-Content -Raw -LiteralPath $journalPath | ConvertFrom-Json
    if ($j.status -cne 'verified' -or $j.replay_allowed -ne $false -or $j.databases.Count -ne $Paths.Count) {
        throw 'Wrong database set or verdict in journal'
    }
    $digests = foreach ($i in 1..2) {
        $file = Join-Path $Run.Directory "verified-$i.json"
        & $Run.Descriptor verify-recovery --root $copy --schema $schema --report $ReportPath > $file
        if ($LASTEXITCODE) { throw "Inspect $file before any further writes" }
        $proof = Get-Content -LiteralPath $file -Raw | ConvertFrom-Json -NoEnumerate
        if ($proof.status -cne 'verified' -or $proof.primary.content_status -cne 'matched' -or
            $proof.primary.actual_sesno -ne $After[0] -or $proof.primary.actual_parent_pipe -cne $Run.Target -or
            $proof.primary.branch -cne $Report.branch -or $proof.peers.Count -ne ($Paths.Count - 1) -or
            $proof.primary.href -cne $Ops.head.target -or $proof.primary.tref -cne $Ops.tail.target) {
            throw "Unexpected branch readback in $file"
        }
        if ($Paths.Count -eq 2) {
            $peer = $Report.peer_commits[0]
            $actual = $proof.peers[0]
            $target = if ($Ops.head.target) { $Ops.head.target } else { $Ops.tail.target }
            if (-not $target -or $peer.path -cne $Paths[1] -or $peer.previous_sesno -ne $Before[1] -or
                $peer.written_sesno -ne $After[1] -or $actual.content_status -cne 'matched' -or
                $actual.actual_sesno -ne $After[1] -or $actual.targets.Count -ne 1 -or
                $actual.targets[0].target -cne $target -or $actual.targets[0].actual_cref -cne $Report.branch) {
                throw "Unexpected peer session or CREF in $file"
            }
        }
        (Get-FileHash -LiteralPath $file).Hash
    }
    if ($digests[0] -cne $digests[1]) { throw "Readback changed between runs for $ReportPath" }
}

function Invoke-OfflineCase([string]$Case) {
    $name = Split-Path $Case -Leaf
    $dbs = @(Get-ProjectParityRelativePaths (Join-Path $Case 'dbs.txt'))
    $paths = @($dbs | ForEach-Object { Join-Path $copy $_ })
    $expectedDbs = if ($name -like 'd-*') { 2 } else { 1 }
    if ($paths.Count -ne $expectedDbs) { throw "Wrong database list in $Case" }
    $run = & $prepare -Case $Case -Project $Project -Scratch $Scratch -PrepareOnly -PassThru -Bin $Bin
    if ($LASTEXITCODE -or -not $run.Directory) { throw "Preparation failed for $name" }
    $dry = Get-Content -Raw -LiteralPath (Join-Path $run.Directory 'project.dry-run.json') | ConvertFrom-Json
    if ($dry.dry_run -isnot [bool] -or -not $dry.dry_run -or $dry.error -or
        $dry.ops_file -cne $run.OpsPath -or $dry.primary_path -cne $paths[0]) {
        throw "Unexpected dry-run report for $name"
    }
    $ops = Get-Content -LiteralPath $run.OpsPath -Raw | ConvertFrom-Json
    $before = @($paths | ForEach-Object { Get-ProjectLatestSession $run.Descriptor $_ })
    $reportPath = Join-Path $run.Directory 'project.report.json'
    $apply = @('project-apply', '--root', $io, '--project', 'AMS', '--mdb', '/ALL', '--schema', $schema,
        '--target', $run.Target, '--ops', $run.OpsPath, '--report', $reportPath)
    & $run.Writer @apply *> (Join-Path $run.Directory 'project.apply.txt')
    if ($LASTEXITCODE) { throw "Commit failed for $name. Inspect $($run.Directory) before any further writes." }
    $report = Get-Content -Raw -LiteralPath $reportPath | ConvertFrom-Json -NoEnumerate
    $hashes = @($paths | ForEach-Object { (Get-FileHash -LiteralPath $_).Hash })
    $after = @($paths | ForEach-Object { Get-ProjectLatestSession $run.Descriptor $_ })
    for ($i = 0; $i -lt $paths.Count; $i++) {
        if ($after[$i] -ne ($before[$i] + 1)) { throw "Expected one new session in $($paths[$i])" }
    }
    if ($report.dry_run -isnot [bool] -or $report.dry_run -or $report.error -or
        $report.ops_file -cne $run.OpsPath -or $report.primary_path -cne $paths[0] -or
        $report.commit.previous.sesno -ne $before[0] -or $report.commit.written.sesno -ne $after[0]) {
        throw "Unexpected commit in $reportPath"
    }

    if ($name -eq 'a-pipe-cascade-e3d-set') {
        if ($report.ops.Count -ne 2 -or $report.ops[0].op -cne 'set' -or $report.ops[1].op -cne 'insert' -or
            $report.ops[0].refno -cne $run.Target -or $report.ops[1].owner -cne $run.Target) {
            throw "Expected set and insert under the same PIPE in $reportPath"
        }
        $pipe = Read-Element $run $paths[0] $run.Target 'PIPE'
        if (($pipe.attributes | Where-Object name -eq TPRESS).value -ne 6.5 -or
            ($pipe.attributes | Where-Object name -eq PLANU).value -cne 'N1-PLANU') {
            throw "PIPE attributes missing in $($run.Directory)"
        }
        $id = $report.ops[1].refno
        $expected = $ops.ops[1].attrs.NAME
        $check = 'batch'
    } else {
        Test-BranchCommit $run $reportPath $report $ops $paths $before $after
        $id = $report.branch
        $expected = $ops.name
        $check = 'verified'
    }
    $branch = Read-Element $run $paths[0] $id 'BRAN'
    $actual = ($branch.attributes | Where-Object name -eq NAME).value
    if (-not $expected -or $actual -cne $expected) { throw "BRAN $id expected $expected, got $actual" }
    $entries = $null
    if ($name -like 'b-*') {
        $flags = foreach ($cat in $report.catalogues_mounted) { '--catalogue'; $cat }
        $out = Join-Path $run.Directory 'spamap-check.json'
        & $run.Descriptor spamap-check --input $paths[0] --refno $id --schema $schema --rules confirmed @flags > $out
        if ($LASTEXITCODE) { throw "SPAMAP readback failed in $out" }
        $sc = Get-Content -Raw -LiteralPath $out | ConvertFrom-Json -NoEnumerate
        $count = if ($name -eq 'b-empty-bran-spamap') { 1 } else { 2 }
        Assert-ProjectSpamap $sc $paths[0] $id $after[0] $count
        $entries = $sc.databases[0].entries
        if ($entries -ne $count) { throw "Expected exactly $count SPAMAP entries in $out" }
        if ($count -eq 2) {
            $elbo = Read-Element $run $paths[0] $report.members[0].refno 'ELBO'
            if (($elbo.attributes | Where-Object name -eq NAME).value -cne $ops.members[0].name) {
                throw "Unexpected ELBO name for $name"
            }
        }
    }
    $post = @($paths | ForEach-Object { (Get-FileHash -LiteralPath $_).Hash })
    if (($post -join ',') -cne ($hashes -join ',')) { throw "Readback modified a database for $name" }
    $row = [pscustomobject]@{
        caseName=$name; directory=$run.Directory; dbs=$dbs; before=$before; after=$after; sha256=$hashes
        branch=$id; name=$actual; entries=$entries; header=$branch.format_word_10; verify=$check
    }
    $row | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $run.Directory 'result.json') -Encoding utf8
    Write-Host "PASS $name  sessions $before -> $after  BRAN $id  $check"
    $row
}

$original = @{}
foreach ($case in $cases) {
    foreach ($db in Get-ProjectParityRelativePaths (Join-Path $PSScriptRoot "$case/dbs.txt")) {
        $original[$db] = (Get-FileHash -LiteralPath (Join-Path $Project $db)).Hash
    }
}
try {
    $rows = @(foreach ($case in $cases) { Invoke-OfflineCase (Join-Path $PSScriptRoot $case) })
} finally {
    foreach ($db in $original.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $Project $db)).Hash -cne $original[$db]) {
            throw "Source database changed: $db"
        }
    }
}
if ($rows.Count -ne 8) { throw 'Incomplete offline results' }
$rows | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $Scratch 'summary.json') -Encoding utf8
Write-Output "PASS 8 offline IO commits. Results in $Scratch\summary.json. E3D parity was not tested."
