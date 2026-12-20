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
'PASS isolated preflight control and all 10 changed inputs'
