# Read-only reconstruction of the X5 V2 comparison from the original runner outputs.
. "$PSScriptRoot/project_parity_fixture.ps1"

function Read-V2Json([string]$File) {
    Assert-NoReparse $File
    Get-Content -LiteralPath $File -Raw -ErrorAction Stop | ConvertFrom-Json -NoEnumerate -ErrorAction Stop
}

# A valid result includes the evidence behind every scope. The descriptor
# emits counted differences for content, and word lists for the two headers.
function Assert-V2ScopeDetails($Diff) {
    $scopes = $Diff.summary.scopes
    # The descriptor lists only the first CONTENT_LISTED differences. A
    # truncated list cannot independently establish all exemptions or keys.
    foreach ($scope in 'record','elements','table','page1') {
        if ($scopes.$scope.diffs -gt 100) { throw "V2 $scope evidence truncated at 100 differences" }
    }
    if (!(Test-ProjectCount $Diff.content.base_session) -or $Diff.content.base_session -ne 242) {
        throw 'Wrong V2 comparison base'
    }
    foreach ($name in 'session','page0') {
        $part = $Diff.$name
        if ($part -isnot [pscustomobject] -or $part.diffs -isnot [array] -or
            $part.unexempted -isnot [array] -or $part.diffs.Count -ne $scopes.$name.diffs -or
            $part.unexempted.Count -ne $scopes.$name.unexempted) {
            throw "Missing or inconsistent V2 $name words"
        }
    }
    foreach ($name in 'base','elements','page1','table') {
        $part = $Diff.content.$name
        if ($part -isnot [pscustomobject] -or !(Test-ProjectCount $part.diff_count) -or
            !(Test-ProjectCount $part.unexempted_count) -or
            $part.diff_count -ne $scopes.$name.diffs -or $part.unexempted_count -ne $scopes.$name.unexempted) {
            throw "Missing or inconsistent V2 $name counts"
        }
        # Base pages have bounded samples of differences, not a full list.
        if ($name -ne 'base' -and ($part.diffs -isnot [array] -or $part.diffs.Count -ne $part.diff_count)) {
            throw "Missing or inconsistent V2 $name details"
        }
    }
    $tables = $Diff.content.table
    if ($tables.compared -isnot [array] -or @($tables.compared | Where-Object table -CEQ 'SPAMAP').Count -ne 1) {
        throw 'Missing V2 SPAMAP comparison'
    }
    $seen = @{}
    $diffs = $unexempted = 0
    foreach ($row in $tables.compared) {
        if ($row -isnot [pscustomobject] -or $row.table -isnot [string] -or
            !(Test-ProjectCount $row.diffs) -or !(Test-ProjectCount $row.unexempted) -or
            $row.unexempted -gt $row.diffs) { throw 'Invalid V2 table comparison' }
        if ($seen.ContainsKey($row.table)) { throw 'Repeated V2 table' }
        $seen[$row.table] = $true
        $items = @($tables.diffs | Where-Object table -CEQ $row.table)
        if ($items.Count -ne $row.diffs -or @($items | Where-Object { $_.exempt -isnot [bool] }).Count -or
            @($items | Where-Object { !$_.exempt }).Count -ne $row.unexempted) {
            throw 'Invalid V2 table difference details'
        }
        $diffs += $row.diffs
        $unexempted += $row.unexempted
    }
    if ($diffs -ne $tables.diff_count -or $unexempted -ne $tables.unexempted_count) {
        throw 'V2 per-table counts disagree'
    }
}

function Read-V2Result([string]$Scratch, [int]$Round, [ref]$OriginalRoot) {
    $record = Read-V2Json "$Scratch/round-$Round.json"
    if ($record.round -ne $Round -or !(Test-ProjectCount $record.round) -or
        !(Test-ProjectCount $record.exit) -or $record.exit -notin 0,1 -or
        $record.directory -isnot [string] -or $record.directory -cnotmatch '^x5-v2(\\run-[a-f0-9]{32})?$') {
        throw "Unjudged or missing V2 result at round $Round"
    }
    if ($record.PSObject.Properties['inputs_sha256'] -and
        ($record.inputs_sha256 -isnot [string] -or $record.inputs_sha256 -cnotmatch '\A[A-F0-9]{64}\z')) {
        throw 'Invalid V2 round manifest digest'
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
    Assert-V2ScopeDetails $diff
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
    Assert-V2Operations "$path/project.ops.json"
    foreach ($file in 'e3d.mac','e3d.log') { Assert-NoReparse "$path/$file" }
    $macro = Get-Content -LiteralPath "$path/e3d.mac" -Raw
    $log = Get-Content -LiteralPath "$path/e3d.log" -Raw
    if ($macro -cnotmatch '(?m)^\$P PARITY-BEGIN ([0-9a-f]{32})\r?$' -or
        !(Test-ProjectParityMarkers $log $Matches[1]) -or $log -match 'PML-ERR|(?m)^\s*\(\d+,\d+\)') {
        throw "Missing or duplicate E3D markers at round $Round"
    }
    $token = $Matches[1]
    $nativeLines = @($log -split '\r?\n' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
    $start = [array]::IndexOf($nativeLines,"PARITY-BEGIN $token")
    $end = [array]::IndexOf($nativeLines,"PARITY-END $token")
    $branchLines = @($nativeLines | Where-Object { $_ -cmatch '^BRANCH\s' })
    if ($branchLines.Count -ne 1 -or $branchLines[0] -cne 'BRANCH /E3DIO-X5-V2-BRAN' -or
        [array]::IndexOf($nativeLines,$branchLines[0]) -le $start -or
        [array]::IndexOf($nativeLines,$branchLines[0]) -ge $end) {
        throw "Missing V2 native BRAN confirmation at round $Round"
    }
    $fixture = Resolve-ProjectParityFixture "$PSScriptRoot/parity_cases/project/x5-v2" @{}
    $logPath = "$origin\$($record.directory)\e3d.log".Replace('\','/')
    $expected = New-ProjectParityMacro $fixture.Pml $logPath $token
    if (($macro -replace '\r\n', "`n").TrimEnd([char]10) -cne ($expected -join "`n")) {
        throw "Unexpected V2 native macro at round $Round"
    }
    $values = @{}
    $pinnedSides = 0
    foreach ($side in 'e3d','io') {
        $rec = Read-V2Json "$path/$side-v2-branch.json"
        if ($null -ne $rec.PSObject.Properties['selected_session_number']) {
            Assert-V2ExtractSession $rec $diff.session_b
            $pinnedSides++
        }
        $values[$side] = Get-V2BranchCache $rec $branch
        Assert-V2BranchGeometry $rec
    }
    if ($pinnedSides -eq 1) { throw "Only one V2 extraction is pinned at round $Round" }
    $records = $diff.content.record
    if (!(Test-ProjectCount $records.compared) -or $records.compared -ne 2) {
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
        if ($values[$side].status.kind -eq 'template_default' -and $null -ne $entry) {
            throw "A default has no stored $side value"
        }
        if ($values[$side].status.kind -eq 'decoded_explicit' -and
            ($entry -isnot [array] -or $entry.Count -ne 2 -or !(Test-ProjectCount $entry[0]) -or
             !(Test-ProjectCount $entry[1]) -or $entry[0] -ne 3072 -or $entry[1] -ne $values[$side].value)) {
            throw "Wrong stored $side value"
        }
    }
    [pscustomobject][ordered]@{
        inputs_sha256=$record.inputs_sha256
        round=$Round; exit=$record.exit; directory=$record.directory; token=$token
        session=$diff.session_b; session_pinned=($pinnedSides -eq 2)
        branch=$branch; e3d=$values.e3d.value; io=$values.io.value
        e3d_status=$values.e3d.status.kind; io_status=$values.io.status.kind
        io_record_sha256=(Get-FileHash -LiteralPath "$path/io-v2-branch.json").Hash
        ops_sha256=(Get-FileHash -LiteralPath "$path/project.ops.json").Hash
        cache_diff=$different; scopes=$diff.summary.scopes
    }
}

function Get-V2Summary([string]$Scratch) {
    $meta = Read-V2Json "$Scratch/inputs.json"
    if ($meta -isnot [pscustomobject] -or !(Test-ProjectCount $meta.base) -or
        !(Test-ProjectCount $meta.repeat) -or $meta.repeat -notin 1..1000 -or $meta.base -ne 242 -or
        $meta.files -isnot [array] -or !$meta.files.Count -or $meta.sha256 -isnot [array] -or
        $meta.sha256.Count -ne $meta.files.Count -or
        @(Get-ChildItem -LiteralPath $Scratch -File -Filter 'round-*.json').Count -ne $meta.repeat) {
        throw 'Invalid inputs or incomplete V2 experiment'
    }
    foreach ($digest in $meta.sha256) {
        if ($digest -isnot [string] -or $digest -notmatch '\A[a-f0-9]{64}\z') { throw 'Invalid V2 SHA-256' }
    }
    # The nine-file and twelve-file manifests predate the MAPARF pin.
    # Never silently downgrade a new archive to legacy if a field is removed.
    $inputDigest = (Get-FileHash -LiteralPath "$Scratch/inputs.json").Hash
    $runtimePinned = $null -ne $meta.PSObject.Properties['evidence_version']
    if ($runtimePinned) {
        if (!(Test-ProjectCount $meta.evidence_version) -or $meta.evidence_version -ne 2 -or
            $meta.files.Count -ne 13 -or !$meta.PSObject.Properties['extraction_session'] -or
            $meta.install -isnot [string] -or [string]::IsNullOrWhiteSpace($meta.install) -or
            $meta.version -isnot [string] -or [string]::IsNullOrWhiteSpace($meta.version)) {
            throw 'Invalid V2 runtime manifest'
        }
        $names = 'ams7999_0001','amssys','amscom','des.exe','core.dll','Core3D.dll',$null,
            'e3d-write.exe','e3d-descriptor.exe','project.json','e3d.pml','dbs.txt','parity_exempt.tsv'
        foreach ($index in 0..12) {
            $file = $meta.files[$index]
            if ($file -isnot [string] -or [string]::IsNullOrWhiteSpace($file) -or
                $meta.sha256[$index] -isnot [string] -or
                ($names[$index] -and [IO.Path]::GetFileName($file) -ine $names[$index]) -or
                ($index -in 3..5 -and [IO.Path]::GetDirectoryName($file) -ine $meta.install.TrimEnd('\'))) {
                throw "Wrong V2 manifest file at index $index"
            }
        }
        if (@($meta.files | Sort-Object -Unique).Count -ne $meta.files.Count) { throw 'Duplicate V2 manifest file' }
    } elseif ($meta.files.Count -eq 13 -or @($meta.files -match '[/\\]Core3D\.dll$').Count) {
        throw 'Missing V2 runtime manifest version'
    }
    $originalRoot = $null
    $rounds = @(foreach ($i in 1..$meta.repeat) {
        $round = Read-V2Result $Scratch $i ([ref]$originalRoot)
        if ($runtimePinned -and $round.inputs_sha256 -cne $inputDigest) {
            throw "V2 input manifest mismatch at round $i"
        }
        $round
    })
    if (!$runtimePinned -and @($rounds | Where-Object { $null -ne $_.inputs_sha256 }).Count) {
        throw 'V2 runtime manifest required by these rounds'
    }
    $pinned = @($rounds | Where-Object session_pinned).Count
    $requiresPin = $null -ne $meta.PSObject.Properties['extraction_session']
    if (($requiresPin -and (!(Test-ProjectCount $meta.extraction_session) -or $meta.extraction_session -ne 243)) -or
        (($requiresPin -or $pinned) -and $pinned -ne $meta.repeat)) {
        throw 'Missing or mixed business-session evidence'
    }
    if (@($rounds.token | Sort-Object -Unique).Count -ne $meta.repeat -or
        @($rounds.ops_sha256 | Sort-Object -Unique).Count -ne 1) { throw 'Duplicate run or inconsistent inputs' }
    $fail = @($rounds | Where-Object exit -eq 1).Count
    [pscustomobject][ordered]@{
        exit=[int]($fail -gt 0); total=$rounds.Count; passed=($rounds.Count - $fail); failed=$fail
        session_pinned_rounds=$pinned; runtime_pinned=$runtimePinned
        cache_differences=@($rounds | Where-Object cache_diff).Count
        native_values=@($rounds.e3d | Sort-Object -Unique)
        writer_values=@($rounds.io | Sort-Object -Unique)
        writer_record_variants=@($rounds.io_record_sha256 | Sort-Object -Unique).Count
        inputs=$meta; rounds=$rounds
    }
}
