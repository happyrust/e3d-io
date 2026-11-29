<#
.SYNOPSIS
  Show what a write-side test puts in its temporary directory.

.DESCRIPTION
  The fixture rule for this project: a write test copies the one database it
  works on (DbCopy::of), never a whole project tree, and never more than one
  database per copy. That is a property of the running test, not of the source
  text, so it is observed here: TMP/TEMP point at a scratch directory, a
  filesystem watcher records everything that appears, and each
  `e3d-io-write-*` directory is reported with the files it held.

  A directory holding two databases, or holding a file that also lives in
  `ams000` / `TES000` beyond the one database, fails the run (exit 1). Files
  the test itself writes (`*.ops.json`, `*.report.json`) are expected and are
  listed but not counted as fixtures.

.EXAMPLE
  pwsh -NoProfile -File tools/mission/audit-fixtures.ps1

.EXAMPLE
  pwsh -NoProfile -File tools/mission/audit-fixtures.ps1 -Target write_stage10_bucket,write_stage5_text
#>
[CmdletBinding()]
param(
    # Write-side test targets. Default: every tests/write_stage*.rs.
    [string[]]$Target,

    # proptest cases per property, to keep the run short. The tests themselves
    # are not edited.
    [int]$ProptestCases = 8,

    [string]$ScratchRoot = 'D:\e3dio-tmp'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location -LiteralPath $repo

# With -File the list arrives as one comma-joined string.
$Target = @($Target | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ($Target.Count -eq 0) {
    $Target = @(Get-ChildItem -LiteralPath (Join-Path $repo 'tests') -Filter 'write_stage*.rs' |
        ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_.Name) } | Sort-Object)
}

# Every file name that lives in the two project directories: a copy directory
# holding one of these holds a database or a project file, not something the
# test wrote.
$projectNames = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($dir in @('D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000', 'D:\AVEVA\Projects\E3D3.1\TEST\TES000')) {
    foreach ($file in Get-ChildItem -LiteralPath $dir -Recurse -File -Force) { [void]$projectNames.Add($file.Name) }
}

# A PowerShell script block registered on a .NET event needs a runspace that
# the watcher's thread does not have; a C# handler does not.
$source = @'
using System;
using System.IO;
using System.Text;

public sealed class FixturePathSpy : IDisposable
{
    private readonly FileSystemWatcher _watcher;
    private readonly StreamWriter _log;
    private readonly object _gate = new object();

    public FixturePathSpy(string dir, string logPath)
    {
        _log = new StreamWriter(new FileStream(logPath, FileMode.Create, FileAccess.Write, FileShare.ReadWrite), new UTF8Encoding(false));
        _watcher = new FileSystemWatcher(dir, "*")
        {
            IncludeSubdirectories = true,
            NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName | NotifyFilters.Size,
        };
        _watcher.Created += On;
        _watcher.Changed += On;
        _watcher.Deleted += On;
        _watcher.EnableRaisingEvents = true;
    }

    private void On(object sender, FileSystemEventArgs e)
    {
        lock (_gate)
        {
            try { _log.WriteLine(e.ChangeType + "\t" + e.FullPath); _log.Flush(); } catch { }
        }
    }

    public void Dispose()
    {
        _watcher.EnableRaisingEvents = false;
        _watcher.Dispose();
        lock (_gate) { _log.Flush(); _log.Dispose(); }
    }
}
'@
if (-not ('FixturePathSpy' -as [type])) { Add-Type -TypeDefinition $source -Language CSharp }

$violations = 0
$summaries = @()

foreach ($name in $Target) {
    $root = Join-Path $ScratchRoot ("fixture-audit-" + $name)
    if (Test-Path -LiteralPath $root) { Remove-Item -Recurse -Force -LiteralPath $root }
    New-Item -ItemType Directory -Force -Path $root | Out-Null

    $env:TMP = $root
    $env:TEMP = $root
    $env:CARGO_TARGET_DIR = 'D:\Rust\target'
    $env:PROPTEST_CASES = "$ProptestCases"

    $log = Join-Path $root 'events.txt'
    $spy = [FixturePathSpy]::new($root, $log)
    & cargo test --test $name *> (Join-Path $root 'test.log')
    $code = $LASTEXITCODE
    Start-Sleep -Milliseconds 300
    $spy.Dispose()

    # Group the observed paths by the copy directory they sit in.
    $dirs = @{}
    foreach ($line in (Get-Content -LiteralPath $log -ErrorAction SilentlyContinue)) {
        if ($line -notmatch '(?<dir>.*\\e3d-io-write-[^\\]+)(?:\\(?<rest>.*))?$') { continue }
        $dirName = $Matches['dir']
        $rest = $Matches['rest']
        if (-not $dirs.ContainsKey($dirName)) { $dirs[$dirName] = [System.Collections.Generic.HashSet[string]]::new() }
        if ($rest) { [void]$dirs[$dirName].Add($rest) }
    }

    $maxDb = 0
    $maxFiles = 0
    $bad = @()
    foreach ($key in $dirs.Keys) {
        $names = @($dirs[$key])
        $databases = @($names | Where-Object { $projectNames.Contains($_) })
        if ($databases.Count -gt $maxDb) { $maxDb = $databases.Count }
        if ($names.Count -gt $maxFiles) { $maxFiles = $names.Count }
        if ($databases.Count -gt 1) { $bad += "$key holds $($databases.Count) project files: $($databases -join ', ')" }
    }
    $leftovers = @(Get-ChildItem -LiteralPath $root -Force | Where-Object { $_.Name -notin @('events.txt', 'test.log') })
    if ($leftovers.Count -gt 0) { $bad += "left behind in $root : $($leftovers.Name -join ', ')" }
    if ($code -ne 0) { $bad += "cargo test exited $code" }

    $result = (Select-String -LiteralPath (Join-Path $root 'test.log') -Pattern 'test result').Line
    Write-Output "=== $name ==="
    Write-Output "  $result"
    Write-Output ("  copy directories: {0}; most project files in one: {1}; most files of any kind in one: {2}" -f $dirs.Count, $maxDb, $maxFiles)
    $copied = @($dirs.Values | ForEach-Object { $_ } | Where-Object { $projectNames.Contains($_) } | Sort-Object -Unique)
    Write-Output ("  project files copied: {0}" -f $(if ($copied.Count -gt 0) { $copied -join ', ' } else { '(none)' }))
    foreach ($problem in $bad) { Write-Output "  VIOLATION: $problem" }
    $violations += $bad.Count
    $summaries += [pscustomobject]@{ Target = $name; CopyDirs = $dirs.Count; MaxProjectFiles = $maxDb; MaxFiles = $maxFiles; Copied = ($copied -join ' ') }

    Remove-Item -Recurse -Force -LiteralPath $root
}

Write-Output ''
Write-Output '=== summary ==='
$summaries | Format-Table -AutoSize | Out-String -Width 200 | Write-Output

if ($violations -gt 0) {
    Write-Output "audit-fixtures: $violations violation(s): a copy directory held more than one project file, a test left its copy behind, or a target failed"
    exit 1
}
Write-Output 'audit-fixtures: every copy directory held at most one project file, and every test cleaned up after itself'
exit 0
