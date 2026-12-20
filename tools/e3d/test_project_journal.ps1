# Replay saved database states under a new root. Never alter the saved databases.
param([Parameter(Mandatory)][string]$CasePath,[Parameter(Mandatory)][string]$Project,[Parameter(Mandatory)][string]$WriterProject,[Parameter(Mandatory)][string]$Scratch,[Parameter(Mandatory)][string]$Descriptor)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/project_parity_fixture.ps1"
$Scratch=[IO.Path]::GetFullPath($Scratch)
Assert-NoReparse $Scratch
if($Scratch -notmatch '^[D-Z]:\\' -or (Test-Path -LiteralPath $Scratch) -or
    (Test-PathOverlap $Scratch $Project) -or (Test-PathOverlap $Scratch $WriterProject)){
    throw 'Require a fresh non-system directory outside both input projects'
}
$logs=@(Get-ChildItem -LiteralPath $CasePath -Filter '*.journal.jsonl' -File)
if($logs.Count -ne 1){throw 'Need exactly one two-database operation journal'}
$lines=[IO.File]::ReadAllLines($logs[0].FullName)
if($lines.Count -ne 6){throw 'Expected complete primary and peer publication'}
$rows=@(($lines[1]|ConvertFrom-Json).item.data.databases)
if($rows.Count -ne 2){throw 'Need two published databases'}
$null=New-Item -ItemType Directory -Path $Scratch
$reports=foreach($scenario in 'prepared','staged','primary-only','all','no-final-sync','damaged','wrong-peer','wrong-baseline','peer-drift','legacy-before','legacy-all'){
    $root="$Scratch\$scenario"
    $null=New-Item -ItemType Directory -Path $root
    $expected='not_committed'
    $end=if($scenario -eq 'prepared'){0}else{1}
    if($scenario -eq 'primary-only'){ $expected='partial';$end=2 }
    if($scenario -in 'all','no-final-sync','damaged','wrong-peer'){ $expected='verified';$end=5 }
    if($scenario -eq 'wrong-baseline'){$expected='indeterminate';$end=0}
    if($scenario -eq 'peer-drift'){$expected='indeterminate';$end=2}
    if($scenario -eq 'legacy-before'){$expected='indeterminate';$end=0}
    if($scenario -eq 'legacy-all'){$expected='verified';$end=5}
    if($scenario -eq 'no-final-sync'){$end=4}
    if($scenario -in 'damaged','wrong-peer'){$expected='indeterminate'}
    $files=foreach($i in 0,1){
        $leaf=Split-Path -Leaf $rows[$i].path
        if($leaf -notmatch '^ams[0-9]+_0001$'){throw "Invalid DB filename $leaf"}
        $source=if($scenario -in 'prepared','staged','wrong-baseline','legacy-before' -or ($i -eq 1 -and $scenario -in 'primary-only','wrong-peer','peer-drift')){$Project}else{$WriterProject}
        $from=Join-Path "$source\ams000" $leaf
        Assert-NoReparse $from
        $path=Join-Path $root $leaf
        [IO.File]::Copy($from,$path,$false)
        $path
    }
    $path="$Scratch\$scenario.jsonl"
    [IO.File]::WriteAllLines($path,[string[]]$lines[0..$end],[Text.UTF8Encoding]::new($false))
    if($scenario -eq 'damaged'){ [IO.File]::AppendAllText($path,'{') }
    if($scenario -in 'wrong-baseline','peer-drift'){
        # The previous session still resolves. A change outside its descriptor
        # is enough to make the copy unsuitable for a recovery decision.
        $handle=[IO.File]::Open($files[1],[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
        try {
            $handle.Position=2064
            $byte=$handle.ReadByte()
            if($byte -lt 0){throw 'short input'}
            $handle.Position=2064
            $handle.WriteByte($byte -bxor 1)
            $handle.Flush($true)
        } finally {$handle.Dispose()}
    }
    if($scenario -like 'legacy-*'){
        # Preserve a syntactically sound v1 record chain without a preimage.
        $previous=''
        $rowsLegacy=foreach($line in $lines[0..$end]){
            $row=$line|ConvertFrom-Json -AsHashtable
            $item=$row.item
            if($item.phase -ceq 'project_prepared'){
                $item.data.format='project/1'
                $item.data.Remove('kind')|Out-Null
                $item.data.Remove('peer_policy')|Out-Null
                foreach($entry in $item.data.databases){$entry.Remove('before_sha256')|Out-Null}
            }
            if($item.phase -ceq 'project_staged'){$item.data.Remove('one_way')|Out-Null; $item.data.Remove('pipe')|Out-Null}
            $item.previous=$previous
            $json=ConvertTo-Json -InputObject $item -Depth 24 -Compress
            $previous=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($json))).ToLowerInvariant()
            $row.digest=$previous
            ConvertTo-Json -InputObject $row -Depth 24 -Compress
        }
        [IO.File]::WriteAllLines($path,[string[]]$rowsLegacy,[Text.UTF8Encoding]::new($false))
    }
    $before=(Get-FileHash -LiteralPath $files).Hash -join ','
    & $Descriptor verify-recovery --root $root --journal $path --schema "$PSScriptRoot/../../schema/e3d31" > "$Scratch\$scenario.json" 2> "$Scratch\$scenario.err"
    $code=$LASTEXITCODE
    $result=Get-Content "$Scratch\$scenario.json" -Raw |ConvertFrom-Json
    if($result.status -cne $expected -or $code -ne $(if($expected -eq 'verified'){0}else{2}) -or
        $before -cne ((Get-FileHash -LiteralPath $files).Hash -join ',')){throw "Unexpected recovery for $scenario ($code, $($result.status))"}
    [pscustomobject]@{scenario=$scenario;status=$result.status;exit=$code}
}
$reports|ConvertTo-Json|Set-Content "$Scratch\scenarios.json" -Encoding utf8NoBOM
$reports | Format-Table
& python -B "$PSScriptRoot/test_project_journal_cases.py" $Scratch $Descriptor
if ($LASTEXITCODE) {throw 'Project journal contradiction checks failed'}
exit 0
