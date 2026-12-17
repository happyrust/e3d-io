# Standalone offline fixture. No E3D installation or project is required.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/v2_evidence.ps1"
$root = Join-Path ([IO.Path]::GetTempPath()) ("v2-evidence-" + [guid]::NewGuid().ToString('N'))
$base = 'D:\original\live'
$relative = 'AvevaMarineSample\ams000\ams7999_0001'
$branch = '24383/101743'
$second = 'x5-v2\run-' + ('a' * 32)
function Write-FixtureJson($path,$data) {
    ConvertTo-Json -InputObject $data -Depth 12 | Set-Content -LiteralPath $path -Encoding utf8NoBOM
}
function Write-FixtureRound([int]$Number, [int]$Native) {
    $directory = if ($Number -eq 1) { 'x5-v2' } else { $second }
    $p = Join-Path "$root\live" $directory
    $null = [IO.Directory]::CreateDirectory($p)
    $token = ([string]$Number) * 32
    $different = $Native -ne 1
    Write-FixtureJson "$root\round-$Number.json" @{round=$Number;exit=[int]$different;directory=$directory}
    $counts = @{}
    foreach ($s in 'session','page0','base','elements','record','table','page1') {
        $counts[$s] = @{diffs=0;unexempted=0}
    }
    $changes = @()
    if ($different) {
        $counts.record = @{diffs=1;unexempted=1}
        $changes += @{key='explicit:CACHID';noun='BRAN';refno=$branch;exempt=$false;a=@(3072,$Native);b=@(3072,1)}
    }
    Write-FixtureJson "$p\diff_ams7999_0001.json" @{
        input_a="$base\e3d\$relative";input_b="$base\io\$relative";session_a=243;session_b=243
        summary=@{pass=(!$different);scopes=$counts}
        content=@{record=@{compared=2;diffs=$changes;diff_count=$changes.Count;unexempted_count=$changes.Count}}
    }
    Write-FixtureJson "$p\project.report.json" @{
        primary_path="$base\io\$relative";ops_file="$base\$directory\project.ops.json"
        dry_run=$false;primary_dbno=7999;project='AMS';mdb='/ALL'
        commit=@{previous=@{sesno=242};written=@{sesno=243}}
        ops=@(@{noun='BRAN';op='insert';owner='24383/66458';refno=$branch})
    }
    foreach ($side in 'io','e3d') {
        $val = if ($side -eq 'io') { 1 } else { $Native }
        Write-FixtureJson "$p\$side-v2-branch.json" @{
            noun_name='BRAN';refno=@{display=$branch}
            attributes=@(@{name='NAME';value='/E3DIO-X5-V2-BRAN'},@{name='CACHID';value=$val;status=@{kind='decoded_explicit'}})
        }
    }
    'fixture' | Set-Content "$p\project.ops.json"
    @(('$P PARITY-BEGIN '+$token), ('$P PARITY-END '+$token)) | Set-Content "$p\e3d.mac"
    @("PARITY-BEGIN $token","PARITY-END $token") | Set-Content "$p\e3d.log"
}
function Assert-InvalidFixture([string]$Name) {
    try { $null = Get-V2Summary $root } catch { return }
    throw "Accepted invalid evidence $Name"
}
try {
    Write-FixtureRound 1 1
    Write-FixtureJson "$root\inputs.json" @{repeat=1;base=242;version='3.1.9.0';install='D:\runtime';files=@('fixture');sha256=@(('A'*64))}
    if ((Get-V2Summary $root).exit -ne 0) { throw 'Exact comparison failed' }
    $meta = Read-V2Json "$root\inputs.json"
    $meta.repeat = 2
    Write-FixtureJson "$root\inputs.json" $meta
    Assert-InvalidFixture 'interrupted'
    Write-FixtureRound 2 22862713
    $r = Get-V2Summary $root
    if ($r.exit -ne 1 -or $r.passed -ne 1 -or $r.failed -ne 1 -or $r.cache_differences -ne 1 -or
        $r.writer_record_variants -ne 1 -or $r.native_values.Count -ne 2) { throw 'Wrong mixed comparison' }
    $p = Join-Path "$root\live" $second
    foreach ($fault in 'duplicate','missing','unjudged','wrongDb','wrongSession','wrongOwner','missingCount','wrongWord','wrongCache','changedOps','badMarker','wrongExit','invalidPath','differentRun','badMacro') {
        $row = Read-V2Json "$root\round-2.json"
        $diff = Read-V2Json "$p\diff_ams7999_0001.json"
        $commit = Read-V2Json "$p\project.report.json"
        switch ($fault) {
            duplicate { $row.directory='x5-v2'; $row.exit=0 }
            missing { Remove-Item -LiteralPath "$p\io-v2-branch.json" }
            unjudged { $row.exit=2 }
            wrongDb { $diff.input_b=$diff.input_a }
            wrongSession { $diff.session_b=244 }
            wrongOwner { $commit.ops[0].owner='24383/1' }
            missingCount { $diff.content.record.PSObject.Properties.Remove('diff_count') }
            wrongWord { $diff.content.record.diffs[0].b[0]=18 }
            wrongCache { $diff.content.record.diffs[0].a[1]=1 }
            changedOps { 'different' | Set-Content "$p\project.ops.json" }
            badMarker { Get-Content "$p\e3d.log" -First 1 | ForEach-Object { $dupe=$_ }; Add-Content "$p\e3d.log" $dupe }
            differentRun {
                $diff.input_a=$diff.input_a.Replace('original','another')
                $diff.input_b=$diff.input_b.Replace('original','another')
                $commit.primary_path=$diff.input_b
                $commit.ops_file=$commit.ops_file.Replace('original','another')
            }
            badMacro { Add-Content "$p\e3d.mac" '$P PARITY-END wrong' }
            wrongExit { $row.exit=0 }
            invalidPath { $row.directory='x5-v2\..\outside' }
        }
        Write-FixtureJson "$root\round-2.json" $row
        Write-FixtureJson "$p\diff_ams7999_0001.json" $diff
        Write-FixtureJson "$p\project.report.json" $commit
        Assert-InvalidFixture $fault
        Write-FixtureRound 2 22862713
    }
    if ((Get-V2Summary $root).exit -ne 1) { throw 'Cannot re-evaluate restored evidence' }
    'PASS exact, mixed, relocated, interrupted and 15 invalid V2 evidence cases'
} finally {
    $item = Get-Item -LiteralPath $root -ErrorAction SilentlyContinue
    if ($item -and $item.Parent.FullName -eq [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') -and
        $item.Name -match '^v2-evidence-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $item.FullName -Recurse -Force
    }
}
