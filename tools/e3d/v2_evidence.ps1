# Read-only reconstruction of the X5 V2 comparison from the original runner outputs.
. "$PSScriptRoot/project_parity_fixture.ps1"

function Read-V2Json([string]$File) {
    Assert-NoReparse $File
    Get-Content -LiteralPath $File -Raw -ErrorAction Stop | ConvertFrom-Json -NoEnumerate -ErrorAction Stop
}

function Read-V2Result([string]$Scratch, [int]$Round, [ref]$OriginalRoot) {
    $record = Read-V2Json "$Scratch/round-$Round.json"
    if ($record.round -ne $Round -or !(Test-ProjectCount $record.round) -or
        !(Test-ProjectCount $record.exit) -or $record.exit -notin 0,1 -or
        $record.directory -isnot [string] -or $record.directory -cnotmatch '^x5-v2(\\run-[a-f0-9]{32})?$') {
        throw "Unjudged or missing V2 result at round $Round"
    }
    $path = Join-Path "$Scratch/live" $record.directory
    $db = 'AvevaMarineSample\ams000\ams7999_0001'
    $diff = Read-V2Json "$path/diff_ams7999_0001.json"
    # Bind both input identities to the original run even when the audit
    # directory has moved. Never open a path recorded in a report.
    $suffix = "\e3d\$db"
    if ($diff.input_a -isnot [string] -or !$diff.input_a.EndsWith($suffix,[StringComparison]::Ordinal)) {
        throw "Wrong native V2 database at round $Round"
    }
    $origin = $diff.input_a.Substring(0,$diff.input_a.Length - $suffix.Length)
    if ($origin -cnotmatch '^[A-Za-z]:\\[a-zA-Z0-9 _\\.-]+\\live$') { throw 'Invalid original V2 root' }
    if ($OriginalRoot) {
        if ($OriginalRoot.Value -and $OriginalRoot.Value -cne $origin) { throw 'Mixed original V2 runs' }
        $OriginalRoot.Value = $origin
    }
    $a = "$origin\e3d\$db"
    $b = "$origin\io\$db"
    Assert-ProjectParityInputs $diff $a $b 243
    $null = Get-ProjectParityScopes $diff $record.exit
    $commit = Read-V2Json "$path/project.report.json"
    $branch = '24383/101743'
    if ($commit.dry_run -isnot [bool] -or $commit.dry_run -or $commit.error -or
        $commit.primary_path -cne $b -or $commit.ops_file -cne "$origin\$($record.directory)\project.ops.json" -or
        $commit.primary_dbno -ne 7999 -or $commit.project -cne 'AMS' -or $commit.mdb -cne '/ALL' -or
        !(Test-ProjectCount $commit.commit.previous.sesno) -or $commit.commit.previous.sesno -ne 242 -or
        !(Test-ProjectCount $commit.commit.written.sesno) -or
        $commit.commit.written.sesno -ne 243 -or $commit.ops -isnot [array] -or $commit.ops.Count -ne 1 -or
        $commit.ops[0].noun -cne 'BRAN' -or $commit.ops[0].op -cne 'insert' -or
        $commit.ops[0].owner -cne '24383/66458' -or $commit.ops[0].refno -cne $branch) {
        throw "Unexpected V2 commit at round $Round"
    }
    foreach ($file in 'e3d.mac','e3d.log','project.ops.json') { Assert-NoReparse "$path/$file" }
    $macro = Get-Content -LiteralPath "$path/e3d.mac" -Raw
    $log = Get-Content -LiteralPath "$path/e3d.log" -Raw
    if ($macro -cnotmatch '(?m)^\$P PARITY-BEGIN ([0-9a-f]{32})\r?$' -or
        !(Test-ProjectParityMarkers $log $Matches[1]) -or $log -match 'PML-ERR|(?m)^\s*\(\d+,\d+\)') {
        throw "Missing or duplicate E3D markers at round $Round"
    }
    $token = $Matches[1]
    if (!(Test-ProjectParityMarkers ($macro -replace '(?m)^\$P ', '') $token)) {
        throw "Inconsistent V2 macro markers at round $Round"
    }
    $values = @{}
    foreach ($side in 'e3d','io') {
        $rec = Read-V2Json "$path/$side-v2-branch.json"
        $name = @($rec.attributes | Where-Object name -CEQ NAME)
        if ($name.Count -ne 1 -or $name[0].value -cne '/E3DIO-X5-V2-BRAN') { throw 'Wrong V2 branch name' }
        $values[$side] = Get-V2BranchCache $rec $branch
    }
    $records = $diff.content.record
    if (!(Test-ProjectCount $records.diff_count) -or $records.diff_count -ne $diff.summary.scopes.record.diffs -or
        !(Test-ProjectCount $records.unexempted_count) -or !(Test-ProjectCount $records.compared) -or
        $records.diffs -isnot [array] -or $records.diffs.Count -ne $records.diff_count -or
        $records.compared -ne 2 -or $records.unexempted_count -ne $diff.summary.scopes.record.unexempted) {
        throw "Incomplete V2 records at round $Round"
    }
    $different = $values.e3d.value -ne $values.io.value -or $values.e3d.status.kind -cne $values.io.status.kind
    $delta = @($records.diffs | Where-Object { $_.key -ceq 'explicit:CACHID' -and $_.refno -ceq $branch })
    if ($different -ne ($delta.Count -eq 1) -or $delta.Count -gt 1 -or
        ($different -and ($record.exit -ne 1 -or $records.unexempted_count -lt 1 -or
            $delta[0].noun -cne 'BRAN' -or $delta[0].exempt -isnot [bool] -or $delta[0].exempt))) { throw 'CACHID evidence disagrees with the diff' }
    foreach ($side in 'e3d','io') {
        if (!$different) { break }
        $entry = if ($side -eq 'e3d') { $delta[0].a } else { $delta[0].b }
        if ($values[$side].status.kind -eq 'decoded_explicit' -and
            ($entry -isnot [array] -or $entry.Count -ne 2 -or !(Test-ProjectCount $entry[0]) -or
             !(Test-ProjectCount $entry[1]) -or $entry[0] -ne 3072 -or $entry[1] -ne $values[$side].value)) {
            throw "Wrong stored $side value"
        }
    }
    [pscustomobject][ordered]@{
        round=$Round; exit=$record.exit; directory=$record.directory; token=$token
        session=$diff.session_b; branch=$branch; e3d=$values.e3d.value; io=$values.io.value
        e3d_status=$values.e3d.status.kind; io_status=$values.io.status.kind
        io_record_sha256=(Get-FileHash -LiteralPath "$path/io-v2-branch.json").Hash
        ops_sha256=(Get-FileHash -LiteralPath "$path/project.ops.json").Hash
        cache_diff=$different; scopes=$diff.summary.scopes
    }
}

function Get-V2Summary([string]$Scratch) {
    $meta = Read-V2Json "$Scratch/inputs.json"
    if (!(Test-ProjectCount $meta.repeat) -or $meta.repeat -notin 1..1000 -or $meta.base -ne 242 -or
        $meta.files -isnot [array] -or !$meta.files.Count -or $meta.sha256 -isnot [array] -or
        $meta.sha256.Count -ne $meta.files.Count -or @($meta.sha256 -notmatch '^[a-f0-9]{64}$').Count -or
        @(Get-ChildItem -LiteralPath $Scratch -File -Filter 'round-*.json').Count -ne $meta.repeat) {
        throw 'Invalid inputs or incomplete V2 experiment'
    }
    $originalRoot = $null
    $rounds = @(foreach ($i in 1..$meta.repeat) { Read-V2Result $Scratch $i ([ref]$originalRoot) })
    if (@($rounds.token | Sort-Object -Unique).Count -ne $meta.repeat -or
        @($rounds.ops_sha256 | Sort-Object -Unique).Count -ne 1) { throw 'Duplicate run or inconsistent inputs' }
    $fail = @($rounds | Where-Object exit -eq 1).Count
    [pscustomobject][ordered]@{
        exit=[int]($fail -gt 0); total=$rounds.Count; passed=($rounds.Count - $fail); failed=$fail
        cache_differences=@($rounds | Where-Object cache_diff).Count
        native_values=@($rounds.e3d | Sort-Object -Unique)
        writer_values=@($rounds.io | Sort-Object -Unique)
        writer_record_variants=@($rounds.io_record_sha256 | Sort-Object -Unique).Count
        inputs=$meta; rounds=$rounds
    }
}
