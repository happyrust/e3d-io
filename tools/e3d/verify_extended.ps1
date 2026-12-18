# Run as a separate pwsh process. Use new, private AMS copies for every run.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Runner,
    [Parameter(Mandatory)][string]$InstallDir,
    [ValidateRange(0,3600)][int]$WaitForIdleSeconds=120
)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/demo_runtime.ps1"
$Project=(Resolve-Path -LiteralPath $Project).ProviderPath
$Root=[IO.Path]::GetFullPath($Root)
$Bin=(Resolve-Path -LiteralPath $Bin).ProviderPath
$Runner=(Resolve-Path -LiteralPath $Runner).ProviderPath
$InstallDir=(Resolve-Path -LiteralPath $InstallDir).ProviderPath
$schema=(Resolve-Path "$PSScriptRoot/../../schema/e3d31").Path
Assert-NoReparse $Project
Assert-NoReparse $Root
if ((Test-Path -LiteralPath $Root) -or (Test-PathOverlap $Project $Root) -or $Root -notmatch '^[A-Za-z]:\\[a-zA-Z0-9 _\\.-]+$') { throw 'Expected fresh, independent local root' }
Assert-ProjectWriteRuntime $InstallDir
Wait-ProjectDesignIdle $WaitForIdleSeconds
$descriptor="$Bin\e3d-descriptor.exe"
$writer="$Bin\e3d-write.exe"
$db='AvevaMarineSample\ams000\ams8000_0001'
$databases=@{design=$db}
$src="$Project\ams000\ams8000_0001"
$states=[ordered]@{}
$before=(Get-FileHash -LiteralPath $src).Hash
$base=Get-ProjectLatestSession $descriptor $src
foreach ($side in 'native','writer') {
    $copy="$Root\$side\AvevaMarineSample"
    $null=New-Item -ItemType Directory -Path $copy
    robocopy $Project $copy /E /XJ /XD amspic amsdrg /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8 -or (Get-FileHash "$Root\$side\$db").Hash -ne $before) { throw 'Corrupt AMS copy' }
    Assert-ProjectParityLiveEvars $copy "$Root\$side" AMS
}
$specs='reducer','tee','dn50','dn80','elbow80'
$native="$Root\native"
$io="$Root\writer"
foreach ($case in $specs) {
    $ops="$PSScriptRoot\pipe_$case.json"
    $params=@('project-apply','--root',$io,'--project','AMS','--mdb','/ALL','--schema',$schema,'--target','/1RX03-MSUP','--ops',$ops)
    $hash=(Get-FileHash "$io\$db").Hash
    & $writer @params --dry-run --report "$io\$case-preview.json"
    if ($LASTEXITCODE -or (Get-FileHash "$io\$db").Hash -ne $hash) {throw "Invalid preview for $case"}
    & $writer @params --report "$io\$case-commit.json"
    if ($LASTEXITCODE) {throw "Inspect commit for $case before any further write"}
    & $descriptor verify-recovery --root $io --schema $schema --report "$io\$case-commit.json" > "$io\$case-recovery.json"
    if ($LASTEXITCODE) {throw "Recovery check failed for $case"}
    $commit=Get-Content "$io\$case-commit.json" -Raw|ConvertFrom-Json
    $preview=Get-Content "$io\$case-preview.json" -Raw|ConvertFrom-Json
    if ($commit.commit.previous.sesno -ne $base -or $commit.commit.written.sesno -ne ($base+1) -or
        $preview.pipe -ne $commit.pipe -or $preview.commit -or
        (ConvertTo-Json -InputObject $preview.branches -Compress -Depth 15) -cne (ConvertTo-Json -InputObject $commit.branches -Compress -Depth 15)) {throw "Invalid branch plan $case"}
    $base++
}
Invoke-DemoPipeMacro $native create CREATE-DONE (Get-Content "$PSScriptRoot/extended_create.mac" -Raw)
foreach ($sandbox in $native,$io) {
    if ((Get-ProjectLatestSession $descriptor "$sandbox\$db") -ne $base) { throw "Unexpected session at $sandbox" }
    $initial=Get-DemoDatabaseState "$sandbox\$db"
    Invoke-DemoPipeMacro $sandbox export PIPE-EXPORTED (Get-Content "$PSScriptRoot/extended_export.mac" -Raw)
    $end=Get-DemoDatabaseState "$sandbox\$db"
    if ($initial.sha256_except_expng -ne $end.sha256_except_expng -or $end.expng -lt $initial.expng) { throw "Export changed $sandbox" }
    $states[(Split-Path $sandbox -Leaf)]=@{before=$initial;after=$end}
    $states|ConvertTo-Json -Depth 5|Set-Content "$Root/database-check.json" -Encoding utf8NoBOM
    foreach ($case in $specs) {
        $commit=Get-Content "$io\$case-commit.json" -Raw|ConvertFrom-Json
        $catalogues=@()
        foreach($file in $commit.catalogues_mounted) { $catalogues+=@('--catalogue', (Join-Path (Split-Path "$sandbox\$db") (Split-Path $file -Leaf))) }
        foreach($branch in $commit.branches) {
            $id=$branch.branch
            $log="$sandbox\$case-$($id.Replace('/','-')).json"
            & $descriptor spamap-check --input "$sandbox\$db" --schema $schema --refno $id --rules confirmed @catalogues > $log
            if($LASTEXITCODE){throw "SPAMAP read failed $id"}
            $check=Get-Content $log -Raw |ConvertFrom-Json
            Assert-ProjectSpamap $check "$sandbox\$db" $id $base ($branch.members.Count+1)
        }
    }
}
if((Get-FileHash $src).Hash -ne $before){throw 'Changed source'}
foreach($case in $specs) {
    $session=(Get-Content "$io\$case-commit.json" -Raw|ConvertFrom-Json).commit.written.sesno
    & $descriptor session-diff --input-a "$native\$db" --session-a $session --input-b "$io\$db" --session-b $session --page0 --content --exempt-file "$PSScriptRoot/parity_exempt.tsv" > "$Root\session-$session.json"
    $rc=$LASTEXITCODE
    $diff=Get-Content "$Root\session-$session.json" -Raw|ConvertFrom-Json
    Assert-ProjectParityInputs $diff "$native\$db" "$io\$db" $session
    $null=Get-ProjectParityScopes $diff $rc
    if ($rc -eq 1) { Write-Warning "Session $session contains non-exempt differences. See session-$session.json" }
}
$result=& python -B "$PSScriptRoot/compare_extended.py" $Root
if($LASTEXITCODE){throw 'Extended comparison failed'}
$result | Set-Content "$Root/comparison.json" -Encoding utf8NoBOM
$result
