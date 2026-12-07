<#
.SYNOPSIS
  B1 create probe (docs/plans/2026-12-03-full-database-write-out-plan.md §4 B1): has AVEVA
  Administration create databases on a copy of the frozen sample project, keeps the files
  it wrote, and lines them up word by word.

.DESCRIPTION
  Every tools/e3d/create_probes/run-*.mac is one Administration session. For each run:
  1. the project copy under $Scratch\project is reset from -Project (robocopy /MIR), so
     every run starts from the same system database;
  2. the macro ({{LOG}} filled in) is called with $M from the entry macro of
     adm.exe -batch -tty, started through gen-model's scripts/e3d/run_admin_entrymacro.bat,
     and the session ends with FINISH;
  3. every file that is new in the copy's ams000 afterwards is copied to
     $Scratch\out\<run>\, and every file whose length or write time changed is listed
     (the launcher leaves the session's stdout, stderr and aveva.log in
     $Scratch\out\<run>\admin-session\);
  4. the macro's log must hold B1-DONE and no B1-ERROR.
  Then (and with -CompareOnly <dir> alone, on an earlier $Scratch\out, or -Compare <file,...>
  alone, on database files named one by one) every database file
  is cut into 512-word pages and each (page, word) that is non-zero in any of them gets
  one row in words.tsv:
    const   the same value in every probe file
    repeat  run-a\ams6901_0001 and run-b\ams6901_0001 (one command, two creations) differ
    param   the two creations agree but the variants do not
  with the value of each file, and the reference file -Reference beside them.
  $Scratch\results.json records the hashes. -Project and -Reference are only read; the
  frozen-sample guard tools/mission/check-samples.ps1 runs before and after.

  Exit 0 when every run finished and wrote its databases, 1 otherwise.

.EXAMPLE
  pwsh -NoProfile -File tools/e3d/create_probe.ps1
  pwsh -NoProfile -File tools/e3d/create_probe.ps1 -CompareOnly D:\e3dio-b1\out
  pwsh -NoProfile -File tools/e3d/create_probe.ps1 -Compare D:\a\ams0001_0001,D:\b\aps0101_0001 -Scratch D:\e3dio-b1\static
#>
[CmdletBinding()]
param(
    [string]$Project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample',
    [string]$ProjectCode = 'AMS',
    [string]$Scratch = 'D:\e3dio-b1',
    [string]$Probes = (Join-Path $PSScriptRoot 'create_probes'),
    [string]$GenModel = 'D:\work\plant-code\old\gen-model',
    [string]$AdminDir = 'E:\reverse\e3d\admin180_runtime\Administration1.8',
    [string]$Reference = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams0001_0001',
    [string]$RepeatA = 'run-a\ams6901_0001',
    [string]$RepeatB = 'run-b\ams6901_0001',
    [int]$TimeoutSeconds = 300,
    [string]$CompareOnly,
    [string[]]$Compare = @()
)

$ErrorActionPreference = 'Stop'
$crate = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$utf8 = [Text.UTF8Encoding]::new($false)
$projectName = Split-Path $Project -Leaf
$projectsDir = Join-Path $Scratch 'project'
$projectCopy = Join-Path $projectsDir $projectName
# pwsh -File passes -Compare a,b as the single string 'a,b'.
$Compare = @($Compare | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
if ($Compare -and $CompareOnly) { throw '-Compare and -CompareOnly both say which files to compare; give one' }
$outDir = if ($CompareOnly) { $CompareOnly } else { Join-Path $Scratch 'out' }
$launcher = Join-Path $GenModel 'scripts\e3d\run_admin_entrymacro.bat'

function Invoke-SampleGuard([string]$when) {
    $out = & pwsh -NoProfile -File (Join-Path $crate 'tools\mission\check-samples.ps1') 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "frozen samples drifted $when (check-samples exit $LASTEXITCODE):`n$out" }
    Write-Output "frozen samples unchanged $when"
}

function Get-Listing([string]$dir) {
    $map = @{}
    foreach ($f in Get-ChildItem -LiteralPath $dir -File) { $map[$f.Name] = "$($f.Length)/$($f.LastWriteTimeUtc.Ticks)" }
    $map
}

function Read-Words([string]$path) {
    $bytes = [IO.File]::ReadAllBytes($path)
    $words = [uint32[]]::new($bytes.Length / 4)
    for ($i = 0; $i -lt $words.Length; $i++) {
        $o = 4 * $i
        $words[$i] = ([uint32]$bytes[$o] -shl 24) -bor ([uint32]$bytes[$o + 1] -shl 16) -bor ([uint32]$bytes[$o + 2] -shl 8) -bor [uint32]$bytes[$o + 3]
    }
    , $words
}

$runs = @()
if (-not $CompareOnly -and -not $Compare) {
    foreach ($required in @($Project, $Probes, $launcher, (Join-Path $AdminDir 'adm.exe'), $Reference)) {
        if (-not (Test-Path -LiteralPath $required)) { throw "missing: $required" }
    }
    $busy = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($busy) { throw ('an AVEVA process is running: ' + (($busy | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
    # cmd.exe expands no variable longer than 8191 characters (parity_matrix.ps1).
    $seen = @{}
    $env:PATH = (@($env:PATH -split ';') | Where-Object { $_ -and -not $seen.ContainsKey($_.TrimEnd('\').ToLowerInvariant()) -and (Test-Path -LiteralPath $_) } | ForEach-Object { $seen[$_.TrimEnd('\').ToLowerInvariant()] = $true; $_ }) -join ';'
    if ($env:PATH.Length -gt 7000) { throw "PATH is still $($env:PATH.Length) characters after de-duplication" }
    Invoke-SampleGuard 'before the runs'
    $macros = @(Get-ChildItem -LiteralPath $Probes -Filter 'run-*.mac' | Sort-Object Name)
    if (-not $macros) { throw "no run-*.mac under $Probes" }
    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Force $outDir, $projectCopy | Out-Null

    foreach ($macro in $macros) {
        $run = $macro.BaseName
        $runOut = Join-Path $outDir $run
        New-Item -ItemType Directory -Force $runOut | Out-Null
        $timer = [Diagnostics.Stopwatch]::StartNew()
        # 1. The same starting project for every run.
        robocopy $Project $projectCopy /MIR /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
        $db000 = Join-Path $projectCopy (Get-ChildItem -LiteralPath $projectCopy -Directory | Where-Object Name -match '000$' | Select-Object -First 1).Name
        $before = Get-Listing $db000

        # 2. The session.
        $log = Join-Path $runOut 'admin_pml.log'
        $rendered = Join-Path $runOut "$run.mac"
        $text = (Get-Content -LiteralPath $macro.FullName -Raw).Replace('{{LOG}}', $log.Replace('\', '/'))
        if ($text -match '\{\{[A-Z]+\}\}') { throw "$($macro.Name) still has a placeholder: $($Matches[0])" }
        Set-Content -LiteralPath $rendered -Value $text -Encoding ASCII
        # Run as the entry macro itself, the administration commands are syntax errors
        # ((47,15) on CREATE TEAM, 2026-12-06); called from it with $M they are not.
        $entry = Join-Path $runOut 'entry.mac'
        Set-Content -LiteralPath $entry -Encoding ASCII -Value @(('$M "' + $rendered.Replace('\', '/') + '"'), 'FINISH')
        $saved = @{}
        foreach ($name in @('L3_E3D_INSTALL_DIR', 'L3_E3D_PROJECTS_DIR', 'L3_E3D_PROJECT', 'L3_E3D_PROJECT_NAME', 'L3_E3D_PID_FILE', 'L3_E3D_TIMEOUT_SECONDS', 'AVEVA_LICENSE_SERVER_LIST', 'AVEVA_CONNECT_LOGIN', 'AVEVA_CONNECT_ACCESS_TOKEN', 'AVEVA_CONNECT_REFRESH_TOKEN')) {
            $saved[$name] = [Environment]::GetEnvironmentVariable($name)
        }
        try {
            $env:L3_E3D_INSTALL_DIR = $AdminDir
            $env:L3_E3D_PROJECTS_DIR = $projectsDir
            $env:L3_E3D_PROJECT = $ProjectCode
            $env:L3_E3D_PROJECT_NAME = $projectName
            $env:L3_E3D_PID_FILE = Join-Path $runOut 'adm.pid'
            $env:L3_E3D_TIMEOUT_SECONDS = [string]$TimeoutSeconds
            # gen-model's local configs blank these four for the administration module.
            foreach ($name in @('AVEVA_LICENSE_SERVER_LIST', 'AVEVA_CONNECT_LOGIN', 'AVEVA_CONNECT_ACCESS_TOKEN', 'AVEVA_CONNECT_REFRESH_TOKEN')) { [Environment]::SetEnvironmentVariable($name, $null) }
            $console = & cmd.exe /c "`"$launcher`" `"$($entry.Replace('\', '/'))`"" 2>&1 | Out-String
            $exit = $LASTEXITCODE
        } finally {
            foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
        }
        [IO.File]::WriteAllText((Join-Path $runOut 'launcher.txt'), $console, $utf8)

        # 3. What the session wrote.
        $after = Get-Listing $db000
        $new = @($after.Keys | Where-Object { -not $before.ContainsKey($_) } | Sort-Object)
        $changed = @($after.Keys | Where-Object { $before.ContainsKey($_) -and $before[$_] -ne $after[$_] } | Sort-Object)
        $removed = @($before.Keys | Where-Object { -not $after.ContainsKey($_) } | Sort-Object)
        $files = foreach ($name in $new) {
            $target = Join-Path $runOut $name
            Copy-Item -LiteralPath (Join-Path $db000 $name) $target
            [ordered]@{ file = "$run\$name"; bytes = (Get-Item -LiteralPath $target).Length; sha256 = (Get-FileHash -LiteralPath $target).Hash }
        }
        # 4. The verdict is the macro's own log.
        $logText = if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Raw } else { '' }
        $errors = @($logText -split '\r?\n' | Where-Object { $_ -match 'B1-ERROR' })
        $done = $logText -match "B1-DONE $run"
        $problem = if (-not $logText) { 'the macro wrote no log' } elseif ($errors) { $errors -join ' | ' } elseif (-not $done) { 'no B1-DONE in the log' } elseif (-not $new) { 'no new database file' } else { $null }
        $runs += [pscustomobject][ordered]@{
            run = $run; seconds = [Math]::Round($timer.Elapsed.TotalSeconds, 1); launcher_exit = $exit; ok = (-not $problem); problem = $problem
            new_files = @($files); changed_files = $changed; removed_files = $removed
        }
        Write-Output "=== $run $(if ($problem) { 'FAILED: ' + $problem } else { 'ok' }) in $([Math]::Round($timer.Elapsed.TotalSeconds, 1)) s; new: $($new -join ', '); changed: $($changed -join ', ')"
    }
    $leftover = @(Get-Process adm, des, mon, pdmsconsole -ErrorAction SilentlyContinue)
    if ($leftover) { Write-Output ('left running: ' + (($leftover | ForEach-Object { "$($_.Name) pid=$($_.Id)" }) -join ', ')) }
}

# Word table over every database file the round wrote, or the ones -Compare names.
$dbFiles = if ($Compare) { @($Compare | ForEach-Object { Get-Item -LiteralPath $_ }) } else { @(Get-ChildItem -LiteralPath $outDir -Recurse -File | Where-Object { $_.Name -match '_\d{4}$' } | Sort-Object FullName) }
if (-not $dbFiles -and ($CompareOnly -or $Compare)) { throw "no database file under $outDir" }
$counts = [ordered]@{ const = 0; repeat = 0; param = 0 }
$labels = @()
# A live round whose sessions wrote no database still records its runs.
if ($dbFiles) {
    $label = { param($file) if ($Compare) { $file.Name } else { $file.FullName.Substring($outDir.TrimEnd('\').Length + 1) } }
    $labels = @($dbFiles | ForEach-Object { & $label $_ })
    if (@($labels | Select-Object -Unique).Count -ne $labels.Count) { throw ('two files to compare share a name: ' + ($labels -join ', ')) }
    $words = @{}
    for ($i = 0; $i -lt $dbFiles.Count; $i++) { $words[$labels[$i]] = Read-Words $dbFiles[$i].FullName }
    $refWords = Read-Words $Reference
    $maxWords = (@($words.Values | ForEach-Object { $_.Length }) + $refWords.Length | Measure-Object -Maximum).Maximum
    $header = @('page', 'word', 'class') + $labels + @('reference')
    $rows = [Collections.Generic.List[string]]::new()
    $rows.Add($header -join "`t")
    $fmt = { param($w, $i) if ($i -lt $w.Length) { '0x{0:X8}' -f $w[$i] } else { '-' } }
    for ($i = 0; $i -lt $maxWords; $i++) {
        $values = @($labels | ForEach-Object { & $fmt $words[$_] $i })
        $ref = & $fmt $refWords $i
        if (-not (@($values + $ref) | Where-Object { $_ -ne '0x00000000' -and $_ -ne '-' })) { continue }
        $class = if (@($values | Select-Object -Unique).Count -eq 1) { 'const' }
            elseif ($words.ContainsKey($RepeatA) -and $words.ContainsKey($RepeatB) -and ((& $fmt $words[$RepeatA] $i) -ne (& $fmt $words[$RepeatB] $i))) { 'repeat' }
            else { 'param' }
        $counts[$class]++
        $rows.Add((@([int][Math]::Floor($i / 512), ($i % 512), $class) + $values + $ref) -join "`t")
    }
    [IO.File]::WriteAllLines((Join-Path $Scratch 'words.tsv'), $rows, $utf8)
}

$summary = [ordered]@{
    schema = 'e3dio-create-probe/v1'
    finished_at = [DateTimeOffset]::Now.ToString('o')
    admin = $AdminDir
    project = $Project
    reference = [ordered]@{ file = $Reference; bytes = (Get-Item -LiteralPath $Reference).Length; sha256 = (Get-FileHash -LiteralPath $Reference).Hash }
    runs = $runs
    files = @($dbFiles | ForEach-Object { [ordered]@{ file = $(if ($Compare) { $_.FullName } else { & $label $_ }); bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash } })
    word_classes = $counts
}
[IO.File]::WriteAllText((Join-Path $Scratch 'results.json'), (ConvertTo-Json -InputObject $summary -Depth 6), $utf8)
Write-Output ("files: " + $(if ($labels) { $labels -join ', ' } else { 'none' }))
if ($labels) { Write-Output ("non-zero words: const $($counts.const), param $($counts.param), repeat $($counts.repeat); table $(Join-Path $Scratch 'words.tsv')") }
if (-not $CompareOnly -and -not $Compare) {
    Invoke-SampleGuard 'after the runs'
    if (@($runs | Where-Object { -not $_.ok }).Count) { exit 1 }
}
exit 0
