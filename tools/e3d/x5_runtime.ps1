# Reuse a checked TTY without launching against a live project.
function Assert-X5Environment([string]$Path) {
    if ([string]::IsNullOrWhiteSpace($Path) -or $Path -notmatch '^[D-Z]:\\' -or
        (Get-PSDrive -Name $Path[0]).DisplayRoot -or
        (Get-PSDrive -Name $Path[0]).Root -ine $Path.Substring(0,3) -or
        ((subst.exe) -match ('^' + $Path.Substring(0,2))) -or [IO.DriveInfo]::new($Path.Substring(0,3)).DriveType -ne 'Fixed') {
        throw "Use a non-system local drive for X5: $Path"
    }
    Assert-NoReparse $Path
}

# Only the two replies inside this invocation's marker pair identify the object.
function Test-X5ReadLog([string]$Text, [string]$Token) {
    if ($Token -cnotmatch '^[a-f0-9]{32}$' -or !(Test-ProjectParityMarkers $Text $Token) -or
        $Text -match 'PML-ERR|(?m)^\s*\(\d+,\d+\)') { return $false }
    $inside = $false
    $refs = 0
    $types = 0
    foreach ($line in ($Text -split '\r?\n')) {
        $s = $line.Trim()
        if ($s -ceq "PARITY-BEGIN $Token") { $inside = $true; continue }
        if ($s -ceq "PARITY-END $Token") { break }
        if (!$inside) { continue }
        if ($s -match '^Ref(?:\s|$)') {
            if ($s -cnotmatch '^Ref\s+=24383/66458$') { return $false }
            $refs++
        }
        if ($s -match '^Type(?:\s|$)') {
            if ($s -notmatch '^Type\s+PIPE$') { return $false }
            $types++
        }
    }
    return $refs -eq 1 -and $types -eq 1
}

# Read as UTF-8 only. ReadAllText also auto-detects UTF-16/32 BOMs.
function Read-X5RuntimeText([string]$Path) {
    Assert-NoReparse $Path
    $text = [Text.UTF8Encoding]::new($false, $true).GetString([IO.File]::ReadAllBytes($Path))
    if ($text.Length -and $text[0] -eq [char]0xfeff) { return $text.Substring(1) }
    return $text
}

# Match the Python decoder's duplicate checks even inside extra metadata.
function Assert-X5RuntimeFields([Text.Json.JsonElement]$Value, [string[]]$Allowed) {
    if ($Value.ValueKind -eq 'Array') {
        foreach ($item in $Value.EnumerateArray()) { Assert-X5RuntimeFields $item }
    } elseif ($Value.ValueKind -eq 'Object') {
        $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
        foreach ($prop in $Value.EnumerateObject()) {
            if (!$seen.Add($prop.Name)) { throw "duplicate field $($prop.Name)" }
            if ($Allowed -and $prop.Name -in 'pid','macro','module','sha256','exit' -and
                $prop.Name -cnotin $Allowed) { throw "unexpected field $($prop.Name)" }
            if ($prop.Value.ValueKind -in 'Object','Array') { Assert-X5RuntimeFields $prop.Value }
        }
        if ($Allowed -contains 'exit' -and $seen.Count -ne 1) { throw 'unexpected exit fields' }
    } elseif ($Allowed) { throw 'expected an object' }
}

# The launcher records the process, both loaded DLLs and its exit in that order.
function Assert-X5RuntimeTrace(
    [string]$Path, [string]$Core, [string]$Core3D,
    [ValidateSet('read.mac','run.mac','e3d.mac', IgnoreCase = $false)][string]$Macro = 'read.mac',
    [ValidatePattern('\A(?:runner|tty|runner-[0-9a-f]{32})\.pid\z')][string]$PidFileName = 'runner.pid'
) {
    if (($Macro -ceq 'e3d.mac') -ne ($PidFileName -cmatch '\Arunner-[0-9a-f]{32}\.pid\z') -or
        ($Macro -ceq 'read.mac' -and $PidFileName -cne 'runner.pid')) {
        throw 'Invalid X5 runtime PID file for macro'
    }
    try {
        $text = Read-X5RuntimeText (Join-Path $Path 'runtime.jsonl')
        $process = (Read-X5RuntimeText (Join-Path $Path $PidFileName)).Trim()
        $lines = ($text -creplace '(?:\r\n?|\n)\z','') -csplit '\r\n?|\n'
        if ($lines.Count -ne 4 -or $process -cnotmatch '\A[1-9][0-9]*\z') { throw 'expected four records and a PID' }
        $expected = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::OrdinalIgnoreCase)
        $expected.Add('core.dll', $Core)
        $expected.Add('core3d.dll', $Core3D)
        for ($i = 0; $i -lt 4; $i++) {
            $doc = [Text.Json.JsonDocument]::Parse($lines[$i])
            try {
                $row = $doc.RootElement
                if ($i -eq 0) {
                    Assert-X5RuntimeFields $row @('pid','macro')
                    if ($row.GetProperty('pid').GetRawText() -cne $process -or
                        ![string]::Equals($row.GetProperty('macro').GetString(), $Macro, [StringComparison]::Ordinal)) {
                        throw 'wrong process or macro'
                    }
                } elseif ($i -eq 3) {
                    Assert-X5RuntimeFields $row @('exit')
                    if ($row.GetProperty('exit').GetRawText() -cne '0') { throw 'missing or failed exit' }
                } else {
                    Assert-X5RuntimeFields $row @('module','sha256')
                    $name = $row.GetProperty('module').GetString()
                    $hash = $row.GetProperty('sha256').GetString()
                    if (!$expected.ContainsKey($name) -or $hash -cnotmatch '\A[0-9a-fA-F]{64}\z' -or
                        ![string]::Equals($hash, $expected[$name], [StringComparison]::OrdinalIgnoreCase)) {
                        throw 'wrong loaded module'
                    }
                    $null = $expected.Remove($name)
                }
            } finally { $doc.Dispose() }
        }
    } catch {
        throw "Invalid X5 runtime record: $($_.Exception.Message)"
    }
}

# Both input formats contain only flat objects. Check the decoded keys
# before ConvertFrom-Json can collapse conflicting names.
function Read-X5PreflightJson([string]$Path) {
    Assert-NoReparse $Path
    $raw = [IO.File]::ReadAllText($Path)
    $doc = [Text.Json.JsonDocument]::Parse($raw)
    try {
        $entries = if ($doc.RootElement.ValueKind -eq 'Array') {
            $doc.RootElement.EnumerateArray()
        } else { $doc.RootElement }
        foreach ($entry in $entries) {
            $names = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
            foreach ($field in $entry.EnumerateObject()) {
                if (!$names.Add($field.Name) -or $field.Value.ValueKind -in 'Object','Array') {
                    throw "Ambiguous X5 field in $Path"
                }
            }
        }
    } finally { $doc.Dispose() }
    $raw | ConvertFrom-Json -NoEnumerate -ErrorAction Stop
}

function Assert-X5Preflight([string]$Path,[string]$InstallDir,[string]$Runner,[string]$Project,[string]$Bin) {
    Assert-X5Environment $Path
    $proof=Read-X5PreflightJson "$Path\preflight.json"
    $pins=@(Read-X5PreflightJson "$Path\inputs.json" | ForEach-Object { $_ })
    Assert-NoReparse "$Path\read.log"
    $lines=Get-Content -LiteralPath "$Path\read.log" -Raw
    if ($proof.ready -isnot [bool] -or !$proof.ready -or !(Test-ProjectCount $proof.session) -or
        $proof.session -ne 242 -or !(Test-ProjectCount $proof.runner_exit) -or $proof.runner_exit -ne 0 -or $proof.install -ine $InstallDir -or
        $proof.token -isnot [string] -or !(Test-X5ReadLog $lines $proof.token) -or $pins.Count -ne 10) {
        throw 'Preflight does not identify a successful read-only TTY'
    }
    $files=@("$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll",$Runner,"$Bin\e3d-descriptor.exe","$Bin\e3d-write.exe","$Project\evarsAvevaMarineSample.bat",
        "$Project\ams000\ams7999_0001","$Project\ams000\amssys","$Project\ams000\amscom")
    for($i=0;$i -lt $files.Count;$i++){
        Assert-X5Environment $files[$i]
        $p=$pins[$i]
        if ($p.Path -isnot [string] -or $p.Hash -isnot [string] -or $p.Path -ine $files[$i] -or $p.Hash -cne (Get-FileHash -LiteralPath $files[$i]).Hash) {
            throw "Changed native input $($files[$i])"
        }
    }
    if ($proof.runner_sha256 -isnot [string] -or $proof.runner_sha256 -ine $pins[3].Hash -or
        @($pins | Where-Object Hash -eq $pins[3].Hash).Count -ne 1) {
        throw 'Launcher hash differs from preflight or duplicates another input'
    }
    if ($proof.core_sha256 -cne $pins[1].Hash -or $proof.core3d_sha256 -cne $pins[2].Hash) {
        throw 'Runtime hashes differ from preflight'
    }
    Assert-X5RuntimeTrace $Path $pins[1].Hash $pins[2].Hash
}

function Assert-X5Outputs {
    foreach ($path in $env:TEMP,$env:TMP,$env:TMPDIR,$env:USERPROFILE,$env:LOCALAPPDATA,$env:APPDATA,
        $env:AVEVA_DESIGN_USER,$env:AVEVA_DESIGN_WORK,$env:AVEVA_DESIGN_DFLTS,$env:AVEVA_APPLICATION_DATA,
        $env:AVEVA_DESIGN_ABA_LOG,$env:AVEVA_DESIGN_LOG,$env:PDMSUSER,$env:PDMSWK,$env:PDMSLOG) {
        Assert-X5Environment $path
        if (!(Test-Path -LiteralPath $path -PathType Container)) {throw "Missing isolated output directory $path"}
    }
    if ([IO.Path]::GetTempPath().TrimEnd('\') -ine $env:TEMP.TrimEnd('\') -or
        $env:TEMP -ine $env:TMP -or $env:TMP -ine $env:TMPDIR) {throw 'Unexpected temporary directory'}
}
