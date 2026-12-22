# Isolated preflight verifier regression. No native process is launched.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$tmp = [IO.Path]::GetTempPath()
Assert-X5Environment $tmp
$root = Join-Path $tmp ('x5-preflight-' + [guid]::NewGuid().ToString('N'))
$install = Join-Path $root 'install'
$bin = Join-Path $root 'bin'
$project = Join-Path $root 'project'
$runner = Join-Path $root 'test.cmd'
$dirs = @($root, $install, $bin, $project, "$project\ams000")
foreach ($dir in $dirs) {
    Assert-NoReparse $dir
    $null = New-Item -ItemType Directory -Path $dir
}
$files = @("$install\des.exe", "$install\core.dll", "$install\Core3D.dll", $runner,
    "$bin\e3d-descriptor.exe", "$bin\e3d-write.exe", "$project\evarsAvevaMarineSample.bat",
    "$project\ams000\ams7999_0001", "$project\ams000\amssys", "$project\ams000\amscom")
foreach ($file in $files) { [IO.File]::WriteAllText($file, [IO.Path]::GetFileName($file)) }
$hashes = Get-FileHash -LiteralPath $files
$hashes | Select-Object Path,Hash | ConvertTo-Json | Set-Content "$root\inputs.json" -Encoding utf8NoBOM
$nonce = [guid]::NewGuid().ToString('N')
@("PARITY-BEGIN $nonce", "PIPE /1WCC1135", "Ref =24383/66458", "Type PIPE", "PARITY-END $nonce") |
    Set-Content "$root\read.log" -Encoding ascii
@{ready=$true;session=242;runner_exit=0;install=$install;token=$nonce;
    core_sha256=$hashes[1].Hash;core3d_sha256=$hashes[2].Hash} |
    ConvertTo-Json | Set-Content "$root\preflight.json" -Encoding utf8NoBOM
$trace = Join-Path $root 'runtime.jsonl'
$pidFile = Join-Path $root 'runner.pid'
$loaded = @(
    '{"macro":"read.mac","pid":456}'
    (@{module="core.dll";sha256=$hashes[1].Hash} | ConvertTo-Json -Compress)
    (@{module="Core3D.dll";sha256=$hashes[2].Hash} | ConvertTo-Json -Compress)
    '{"exit":0}'
) -join [Environment]::NewLine
[IO.File]::WriteAllText($pidFile, "456")
[IO.File]::WriteAllText($trace, $loaded)
Assert-X5Preflight $root $install $runner $project $bin
$wrongRuntime = @(
    $loaded.Replace('456', '0')
    $loaded.Replace('"pid":456', '"pid":1,"pid":456')
    $loaded.Replace('"pid":456', '"pid":true')
    $loaded.Replace('read.mac', 'run.mac')
    $loaded.Replace('"exit":0', '"exit":false')
    $loaded.Replace('Core3D.dll', 'core.dll')
    $loaded.Replace($hashes[1].Hash, $hashes[2].Hash)
    ($loaded + [Environment]::NewLine + '{"exit":0}')
)
foreach ($invalid in $wrongRuntime) {
    [IO.File]::WriteAllText($trace, $invalid)
    try { Assert-X5Preflight $root $install $runner $project $bin }
    catch { if ($_.Exception.Message -like 'Invalid X5 runtime*') { continue }; throw }
    throw 'Accepted invalid loaded modules or process'
}
[IO.File]::WriteAllText($trace, $loaded)
[IO.File]::WriteAllText($pidFile, "457")
try { Assert-X5Preflight $root $install $runner $project $bin; throw 'Accepted mismatched PID' }
catch { if ($_.Exception.Message -notlike 'Invalid X5 runtime*') { throw } }
[IO.File]::WriteAllText($pidFile, "456")
Assert-X5Preflight $root $install $runner $project $bin
foreach ($file in $files) {
    $before = [IO.File]::ReadAllBytes($file)
    [IO.File]::AppendAllText($file, 'different')
    $rejected = $false
    try { Assert-X5Preflight $root $install $runner $project $bin }
    catch {
        if ($_.Exception.Message -notlike 'Changed native input *') { throw }
        $rejected = $true
    } finally { [IO.File]::WriteAllBytes($file, $before) }
    if (!$rejected) { throw "Preflight accepted changed input $file" }
}
Assert-X5Preflight $root $install $runner $project $bin
$log = Join-Path $root 'read.log'
$valid = [IO.File]::ReadAllBytes($log)
$begin = "PARITY-BEGIN $nonce"
$end = "PARITY-END $nonce"
$ref = 'Ref =24383/66458'
$bad = @(
    "$ref`nType PIPE`n$begin`n$end"
    "$begin`n$ref`nRef =24383/111`nType PIPE`n$end"
    "$begin`n$ref`nType PIPE`nType BRAN`n$end"
    "$begin`n$ref`nType PIPE`n$end`n$begin"
    "$begin`n$ref`nType PIPE`n$end`nPML-ERR"
    "$begin`n$ref`nType PIPE`n(1,2)`n$end"
    "$begin`n$ref`nType PIPE`nPARITY-END 0000"
    "$begin`n$ref`nType PIPE`n$ref`n$end"
    "$begin`n$ref`nType PIPE`nType PIPE`n$end"
    "$begin`nRef`n=24383/66458`nType PIPE`n$end"
)
try {
    foreach ($text in $bad) {
        [IO.File]::WriteAllText($log, $text)
        try { Assert-X5Preflight $root $install $runner $project $bin }
        catch {
            if ($_.Exception.Message -ne 'Preflight does not identify a successful read-only TTY') { throw }
            continue
        }
        throw "Preflight accepted an ambiguous TTY log: $text"
    }
} finally { [IO.File]::WriteAllBytes($log, $valid) }
Assert-X5Preflight $root $install $runner $project $bin
"PASS isolated preflight control, 10 changed inputs, $($bad.Count) invalid logs and $($wrongRuntime.Count + 1) invalid runtime records"
