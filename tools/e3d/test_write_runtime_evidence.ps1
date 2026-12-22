# Offline counterpart to test_write_runtime_evidence.py. Keep JSONL bytes intact.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$temp = [IO.Path]::GetTempPath()
Assert-X5Environment $temp
$work = Join-Path $temp ('runtime-cases-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
$controls = Get-Content -Raw -LiteralPath "$PSScriptRoot/write_runtime_cases.json" -Encoding utf8 |
    ConvertFrom-Json -AsHashtable
$failures = @()
foreach ($name in $controls.cases.Keys) {
    $case = $controls.cases[$name]
    $source = $controls.source
    if ($case.Contains('replace')) {
        $from, $to = $case.replace
        if ($source.IndexOf($from, [StringComparison]::Ordinal) -lt 0) { throw "Missing test input for $name" }
        $source = $source.Replace($from, $to)
    }
    $utf8 = [Text.UTF8Encoding]::new($false)
    $traceEncoding = if ($case.utf16 -eq 'trace') { [Text.Encoding]::Unicode } else { $utf8 }
    $pidEncoding = if ($case.utf16 -eq 'pid') { [Text.Encoding]::Unicode } else { $utf8 }
    [IO.File]::WriteAllText("$work\runtime.jsonl", $source, $traceEncoding)
    [IO.File]::WriteAllText("$work\tty.pid", ($case.pid ?? '321'), $pidEncoding)
    try {
        Assert-X5RuntimeTrace $work $controls.core $controls.core3d 'run.mac' 'tty.pid'
        if (!$case.ok) { $failures += "$name accepted" }
    } catch {
        if ($case.ok -or $_.Exception.Message -notlike 'Invalid X5 runtime*') {
            $failures += "$name rejected with $($_.Exception.Message)"
        }
    }
}
if ($failures.Count) { throw ($failures -join [Environment]::NewLine) }
Write-Output "PASS $($controls.cases.Count) offline runtime controls"
