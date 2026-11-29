# Pure checks shared by tools/e3d/q16_gate.ps1 and tools/e3d/q16_selfcheck.ps1
# (.kiro/specs/write-path-phase-4-branch-spamap, tasks 12.3 and 12.4; requirements 9.7-9.12).

function Get-Q16Block([string]$Text, [string]$Tag) {
    $Text = $Text.TrimStart([char]0xFEFF)
    $begin = '(?m)^\s*\[' + [regex]::Escape($Tag) + '-BEGIN\]\s*$'
    $end = '(?m)^\s*\[' + [regex]::Escape($Tag) + '-END\]\s*$'
    $b = [regex]::Matches($Text, $begin)
    $e = [regex]::Matches($Text, $end)
    if ($b.Count -ne 1 -or $e.Count -ne 1 -or $e[0].Index -le $b[0].Index) {
        throw "$Tag missing or duplicate markers"
    }
    $Text.Substring($b[0].Index + $b[0].Length, $e[0].Index - $b[0].Index - $b[0].Length)
}

function ConvertFrom-Q16SignedWord([uint32]$Word) {
    if ($Word -ge 2147483648) {
        return ([double]$Word - 4294967296.0) / 10.0
    }
    return ([double]$Word) / 10.0
}

function ConvertFrom-Q16EntryWords($Words) {
    # `[key0, w0, w1, k, minx, miny, minz, maxx, maxy, maxz, flags]`
    @{
        min_mm = @(
            (ConvertFrom-Q16SignedWord ([uint32]$Words[4])),
            (ConvertFrom-Q16SignedWord ([uint32]$Words[5])),
            (ConvertFrom-Q16SignedWord ([uint32]$Words[6]))
        )
        max_mm = @(
            (ConvertFrom-Q16SignedWord ([uint32]$Words[7])),
            (ConvertFrom-Q16SignedWord ([uint32]$Words[8])),
            (ConvertFrom-Q16SignedWord ([uint32]$Words[9]))
        )
    }
}

function Test-Q16Intersection($A, $B, [double]$Clearance = 0.0) {
    for ($i = 0; $i -lt 3; $i++) {
        if ($A.max_mm[$i] + $Clearance -lt $B.min_mm[$i] -or $B.max_mm[$i] -lt $A.min_mm[$i] - $Clearance) {
            return $false
        }
    }
    return $true
}

function Test-Q16Search(
    [string]$Text,
    [string]$Tag,
    [string[]]$Present = @(),
    [string[]]$Absent = @()
) {
    try {
        $block = Get-Q16Block $Text $Tag
    } catch {
        return @{ ok = $false; reason = "missing block $Tag"; segment = $Text }
    }
    if ($block -match '\(\d+,\s*\d+\)|ERROR|Q16-ERROR') {
        return @{ ok = $false; reason = "E3D error in $Tag"; segment = $block }
    }
    try {
        $answer = Get-Q16Block $block "$Tag-RESULT"
    } catch {
        return @{ ok = $false; reason = "missing Q VAR result block in $Tag"; segment = $block }
    }
    if ($answer -notmatch '(?m)^\s*<ARRAY>(?: - Unset and Empty)?\s*$') {
        return @{ ok = $false; reason = "missing <ARRAY> Q VAR output in $Tag"; segment = $block }
    }
    $tokens = @(
        [regex]::Matches($answer, "(?m)^\s*\[\d+\]\s+<STRING>\s+'([^']+)'\s*$") |
            ForEach-Object { $_.Groups[1].Value.TrimStart('=') }
    )
    if (-not $tokens.Count -and $answer -notmatch '<ARRAY> - Unset and Empty') {
        return @{ ok = $false; reason = "unparseable non-empty Q VAR output in $Tag"; segment = $block }
    }
    foreach ($item in $Present) {
        $norm = $item.TrimStart('=')
        if ($tokens -notcontains $norm) {
            return @{ ok = $false; reason = "expected $item to be listed in $Tag"; segment = $block }
        }
    }
    foreach ($item in $Absent) {
        $norm = $item.TrimStart('=')
        if ($tokens -contains $norm) {
            return @{ ok = $false; reason = "expected $item to be omitted in $Tag"; segment = $block }
        }
    }
    return @{ ok = $true; reason = ''; segment = $block }
}

function Test-Q16BranchReport([int]$ExitCode, $Report, [string]$BranRef, [string[]]$MemberRefs) {
    if ($ExitCode -ne 0 -or $null -eq $Report) {
        return @{ ok = $false; reason = "e3d-write apply q16_branch exited with $ExitCode" }
    }
    $byRef = @{}
    foreach ($group in @($Report.branch_entries)) {
        $byRef[[string]$group.refno] = @($group.entries)
    }
    foreach ($r in @($BranRef) + $MemberRefs) {
        if (-not $byRef.ContainsKey($r)) {
            return @{ ok = $false; reason = "report branch_entries missing element $r" }
        }
    }
    $headCount = @($byRef[$BranRef] | Where-Object { $_.action -eq 'register' -and $_.k -eq 1 }).Count
    if ($headCount -ne 1) {
        return @{ ok = $false; reason = "expected 1 registered Head_Entry on $BranRef, got $headCount" }
    }
    $tubeTotal = 0
    foreach ($m in $MemberRefs) {
        $mEntries = $byRef[$m]
        $mCount = @($mEntries | Where-Object { $_.action -eq 'register' -and $_.k -eq 0 }).Count
        if ($mCount -ne 1) {
            return @{ ok = $false; reason = "expected 1 registered Member_Entry on $m, got $mCount" }
        }
        $tubeTotal += @($mEntries | Where-Object { $_.action -eq 'register' -and $_.k -eq 1 }).Count
    }
    if ($tubeTotal -lt 1) {
        return @{ ok = $false; reason = "expected at least 1 registered Tube_Entry across members, got $tubeTotal" }
    }
    return @{ ok = $true; reason = '' }
}

function Compare-Q16EntryLists($DiskEntries, $CodecEntries) {
    # Both inputs are arrays of 11-word arrays `[key0, w0, w1, k, v0..v6]`.
    $diskMap = @{}
    foreach ($e in @($DiskEntries)) {
        $key = "$($e[1])/$($e[2])#$($e[3])"
        $diskMap[$key] = @($e | ForEach-Object { [uint32]$_ })
    }
    $codecMap = @{}
    foreach ($e in @($CodecEntries)) {
        $key = "$($e[1])/$($e[2])#$($e[3])"
        $codecMap[$key] = @($e | ForEach-Object { [uint32]$_ })
    }
    $allKeys = @($diskMap.Keys + $codecMap.Keys | Sort-Object -Unique)
    $diffs = @()
    foreach ($k in $allKeys) {
        $parts = $k -split '#', 2
        $d = if ($diskMap.ContainsKey($k)) { ($diskMap[$k] -join ',') } else { '<absent>' }
        $c = if ($codecMap.ContainsKey($k)) { ($codecMap[$k] -join ',') } else { '<absent>' }
        if ($d -ne $c) {
            $diffs += [ordered]@{
                refno = $parts[0]
                k = [int]$parts[1]
                e3d_words = $(if ($diskMap.ContainsKey($k)) { $diskMap[$k] } else { @() })
                codec_words = $(if ($codecMap.ContainsKey($k)) { $codecMap[$k] } else { @() })
            }
        }
    }
    return @{ ok = ($diffs.Count -eq 0); diffs = $diffs }
}

function Get-Q16Verdicts([hashtable]$Results, [bool]$BranchReportOk = $true) {
    $questions = @('Q16', 'Q16a', 'Q16b', 'Q16c', 'Q16d', 'Q16e')
    foreach ($q in $questions) {
        if (-not $BranchReportOk) {
            "FAIL $q"
            continue
        }
        $q16ok = [bool]$Results['Q16']
        $thisOk = [bool]$Results[$q]
        if ($q -eq 'Q16') {
            if ($q16ok) { "PASS $q" } else { "FAIL $q" }
        } else {
            if ($q16ok -and $thisOk) { "PASS $q" } else { "FAIL $q" }
        }
    }
}
