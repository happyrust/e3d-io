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
        session=@{diffs=@();unexempted=@()}
        page0=@{diffs=@();unexempted=@()}
        content=@{
            base_session=242
            base=@{diff_count=0;unexempted_count=0}
            elements=@{diff_count=0;unexempted_count=0;diffs=@()}
            table=@{diff_count=0;unexempted_count=0;diffs=@();compared=@(@{table='SPAMAP';diffs=0;unexempted=0})}
            page1=@{diff_count=0;unexempted_count=0;diffs=@()}
            record=@{compared=2;diffs=$changes;diff_count=$changes.Count;unexempted_count=$changes.Count}
        }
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
            noun_name='BRAN'; noun_hash=808220; format_word_10=537788416
            refno=@{display=$branch; word0=24383; word1=101743}
            attributes=@(
                @{name='NAME';value='/E3DIO-X5-V2-BRAN';status=@{kind='decoded_explicit'}}
                @{name='CACHID';value=$val;hash=62869719;storage_type_code=3;storage=@{storage_words=1};status=@{kind='decoded_explicit'}}
                @{name='HPOS';value=@(10000,9341.29,-4004.8);status=@{kind='decoded'}}
                @{name='TPOS';value=@(12000,9341.29,-4004.8);status=@{kind='decoded'}}
                @{name='HDIR';value=@(1,0,0);status=@{kind='decoded'}}
                @{name='TDIR';value=@(-1,0,0);status=@{kind='decoded'}}
                @{name='HCON';value=@{text='FBD';raw=534417};status=@{kind='decoded'}}
                @{name='TCON';value=@{text='FBD';raw=534417};status=@{kind='decoded'}}
                @{name='HSTU';value=@{display='13245/838807';word0=13245;word1=838807};status=@{kind='decoded'}}
                @{name='HBOR';value=65;status=@{kind='decoded'}}
                @{name='TBOR';value=65;status=@{kind='decoded'}}
                @{name='HREF';value=@{display='0/0';word0=0;word1=0};status=@{kind='decoded'}}
                @{name='TREF';value=@{display='0/0';word0=0;word1=0};status=@{kind='decoded'}}
                @{name='LHEA';value=$true;status=@{kind='decoded'}}
                @{name='LTAI';value=$true;status=@{kind='decoded'}}
            )
        }
    }
    $fixture = Resolve-ProjectParityFixture "$PSScriptRoot/parity_cases/project/x5-v2" @{}
    [IO.File]::WriteAllText("$p\project.ops.json", $fixture.Ops)
    New-ProjectParityMacro $fixture.Pml ("$base\$directory\e3d.log".Replace('\','/')) $token | Set-Content "$p\e3d.mac"
    @("PARITY-BEGIN $token","PIPE /1WCC1135","BRANCH /E3DIO-X5-V2-BRAN","PARITY-END $token") | Set-Content "$p\e3d.log"
}
function Assert-InvalidFixture([string]$Name) {
    try { $null = Get-V2Summary $root } catch { return }
    throw "Accepted invalid evidence $Name"
}
try {
    Write-FixtureRound 1 1
    Write-FixtureJson "$root\inputs.json" @{repeat=1;base=242;version='3.1.9.0';install='D:\runtime';files=@('fixture');sha256=@(('A'*64))}
    if ((Get-V2Summary $root).exit -ne 0) { throw 'Exact comparison failed' }
    $one = "$root/live/x5-v2"
    $fixturePath = "$PSScriptRoot/parity_cases/project/x5-v2"
    $pml = (Resolve-ProjectParityFixture $fixturePath @{}).Pml
    $token = '1' * 32
    $logPath = "$base\x5-v2\e3d.log".Replace('\','/')
    $macroPath = "$one/e3d.mac"
    $macro = @(New-ProjectParityMacro $pml $logPath $token)
    $macro | Set-Content $macroPath
    foreach ($mutation in 'empty','moved','renamed','other-log','early-save','no-save','no-handler') {
        $bad = switch ($mutation) {
            'empty' { @('$P PARITY-BEGIN '+$token) ; '$P PARITY-END '+$token }
            'moved' { $macro -replace 'TPOS E 12000', 'TPOS E 13000' }
            'renamed' { $macro -replace 'NEW BRAN /E3DIO', 'NEW BRAN /OTHER' }
            'other-log' { $macro -replace 'original/live', 'another/live' }
            'early-save' { $macro -replace '^HBOR 65$', 'SAVEWORK' }
            'no-save' { $macro -cne 'SAVEWORK' }
            'no-handler' { $macro -cne 'handle any' }
        }
        $bad | Set-Content $macroPath
        Assert-InvalidFixture "wrong native macro $mutation"
    }
    $macro | Set-Content $macroPath
    foreach ($fault in 'type','hash','words','head','tail','duplicate','direction','name','count','refno','tube','bore','connection','nonnumeric','reference','flag') {
        $file = "$one/e3d-v2-branch.json"
        $rec = Read-V2Json $file
        $a = $rec.attributes
        switch ($fault) {
            type { $a[1].storage_type_code = 17 }
            hash { $a[1].hash = 111 }
            words { $a[1].storage.storage_words = 2 }
            head { $a[2].value[0] = 9000 }
            tail { $a[3].value[0] = 13000 }
            duplicate { $rec.attributes += $a[3] }
            direction { $a[5].value[0] = 1 }
            name { $a[0].value = '/OTHER' }
            count { $rec.format_word_10++ }
            'refno' { $rec.refno.word0 = 0 }
            tube { $a[8].value.word1 = 0 }
            bore { $a[10].value = 40 }
            connection { $a[6].value.text = 'OTHER' }
            reference { $a[11].value.word0 = 1 }
            flag { $a[14].value = 'true' }
            nonnumeric { $a[3].value[0] = '12000' }
        }
        Write-FixtureJson $file $rec
        Assert-InvalidFixture "incorrect V2 extraction $fault"
        Write-FixtureRound 1 1
    }
    foreach ($fault in 'absent','wrong','duplicate','out-of-order') {
        $log = "$one/e3d.log"
        $line = 'BRANCH /E3DIO-X5-V2-BRAN'
        $before = "PARITY-BEGIN $token"
        $after = "PARITY-END $token"
        $lines = switch ($fault) {
            absent { $before,$after }
            wrong { $before,'BRANCH /OTHER',$after }
            duplicate { $before,$line,$line,$after }
            'out-of-order' { $before,$after,$line }
        }
        $lines | Set-Content $log
        Assert-InvalidFixture "invalid native confirmation $fault"
        Write-FixtureRound 1 1
    }
    # A new run must identify the same business session as the full diff.
    # Archives predating that marker must remain readable as legacy evidence.
    $legacy = Get-V2Summary $root
    if ($legacy.session_pinned_rounds -ne 0) { throw 'Legacy evidence claimed a pinned extraction' }
    $meta = Read-V2Json "$root\inputs.json"
    $meta | Add-Member -NotePropertyName extraction_session -NotePropertyValue 243
    Write-FixtureJson "$root\inputs.json" $meta
    Assert-InvalidFixture 'missing pinned extracts'
    foreach ($side in 'e3d','io') {
        $path = "$one/$side-v2-branch.json"
        $rec = Read-V2Json $path
        $rec | Add-Member -NotePropertyName selected_session_number -NotePropertyValue 243
        Write-FixtureJson $path $rec
        if ($side -eq 'e3d') { Assert-InvalidFixture 'only one side pinned' }
    }
    if ((Get-V2Summary $root).session_pinned_rounds -ne 1) { throw 'Missing pinned round' }
    $v2 = Read-V2Json "$root\inputs.json"
    $v2 | Add-Member -NotePropertyName evidence_version -NotePropertyValue 2
    $v2.files = @('ams7999_0001','amssys','amscom','des.exe','core.dll','Core3D.dll','runner.bat',
        'e3d-write.exe','e3d-descriptor.exe','project.json','e3d.pml','dbs.txt','parity_exempt.tsv') |
        ForEach-Object { "D:\runtime\$_" }
    $v2.sha256 = @(1..13 | ForEach-Object { $_.ToString('X64') })
    Write-FixtureJson "$root\inputs.json" $v2
    Assert-InvalidFixture 'missing per-round input pin'
    $round = Read-V2Json "$root/round-1.json"
    $round | Add-Member -NotePropertyName inputs_sha256 -NotePropertyValue (Get-FileHash "$root/inputs.json").Hash
    Write-FixtureJson "$root/round-1.json" $round
    if (!(Get-V2Summary $root).runtime_pinned) { throw 'Missing runtime pin' }
    foreach ($fault in 'manifest','session','version','path','missing','duplicate','digest') {
        $bad = $v2 | ConvertTo-Json -Depth 6 | ConvertFrom-Json
        switch ($fault) {
            digest { $bad.sha256[5]='B'*64 }
            manifest { $bad.PSObject.Properties.Remove('evidence_version') }
            session { $bad.PSObject.Properties.Remove('extraction_session') }
            version { $bad.evidence_version = 3 }
            path { $bad.files[5]='D:\other\Core3D.dll' }
            missing { $bad.files[5]='D:\runtime\other.dll' }
            duplicate { $bad.files[6]=$bad.files[5] }
        }
        Write-FixtureJson "$root\inputs.json" $bad
        if ($fault -ne 'digest') {
            $round.inputs_sha256 = (Get-FileHash "$root/inputs.json").Hash
            Write-FixtureJson "$root/round-1.json" $round
        }
        Assert-InvalidFixture "runtime $fault"
    }
    Write-FixtureJson "$root\inputs.json" $meta
    Assert-InvalidFixture 'silently downgraded run'
    $round.PSObject.Properties.Remove('inputs_sha256')
    Write-FixtureJson "$root/round-1.json" $round
    $rec = Read-V2Json $path
    foreach ($wrong in 242,244,'243',$null) {
        $rec.selected_session_number = $wrong
        Write-FixtureJson $path $rec
        Assert-InvalidFixture 'wrong IO extract session'
    }
    $meta.PSObject.Properties.Remove('extraction_session')
    Write-FixtureJson "$root\inputs.json" $meta
    Assert-InvalidFixture 'bad pin with legacy manifest'
    Write-FixtureRound 1 1
    $diffFile = "$one/diff_ams7999_0001.json"
    $opsFile = "$one/project.ops.json"
    foreach ($problem in 'table-count','table-total','base','page0','words','elements','page1','no-spamap') {
        $badDiff = Read-V2Json $diffFile
        switch ($problem) {
            'table-count' { $badDiff.content.table.diff_count = 1 }
            'table-total' { $badDiff.content.table.compared[0].diffs = 1 }
            'base' { $badDiff.content.base_session = 241 }
            'page0' { $badDiff.PSObject.Properties.Remove('page0') }
            'words' { $badDiff.session.diffs = @(@{word=5;a=1;b=2}) }
            'elements' { $badDiff.content.elements.unexempted_count = 1 }
            'page1' { $badDiff.content.page1.diffs = @(@{word=5;a=1;b=2}) }
            'no-spamap' { $badDiff.content.table.compared = @() }
        }
        Write-FixtureJson $diffFile $badDiff
        Assert-InvalidFixture "scope detail $problem"
        Write-FixtureRound 1 1
    }
    foreach ($scope in 'record','table','elements','page1') {
        $badDiff = Read-V2Json $diffFile
        $badDiff.summary.scopes.$scope.diffs = 101
        $badDiff.content.$scope.diff_count = 101
        $badDiff.content.$scope.diffs = @(1..100)
        try { Assert-V2ScopeDetails $badDiff; throw "Accepted truncated $scope" }
        catch { if ($_.Exception.Message -notmatch 'truncated at 100') { throw } }
    }
    foreach ($exempt in $false, 'false', $null) {
        $diff = Read-V2Json $diffFile
        $diff.content.record.diffs = @(@{key='explicit:DESC';noun='BRAN';refno=$branch;exempt=$exempt;a=@(10240,1,65);b=@(10240,1,66)})
        $diff.content.record.diff_count = 1
        $diff.summary.scopes.record.diffs = 1
        Write-FixtureJson $diffFile $diff
        Assert-InvalidFixture "contradictory or invalid exemption [$exempt]"
        Write-FixtureRound 1 1
    }
    foreach ($badOps in '', '{', '{}', '{"ops":[]}', '{"ops":[{"op":"delete"}]}') {
        [IO.File]::WriteAllText($opsFile, $badOps)
        Assert-InvalidFixture "bad single-round operations [$badOps]"
        Write-FixtureRound 1 1
    }
    $changed = Read-V2Json $opsFile
    $changed.ops[0].attrs.TPOS = '13000 9341.29 -4004.8'
    Write-FixtureJson $opsFile $changed
    Assert-InvalidFixture 'different V2 endpoint'
    Write-FixtureRound 1 1
    $meta = Read-V2Json "$root\inputs.json"
    $meta.repeat = 2
    Write-FixtureJson "$root\inputs.json" $meta
    Assert-InvalidFixture 'interrupted'
    Write-FixtureRound 2 22862713
    $r = Get-V2Summary $root
    if ($r.exit -ne 1 -or $r.passed -ne 1 -or $r.failed -ne 1 -or $r.cache_differences -ne 1 -or
        $r.writer_record_variants -ne 1 -or $r.native_values.Count -ne 2) { throw 'Wrong mixed comparison' }
    $p = Join-Path "$root\live" $second
    # Even without a manifest marker, a partially upgraded archive is ambiguous.
    foreach ($side in 'e3d','io') {
        $file = "$p/$side-v2-branch.json"
        $rec = Read-V2Json $file
        $rec | Add-Member -NotePropertyName selected_session_number -NotePropertyValue 243
        Write-FixtureJson $file $rec
    }
    Assert-InvalidFixture 'mixed pinned and legacy rounds'
    Write-FixtureRound 2 22862713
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
    'PASS seven-scope details, native macro, BRAN geometry, storage, runtime identity, pinned and legacy sessions, exact, mixed, relocated, interrupted, 15 invalid reports, 3 exemption and 6 operation failures'
} finally {
    $item = Get-Item -LiteralPath $root -ErrorAction SilentlyContinue
    if ($item -and $item.Parent.FullName -eq [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') -and
        $item.Name -match '^v2-evidence-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $item.FullName -Recurse -Force
    }
}
