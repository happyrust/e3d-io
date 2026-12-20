# Reuse a checked TTY without launching against a live project.
function Assert-X5Environment([string]$Path) {
    if ([string]::IsNullOrWhiteSpace($Path) -or $Path -notmatch '^[D-Z]:\\' -or
        (Get-PSDrive -Name $Path[0]).DisplayRoot -or [IO.DriveInfo]::new($Path.Substring(0,3)).DriveType -ne 'Fixed') {
        throw "Use a non-system local drive for X5: $Path"
    }
    Assert-NoReparse $Path
}

function Assert-X5Preflight([string]$Path,[string]$InstallDir,[string]$Runner,[string]$Project,[string]$Bin) {
    Assert-X5Environment $Path
    $proof=Read-V2Json "$Path\preflight.json"
    $pins=@(Read-V2Json "$Path\inputs.json" | ForEach-Object { $_ })
    Assert-NoReparse "$Path\read.log"
    $lines=Get-Content -LiteralPath "$Path\read.log" -Raw
    if ($proof.ready -isnot [bool] -or !$proof.ready -or !(Test-ProjectCount $proof.session) -or
        $proof.session -ne 242 -or !(Test-ProjectCount $proof.runner_exit) -or $proof.runner_exit -ne 0 -or $proof.install -ine $InstallDir -or
        $proof.token -cnotmatch '^[a-f0-9]{32}$' -or !(Test-ProjectParityMarkers $lines $proof.token) -or
        $lines -notmatch '(?m)^\s*Ref\s+=24383/66458\s*$' -or $lines -notmatch '(?mi)^\s*Type\s+PIPE\s*$' -or
        $lines -match 'PML-ERR|(?m)^\s*\(\d+,\d+\)' -or $pins.Count -ne 10) {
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
