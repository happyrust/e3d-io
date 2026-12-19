# Fixture materialization and verdicts. Loading this file does not start E3D or open a database.
. (Join-Path $PSScriptRoot 'project_write_checks.ps1')

function Assert-NoReparse([string]$path) {
    for ($p = [IO.Path]::GetFullPath($path); $p; $p = Split-Path -Path $p -Parent) {
        if (-not (Test-Path -LiteralPath $p)) { continue }
        $item = Get-Item -Force -LiteralPath $p
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Reparse point not permitted: $p" }
        if (-not $item.PSIsContainer -and $item.LinkType -eq 'HardLink') { throw "Hard link not permitted: $p" }
    }
}
function Copy-ProjectParityDatabase([string]$Source, [string]$Destination, [string]$ExpectedHash) {
    Assert-NoReparse $Destination
    if ((Test-Path -LiteralPath $Destination -PathType Leaf) -and
        (Get-FileHash -LiteralPath $Destination -ErrorAction Stop).Hash -ceq $ExpectedHash) { return }

    # Copy to a sibling so a short copy or a full volume cannot truncate the last good file.
    $temporary = Join-Path (Split-Path -LiteralPath $Destination) ('.e3dio-' + [guid]::NewGuid().ToString('N') + '.tmp')
    try {
        Copy-Item -LiteralPath $Source -Destination $temporary -ErrorAction Stop
        if ((Get-FileHash -LiteralPath $temporary -ErrorAction Stop).Hash -cne $ExpectedHash) {
            throw "Incomplete database copy: $Destination"
        }
        Assert-NoReparse $Destination
        [IO.File]::Move($temporary, $Destination, $true)
    } finally {
        if (Test-Path -LiteralPath $temporary -PathType Leaf) { Remove-Item -LiteralPath $temporary -Force }
    }
}

function Test-PathOverlap([string]$a, [string]$b) {
    $a = [IO.Path]::GetFullPath($a).TrimEnd('\') + '\'
    $b = [IO.Path]::GetFullPath($b).TrimEnd('\') + '\'
    $a.StartsWith($b, [StringComparison]::OrdinalIgnoreCase) -or $b.StartsWith($a, [StringComparison]::OrdinalIgnoreCase)
}

function Resolve-ProjectParityFixture([string]$CaseDirectory, [hashtable]$Bindings) {
    $utf8 = [Text.UTF8Encoding]::new($false, $true)
    function Expand-FixtureText([string]$text, [string]$source) {
        foreach ($key in $Bindings.Keys) {
            $value = [string]$Bindings[$key]
            if ($key -notmatch '^SETUP[0-9]+$' -or $value -notmatch '^[0-9]+/[0-9]+$') { throw "Invalid fixture binding: $key" }
            $text = $text.Replace("{{$key}}", $value)
        }
        if ($text -match '\{\{[^{}\r\n]+\}\}') { throw "$source has an unbound placeholder: $($Matches[0])" }
        $text
    }
    $specPath = Join-Path $CaseDirectory 'project.json'
    $spec = (Expand-FixtureText ([IO.File]::ReadAllText($specPath, $utf8)) $specPath) | ConvertFrom-Json
    $keys = $spec.PSObject.Properties.Name
    if ([string]::IsNullOrWhiteSpace($spec.target) -or (($keys -contains 'ops') -eq ($keys -contains 'ops_file'))) {
        throw "$specPath requires target and exactly one of ops or ops_file"
    }
    if ($keys -contains 'ops_file') {
        # Reuse the exact ordered attributes of the original same-session batch.
        if ($spec.ops_file -cne 'ops.json') { throw "$specPath permits only the sibling ops.json" }
        $path = Join-Path $CaseDirectory 'ops.json'
        $ops = Expand-FixtureText ([IO.File]::ReadAllText($path, $utf8)) $path
    } else { $ops = $spec.ops | ConvertTo-Json -Depth 32 }
    $path = Join-Path $CaseDirectory 'e3d.pml'
    $pml = Expand-FixtureText ([IO.File]::ReadAllText($path, $utf8)) $path
    [pscustomobject]@{ Target = [string]$spec.target; Ops = $ops; Pml = ($pml -split '\r?\n') }
}
function Get-ProjectParityRelativePaths([string]$List) {
    foreach ($raw in [IO.File]::ReadAllLines($List)) {
        $line = $raw.Trim()
        if (-not $line -or $line.StartsWith('#')) { continue }
        if ([IO.Path]::IsPathRooted($line) -or $line.Contains(':') -or
            @($line -split '[\\/]' | Where-Object { $_ -in '.', '..', '' }).Count) {
            throw "Not a project-relative path in $($List): $line"
        }
        $line
    }
}

# The descriptor lists sessions newest first. A clean E3D exit may add metadata
# after SAVEWORK. The IO writer must publish exactly one session per database.
function Get-ProjectParitySession($History, [string]$Path, [long]$Before, [switch]$E3d) {
    $invalid = "Invalid session history for $Path after session $Before"
    if ($History -isnot [pscustomobject] -or $History.db -isnot [string] -or $History.db -cne $Path -or
        $History.sessions -isnot [array] -or -not (Test-ProjectCount $History.newest)) { throw $invalid }
    $added = $History.newest - $Before
    if (($added -ne 1 -and -not ($E3d -and $added -eq 2)) -or $History.sessions.Length -le $added) {
        throw "$invalid (latest $($History.newest))"
    }
    for ($i = 0; $i -le $added; $i++) {
        $row = $History.sessions[$i]
        if ($row -isnot [pscustomobject] -or -not (Test-ProjectCount $row.sesno) -or
            $row.sesno -ne $History.newest - $i) { throw $invalid }
        if ($i -eq $added) { break }
        $isExit = $i -eq 0 -and $added -eq 2
        if ($row.tail -isnot [pscustomobject] -or -not (Test-ProjectCount $row.tail.reason) -or
            ($row.tail.reason -eq 15) -ne $isExit) { throw $invalid }
    }
    $History.sessions[$added - 1]
}

# Keep the exact input identity with the diff when the next run resets both copies.
function Assert-ProjectParityInputs($Report, [string]$Native, [string]$Writer, [long]$Session) {
    if ($Report -isnot [pscustomobject] -or
        $Report.input_a -isnot [string] -or $Report.input_a -cne $Native -or
        $Report.input_b -isnot [string] -or $Report.input_b -cne $Writer -or
        -not (Test-ProjectCount $Report.session_a) -or $Report.session_a -ne $Session -or
        -not (Test-ProjectCount $Report.session_b) -or $Report.session_b -ne $Session) {
        throw 'session-diff does not identify the expected copies and business session'
    }
}

# Require all seven real descriptor scopes. An incomplete report is unjudged, not a pass.
function Get-ProjectParityScopes($Report, [int]$ExitCode) {
    if ($ExitCode -notin 0, 1) { throw "session-diff could not judge the inputs (exit $ExitCode)" }
    if ($Report -isnot [pscustomobject] -or $Report.summary -isnot [pscustomobject] -or
        $Report.summary.scopes -isnot [pscustomobject]) {
        throw 'Incomplete session-diff summary'
    }
    $equal = $true
    foreach ($scope in 'session', 'page0', 'base', 'elements', 'record', 'table', 'page1') {
        $counts = $Report.summary.scopes.$scope
        if ($counts -isnot [pscustomobject] -or -not (Test-ProjectCount $counts.diffs) -or
            -not (Test-ProjectCount $counts.unexempted) -or $counts.unexempted -gt $counts.diffs) {
            throw "Incomplete session-diff counts: $scope"
        }
        if ($counts.unexempted -ne 0) { $equal = $false }
        "$scope $($counts.diffs)/$($counts.unexempted)"
    }
    if ($null -ne $Report.content.record) {
        Assert-ProjectRecordCounts $Report.content.record $Report.summary.scopes.record
    }
    if ($Report.summary.pass -isnot [bool] -or $Report.summary.pass -ne $equal -or (($ExitCode -eq 0) -ne $equal)) {
        throw 'session-diff exit, summary and scope counts disagree'
    }
}

function Assert-ProjectRecordCounts($Records, $Counts) {
    if ($Records -isnot [pscustomobject] -or $Records.diffs -isnot [array] -or
        !(Test-ProjectCount $Records.diff_count) -or !(Test-ProjectCount $Records.unexempted_count) -or
        $Records.diffs.Count -ne $Records.diff_count -or $Records.diff_count -ne $Counts.diffs -or
        $Records.unexempted_count -ne $Counts.unexempted) {
        throw 'Incomplete record differences'
    }
    $unexempted = 0
    foreach ($row in $Records.diffs) {
        if ($row -isnot [pscustomobject] -or $row.exempt -isnot [bool]) { throw 'Invalid record exemption' }
        if (!$row.exempt) { $unexempted++ }
    }
    if ($unexempted -ne $Records.unexempted_count) { throw 'Record exemptions disagree with totals' }
}

function Assert-V2Operations([string]$Path) {
    Assert-NoReparse $Path
    $ops = Get-Content -LiteralPath $Path -Raw -ErrorAction Stop | ConvertFrom-Json -NoEnumerate -ErrorAction Stop
    $fixture = Get-Content -LiteralPath "$PSScriptRoot/parity_cases/project/x5-v2/project.json" -Raw -ErrorAction Stop |
        ConvertFrom-Json -NoEnumerate -ErrorAction Stop
    # Preserve operation and attribute order, ignoring only JSON formatting.
    if ($ops -isnot [pscustomobject] -or $ops.ops -isnot [array] -or $ops.ops.Count -ne 1 -or
        (ConvertTo-Json -InputObject $ops -Depth 32 -Compress) -cne
        (ConvertTo-Json -InputObject $fixture.ops -Depth 32 -Compress)) {
        throw 'Unexpected X5 V2 operations'
    }
}

# The actual AMS sample has 16 project-relative directories, one scalar ID and a
# conditional PSI folder. Pin the audited batch file; never execute custom evars
# to infer where it would write. New samples need an explicit separate audit.
function Assert-ProjectParityLiveEvars([string]$ProjectCopy, [string]$ProjectsRoot, [string]$Code) {
    $leaf = Split-Path $ProjectCopy -Leaf
    if ($Code -cne 'AMS' -or $leaf -cne 'AvevaMarineSample') { throw 'Live fixture is not the audited AMS project' }
    $expected = [IO.Path]::GetFullPath((Join-Path $ProjectsRoot $leaf))
    if ([IO.Path]::GetFullPath($ProjectCopy) -ine $expected) { throw 'Live project is not under the designated sandbox root' }
    $path = Join-Path $ProjectCopy "evars$leaf.bat"
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -cne '6C72D8EEF6A03515B295EB3AE99EEB01030C6AC37B87526F4C7035F0D96B69E3') {
        throw 'Unverified project evars: the live runner was not launched'
    }
    $rootSetting = @([IO.File]::ReadAllLines($path) | Where-Object { $_ -cmatch '^set AMS000=%projects_dir%AvevaMarineSample\\ams000$' })
    if ($rootSetting.Count -ne 1 -or -not (Test-Path -LiteralPath (Join-Path $expected 'ams000\amssys') -PathType Leaf)) { throw 'AMS000 is not the expected sandbox database folder' }
}

# Both capture and replay use the same PML expansion, including SAVEWORK and
# the error handlers. The log path belongs to the original run, even after a move.
function New-ProjectParityMacro([string[]]$Pml, [string]$Log, [string]$Token) {
    @('ONERROR CONTINUE', "ALPHA LOG `"$Log`" OVER", ('$P PARITY-BEGIN ' + $Token))
    $number = 0
    foreach ($line in $Pml) {
        $number++
        if (-not $line.Trim() -or $line.TrimStart().StartsWith('--')) { continue }
        @($line, 'handle any', "  `$P PML-ERR line $number `$!!error.text", 'endhandle')
    }
    @('SAVEWORK', 'handle any', '  $P PML-ERR savework $!!error.text', 'endhandle', ('$P PARITY-END ' + $Token), 'ALPHA LOG END', 'FINISH')
}

function Test-ProjectParityMarkers([string]$Text, [string]$Token) {
    $markers = @($Text -split '\r?\n' | ForEach-Object { $_.Trim() } | Where-Object { $_ -cmatch '^PARITY-(BEGIN|END)\b' })
    $markers.Count -eq 2 -and $markers[0] -ceq "PARITY-BEGIN $Token" -and $markers[1] -ceq "PARITY-END $Token"
}

function Assert-V2ExtractSession($Record, [long]$Expected) {
    if ($Record -isnot [pscustomobject] -or !(Test-ProjectCount $Record.selected_session_number) -or
        $Record.selected_session_number -ne $Expected) {
        throw "V2 extraction does not identify business session $Expected. Rebuild e3d-descriptor."
    }
}

function Get-V2BranchCache($Record, [string]$Branch) {
    if ($Record -isnot [pscustomobject] -or $Record.noun_name -isnot [string] -or
        $Record.noun_name -cne 'BRAN' -or $Record.refno.display -isnot [string] -or
        $Record.refno.display -cne $Branch -or $Record.attributes -isnot [array]) {
        throw 'Invalid V2 BRAN identity'
    }
    $cache = @($Record.attributes | Where-Object { $_.name -is [string] -and $_.name -ceq 'CACHID' })
    if ($cache.Count -ne 1 -or $cache[0].status.kind -isnot [string] -or
        $cache[0].status.kind -cnotin 'decoded_explicit','template_default' -or
        !(Test-ProjectCount $cache[0].hash) -or $cache[0].hash -ne 0x03BF50D7 -or
        !(Test-ProjectCount $cache[0].storage_type_code) -or $cache[0].storage_type_code -ne 3 -or
        !(Test-ProjectCount $cache[0].storage.storage_words) -or $cache[0].storage.storage_words -ne 1 -or
        -not (Test-ProjectCount $cache[0].value) -or $cache[0].value -gt [uint32]::MaxValue) {
        throw 'Invalid V2 CACHID evidence'
    }
    $cache[0]
}

# X5 V2 is the one empty BRAN with a real head tube. Verify the extracted
# geometry independently of the command text on both sides and in later edits.
function Assert-V2BranchGeometry($Record, [int]$East = 12000) {
    if (!(Test-ProjectCount $Record.noun_hash) -or $Record.noun_hash -ne 808220 -or
        !(Test-ProjectCount $Record.refno.word0) -or $Record.refno.word0 -ne 24383 -or
        !(Test-ProjectCount $Record.refno.word1) -or $Record.refno.word1 -ne 101743 -or
        !(Test-ProjectCount $Record.format_word_10) -or ($Record.format_word_10 -band 0x3fff) -ne 0) {
        throw 'Invalid V2 empty BRAN header'
    }
    $expected = @{
        NAME = '/E3DIO-X5-V2-BRAN'
        HPOS = @(10000,9341.29,-4004.8)
        TPOS = @($East,9341.29,-4004.8)
        HDIR = @(1,0,0)
        TDIR = @(-1,0,0)
        HBOR = 65
        TBOR = 65
    }
    $names = @($expected.Keys) + 'HSTU','HCON','TCON','HREF','TREF','LHEA','LTAI'
    $fields = @{}
    foreach ($item in $Record.attributes) {
        if ($item.name -cnotin $names) { continue }
        if ($item.name -isnot [string] -or $fields.ContainsKey($item.name) -or
            $item.status.kind -isnot [string] -or $item.status.kind -cnotin 'decoded','decoded_explicit') {
            throw "Invalid V2 attribute $($item.name)"
        }
        $fields[$item.name] = $item.value
    }
    foreach ($name in $expected.Keys) {
        $value = $fields[$name]
        if ($name -eq 'NAME') {
            if ($value -isnot [string] -or $value -cne $expected.NAME) { throw 'Wrong V2 branch name' }
            continue
        }
        $want = $expected[$name]
        if (($want -is [array]) -ne ($value -is [array]) -or @($value).Count -ne @($want).Count) {
            throw "Wrong V2 shape for $name"
        }
        for ($idx = 0; $idx -lt @($want).Count; $idx++) {
            $n = @($value)[$idx]
            if (($n -isnot [double] -and $n -isnot [long] -and $n -isnot [int]) -or
                [double]$n -ne [double]@($want)[$idx]) { throw "Wrong V2 $name" }
        }
    }
    if ($fields.HSTU -isnot [pscustomobject] -or $fields.HSTU.display -isnot [string] -or
        $fields.HSTU.display -cne '13245/838807' -or !(Test-ProjectCount $fields.HSTU.word0) -or
        $fields.HSTU.word0 -ne 13245 -or !(Test-ProjectCount $fields.HSTU.word1) -or $fields.HSTU.word1 -ne 838807) {
        throw 'Wrong V2 HSTU'
    }
    foreach ($name in 'HREF','TREF') {
        $ref = $fields[$name]
        if ($ref -isnot [pscustomobject] -or $ref.display -isnot [string] -or $ref.display -cne '0/0' -or
            !(Test-ProjectCount $ref.word0) -or $ref.word0 -ne 0 -or
            !(Test-ProjectCount $ref.word1) -or $ref.word1 -ne 0) { throw "Connected V2 $name" }
    }
    foreach ($name in 'LHEA','LTAI') {
        if ($fields[$name] -isnot [bool] -or !$fields[$name]) { throw "Wrong V2 $name" }
    }
    foreach ($name in 'HCON','TCON') {
        if ($fields[$name] -isnot [pscustomobject] -or $fields[$name].text -isnot [string] -or
            $fields[$name].text -cne 'FBD' -or !(Test-ProjectCount $fields[$name].raw) -or
            $fields[$name].raw -ne 534417) { throw "Wrong V2 $name" }
    }
}
