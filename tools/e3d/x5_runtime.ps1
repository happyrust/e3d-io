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

# The launcher records the process, both loaded DLLs and its exit in that order.
function Assert-X5RuntimeTrace(
    [string]$Path, [string]$Core, [string]$Core3D,
    [ValidateSet('read.mac','run.mac','e3d.mac')][string]$Macro = 'read.mac',
    [ValidatePattern('\A(?:runner|tty|runner-[0-9a-f]{32})\.pid\z')][string]$PidFileName = 'runner.pid'
) {
    if (($Macro -ceq 'e3d.mac') -ne ($PidFileName -cmatch '\Arunner-[0-9a-f]{32}\.pid\z')) {
        throw 'Invalid X5 runtime creation marker'
    }
    $trace = Join-Path $Path 'runtime.jsonl'
    $pidFile = Join-Path $Path $PidFileName
    Assert-NoReparse $trace
    Assert-NoReparse $pidFile
    $lines = @(Get-Content -LiteralPath $trace -Encoding utf8 -ErrorAction Stop)
    $process = (Get-Content -LiteralPath $pidFile -Raw -Encoding utf8 -ErrorAction Stop).Trim()
    if ($lines.Count -ne 4 -or $process -notmatch '^[1-9][0-9]*$') { throw 'Invalid X5 runtime records' }
    $rows = foreach ($line in $lines) {
        $record = [Text.Json.JsonDocument]::Parse([string]$line)
        try {
            $fields = @{}
            foreach ($prop in $record.RootElement.EnumerateObject()) {
                if ($fields.ContainsKey($prop.Name)) { throw 'Invalid X5 runtime duplicate field' }
                $fields.Add($prop.Name, $prop.Value.Clone())
            }
            $fields
        } finally { $record.Dispose() }
    }
    if ($rows[0]['pid'].GetRawText() -cne $process -or $rows[0]['macro'].GetString() -cne $Macro -or
        $rows[3].Count -ne 1 -or $rows[3]['exit'].GetRawText() -cne '0') {
        throw 'Invalid X5 runtime process, macro or exit'
    }
    $expected = @{'core.dll'=$Core; 'core3d.dll'=$Core3D}
    foreach ($row in $rows[1..2]) {
        $name = $row['module'].GetString()
        if (!$expected.ContainsKey($name) -or $row['sha256'].GetString() -ine $expected[$name]) {
            throw 'Invalid X5 runtime loaded module'
        }
        $expected.Remove($name)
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
