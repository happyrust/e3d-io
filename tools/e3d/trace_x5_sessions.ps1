# Native-only control for #35. Start every process from the same V2 SAVEWORK.
# This records behavior. Only repeat_x5_v2.ps1 establishes native/writer parity.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$Scratch,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$Runner,
    [ValidateSet('Match','Difference')][string]$Initial = 'Difference',
    [switch]$RepeatPositionFirst,
    [ValidateRange(1,40)][int]$Repeat = 6,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds = 120
)
$ErrorActionPreference = 'Stop'
trap { [Console]::Error.WriteLine("UNJUDGED: $($_.Exception.Message)"); exit 2 }
. "$PSScriptRoot/v2_evidence.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
Assert-X5Outputs

function Assert-LocalDrive([string]$Path) {
    if ($Path -notmatch '^[A-Za-z]:\\[A-Za-z0-9 _.\\-]+$' -or $Path -match '^C:') { throw "Use a non-C local path: $Path" }
    $drive = Get-PSDrive -Name $Path[0]
    if ($drive.DisplayRoot -or $drive.Root -ine $Path.Substring(0,3) -or
        [IO.DriveInfo]::new($drive.Root).DriveType -ne 'Fixed') { throw "Unexpected drive: $Path" }
    Assert-NoReparse $Path
}

$repo = (Resolve-Path "$PSScriptRoot/../..").ProviderPath
$Archive = (Resolve-Path -LiteralPath $Archive).ProviderPath
$Scratch = [IO.Path]::GetFullPath($Scratch)
$Bin = (Resolve-Path -LiteralPath $Bin).ProviderPath
$InstallDir = (Resolve-Path -LiteralPath $InstallDir).ProviderPath
$Runner = (Resolve-Path -LiteralPath $Runner).ProviderPath
$descriptor = Join-Path $Bin 'e3d-descriptor.exe'
$schema = Join-Path $repo 'schema\e3d31'
foreach ($dir in $Archive,$Scratch,$InstallDir,$repo,$Bin,$Runner,$env:TEMP,$env:TMP,$env:TMPDIR) { Assert-LocalDrive $dir }
if ([IO.Path]::GetTempPath().TrimEnd('\') -ine $env:TEMP.TrimEnd('\') -or
    $env:TEMP -ine $env:TMP -or $env:TEMP -ine $env:TMPDIR) { throw 'Inconsistent temporary paths' }
if ((Test-Path -LiteralPath $Scratch) -or (Test-PathOverlap $Scratch $Archive) -or
    (Test-PathOverlap $Scratch $repo)) { throw 'Use a fresh scratch outside the archive and checkout' }
Assert-ProjectWriteRuntime $InstallDir
$summary = Get-V2Summary $Archive
if ($summary.session_pinned_rounds -ne $summary.total) { throw 'Use pinned V2 extractions' }
$verdict = [int]($Initial -eq 'Difference')
$first = $summary.rounds | Where-Object exit -eq $verdict | Select-Object -First 1
if (!$first -or $first.e3d_status -cne 'decoded_explicit' -or
    ($verdict -and (!$first.cache_diff -or $first.e3d -le 1)) -or
    (!$verdict -and $first.e3d -ne 1)) {
    throw "No retained first-$verdict sample for this control"
}
$source = "$Archive\first-$verdict\e3d\AvevaMarineSample"
$leaf = 'ams000\ams7999_0001'
$original = Join-Path $source $leaf
$branch = '24383/101743'
$branchName = '/E3DIO-X5-V2-BRAN'
Assert-NoReparse $source
if (Get-ChildItem -LiteralPath $source -Force -Recurse -Attributes ReparsePoint | Select-Object -First 1) {
    throw 'Unexpected linked entry in retained project'
}
$paths = @($original,"$source\ams000\amssys","$source\ams000\amscom",$descriptor,$Runner,
    "$InstallDir\des.exe","$InstallDir\core.dll","$InstallDir\Core3D.dll","$source\evarsAvevaMarineSample.bat")
foreach ($path in $paths) { Assert-NoReparse $path }
Assert-ProjectParityLiveEvars $source (Split-Path $source -Parent) AMS
$hashes = @(Get-FileHash -LiteralPath $paths)
function Assert-Inputs {
    if (((Get-FileHash -LiteralPath $paths).Hash -join ' ') -cne ($hashes.Hash -join ' ')) { throw 'Trial inputs changed' }
}
if ((Get-ProjectLatestSession $descriptor $original) -ne 243) { throw 'Retained project must end at 243' }
$plan = 'desc','dir','pos','pos','dir','pos','pos','desc','pos','pos','pos','pos','pos','pos','pos','pos'
if ($RepeatPositionFirst) {
    # Replace a round trip by two assignments at the original position.
    # The same position and direction are then in force before session 249.
    $plan[2] = $plan[3] = 'same'
}
$root = Join-Path $Scratch 'native'
$copy = Join-Path $root 'AvevaMarineSample'
$db = Join-Path $copy $leaf
$size = (Get-ChildItem -LiteralPath $source -Force -File -Recurse | Measure-Object Length -Sum).Sum
if ([IO.DriveInfo]::new($Scratch.Substring(0,3)).AvailableFreeSpace -lt ($size + 1GB + $Repeat * 100MB)) {
    throw 'Insufficient scratch for copy and retained session files'
}
$null = New-Item -ItemType Directory -Path $copy
$hashes | Select-Object Path,Hash | ConvertTo-Json | Set-Content "$Scratch\inputs.json" -Encoding utf8NoBOM
robocopy $source $copy /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw 'Project copy failed' }
Assert-ProjectParityLiveEvars $copy $root AMS

function Read-Step([string]$Directory,[int]$Session,[string]$Action,[int]$X) {
    $output = "$Directory\branch-$Session.json"
    & $descriptor extract --db $db --refno $branch --schema $schema --session $Session > $output
    if ($LASTEXITCODE) { throw "Cannot extract session $Session" }
    $r = Read-V2Json $output
    Assert-V2ExtractSession $r $Session
    $cache = Get-V2BranchCache $r $branch
    Assert-V2BranchGeometry $r $X
    if ($cache.status.kind -cne 'decoded_explicit') { throw "Missing explicit CACHID at session $Session" }
    if ($Session -eq 243) {
        $record = Join-Path "$Archive\live" "$($first.directory)\e3d-v2-branch.json"
        if ($cache.value -ne $first.e3d -or
            (Get-FileHash -LiteralPath $record).Hash -cne (Get-FileHash -LiteralPath $output).Hash) {
            throw "Retained first-$verdict BRAN differs from the V2 report"
        }
    } elseif (($r.attributes | Where-Object name -CEQ DESC).value -cne "CACHE-STEP-$Session") {
        throw "Missing edit at session $Session"
    }
    [pscustomobject][ordered]@{session=$Session; action=$Action; east_mm=$X; cachid=$cache.value}
}

$results = @()
foreach ($trial in 1..$Repeat) {
    Wait-ProjectDesignIdle $WaitForIdleSeconds
    Assert-Inputs
    $dir = Join-Path $Scratch "trial-$trial"
    $null = New-Item -ItemType Directory -Path $dir
    foreach ($i in 0..2) {
        $dest = Join-Path $copy ([IO.Path]::GetRelativePath($source,$paths[$i]))
        Copy-ProjectParityDatabase $paths[$i] $dest $hashes[$i].Hash
    }
    if ((Get-ProjectLatestSession $descriptor $db) -ne 243) { throw 'Unexpected starting session' }
    $rows = @(Read-Step $dir 243 'base' 12000)
    $token = [guid]::NewGuid().ToString('N')
    $log = "$dir\read.log".Replace('\','/')
    $macro = @('ONERROR CONTINUE',('ALPHA LOG "' + $log + '" OVER'),('$P PARITY-BEGIN ' + $token))
    $x = 12000
    $steps = foreach ($i in 0..($plan.Length-1)) {
        $n = 244 + $i
        $action = $plan[$i]
        $commands = @($branchName,"DESC 'CACHE-STEP-$n'")
        if ($action -eq 'dir') { $commands += 'TDIR W' }
        if ($action -eq 'same') { $commands += "TPOS E $x N 9341.29 D 4004.8" }
        if ($action -eq 'pos') { $x = 25000-$x; $commands += "TPOS E $x N 9341.29 D 4004.8" }
        $commands += 'SAVEWORK'
        foreach ($line in $commands) {
            $macro += @($line,'handle any',('  $P PML-ERR '+$n+' $!!error.text'),'endhandle')
        }
        $macro += @(('$P STEP '+$n+' '+$action+' '+$x),'Q DESC','Q TPOS','Q REFNO')
        [pscustomobject]@{session=$n;action=$action;x=$x}
    }
    $macro += @(('$P PARITY-END '+$token),'ALPHA LOG END','FINISH')
    $macro | Set-Content -LiteralPath "$dir\run.mac" -Encoding ascii
    $env:L3_E3D_INSTALL_DIR=$InstallDir
    $env:L3_E3D_PROJECTS_DIR=$root
    $env:L3_E3D_PROJECT='AMS'
    $env:L3_E3D_PROJECT_NAME='AvevaMarineSample'
    $env:L3_E3D_PROJECT_EVAR="$copy\evarsAvevaMarineSample.bat"
    $env:L3_E3D_MDB='/ALL'
    $env:L3_E3D_PID_FILE="$dir\runner.pid"
    Assert-ProjectParityLiveEvars $copy $root AMS
    Wait-ProjectDesignIdle $WaitForIdleSeconds
    Assert-X5Outputs
    Assert-Inputs
    Push-Location $dir
    try {
        Assert-GuardedWriteLaunch $InstallDir $Runner $copy
        & $Runner ("$dir\run.mac".Replace('\','/')) *> "$dir\runner.txt"
        if ($LASTEXITCODE) { throw "E3D failed in trial $trial, keep the isolated copy" }
    } finally { Pop-Location }
    Assert-Inputs
    Assert-X5RuntimeTrace $dir $hashes[6].Hash $hashes[7].Hash 'run.mac' 'runner.pid'
    $text = Get-Content -LiteralPath $log -Raw
    if (!(Test-ProjectParityMarkers $text $token) -or $text -match 'PML-ERR|(?m)^\s*\(\d+,\d+\)') {
        throw "Incomplete or failed trial $trial"
    }
    & $descriptor sessions --db $db > "$dir\sessions.json"
    if ($LASTEXITCODE) { throw 'Missing session history' }
    $history = Read-V2Json "$dir\sessions.json"
    if ($history.db -cne $db -or $history.newest -ne 259 -or $history.sessions[16].sesno -ne 243) {
        throw 'Expected 16 business sessions'
    }
    foreach ($step in $steps) {
        $n = $step.session
        $row = $history.sessions[259-$n]
        if ($row.sesno -ne $n -or $row.tail.base_sesno -ne ($n-1) -or
            !(Test-ProjectCount $row.tail.reason) -or $row.tail.reason -eq 15 -or
            $row.previous_page -ne $history.sessions[260-$n].page) {
            throw "Broken session chain at $n"
        }
        $rows += Read-Step $dir $n $step.action $step.x
    }
    $saved = "$dir\ams7999_0001"
    Copy-Item -LiteralPath $db -Destination $saved
    $hash = (Get-FileHash -LiteralPath $saved).Hash
    if ($hash -cne (Get-FileHash -LiteralPath $db).Hash) { throw 'Archive mismatch' }
    Assert-Inputs
    $entry = [pscustomobject][ordered]@{
        trial=$trial; token=$token; source_round=$first.round
        database_sha256=$hash; steps=$rows
        runtime_sha256=(Get-FileHash -LiteralPath "$dir\runtime.jsonl").Hash
        pid_sha256=(Get-FileHash -LiteralPath "$dir\runner.pid").Hash
    }
    $entry | ConvertTo-Json -Depth 5 | Set-Content "$dir\result.json" -Encoding utf8NoBOM
    $results += $entry
    "Trial $trial  CACHID $($rows.cachid -join ' ')"
}
$results | ConvertTo-Json -AsArray -Depth 6 | Set-Content "$Scratch\summary.json" -Encoding utf8NoBOM
