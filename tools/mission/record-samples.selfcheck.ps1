# Self-check for tools/mission/record-samples.ps1.
#
# The recorder writes what the guard then trusts, so it is proved on throw-away
# directories, never on the samples: what it records has to pass the guard, a
# byte changed afterwards has to fail the guard, and a manifest that is already
# there must not be replaced unless the caller says so.
#
# Run: pwsh -NoProfile -File tools/mission/record-samples.selfcheck.ps1

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$recorder = Join-Path $PSScriptRoot 'record-samples.ps1'
$guard = Join-Path $PSScriptRoot 'check-samples.ps1'
$count = 0
function Assert([bool]$condition, [string]$name, [string]$detail = '') {
    if (-not $condition) {
        throw "FAIL: $name$(if ($detail) { " — $detail" })"
    }
    $script:count++
    Write-Output "ok $count - $name"
}

# The recorder is called in this process, so that -Root can be given several
# directories; its `exit` ends the recorder only and leaves the code behind.
function Invoke-Recorder([hashtable]$parameters) {
    $output = & $recorder @parameters 2>&1
    [pscustomobject]@{ Code = $LASTEXITCODE; Text = ($output -join "`n") }
}

function Invoke-Guard([string[]]$arguments) {
    $output = & pwsh -NoProfile -File $guard @arguments 2>&1
    [pscustomobject]@{ Code = $LASTEXITCODE; Text = ($output -join "`n") }
}

$tokens = $null
$errors = $null
[void][System.Management.Automation.Language.Parser]::ParseFile($recorder, [ref]$tokens, [ref]$errors)
Assert ($errors.Count -eq 0) 'record-samples.ps1 parses' (($errors | ForEach-Object { $_.Message }) -join '; ')

$work = Join-Path ([IO.Path]::GetTempPath()) ('e3dio-record-selfcheck-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$live = Join-Path $work 'live'
$pinned = Join-Path $work 'pinned'
New-Item -ItemType Directory -Force -Path (Join-Path $live 'nested') | Out-Null
New-Item -ItemType Directory -Force -Path $pinned | Out-Null

try {
    # Five small files in two roots: a name with a space, one in another case,
    # one in a subdirectory, and one that is not ASCII.
    $ascii = [Text.Encoding]::ASCII
    $cjk = 'db_' + [char]0x5E93
    [IO.File]::WriteAllBytes((Join-Path $live 'db_beta'), $ascii.GetBytes("contents of db_beta`n"))
    [IO.File]::WriteAllBytes((Join-Path $live 'DB_alpha'), $ascii.GetBytes("contents of DB_alpha`n"))
    [IO.File]::WriteAllBytes((Join-Path $live 'db with space'), $ascii.GetBytes("contents of db with space`n"))
    [IO.File]::WriteAllBytes((Join-Path $live 'nested\db_delta'), $ascii.GetBytes("contents of db_delta`n"))
    [IO.File]::WriteAllBytes((Join-Path $pinned $cjk), $ascii.GetBytes("contents of the pinned one`n"))

    # 1. A first recording, and what it holds.
    $manifestPath = Join-Path $work 'freeze.json'
    $note = 'selfcheck: a "quoted" word and a \ backslash'
    $first = Invoke-Recorder @{ Root = @($live, $pinned); Manifest = $manifestPath; Note = $note }
    Assert ($first.Code -eq 0) 'exit 0 when a manifest is recorded' $first.Text
    $freeze = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    Assert ($freeze.count -eq 5 -and @($freeze.files).Count -eq 5) 'the manifest lists the five files, the nested one included' $first.Text
    Assert ((@($freeze.roots) -join '|') -eq "$live|$pinned") 'the roots are recorded in the order given' (@($freeze.roots) -join '|')
    Assert ($freeze.note -ceq $note) 'a note with a quote and a backslash survives as JSON' ([string]$freeze.note)
    Assert (@($freeze.errors).Count -eq 0) 'no error is recorded'
    $order = @($freeze.files | ForEach-Object { Split-Path -Leaf $_.path }) -join ','
    Assert ($order -ceq "db with space,DB_alpha,db_beta,db_delta,$cjk") 'files are listed root by root and by path, whatever their case' $order
    $bytes = [IO.File]::ReadAllBytes($manifestPath)
    Assert ($bytes[0] -eq 0x7B -and $bytes[-1] -eq 0x0A -and -not ($bytes -contains 0x0D)) 'the manifest is UTF-8 without a BOM, with LF line ends'

    # 2. The guard passes what the recorder wrote.
    $clean = Invoke-Guard @('-Manifest', $manifestPath, '-PinnedRoot', $pinned)
    Assert ($clean.Code -eq 0) 'the guard passes a fresh recording' $clean.Text
    Assert ($clean.Text -match 'checked 5 files') 'the guard checked the five files' $clean.Text
    Assert ($clean.Text -match 'live 4, pinned 1') 'the guard counts them root by root' $clean.Text

    # 3. A manifest that is there is not replaced by accident.
    $refused = Invoke-Recorder @{ Root = @($live, $pinned); Manifest = $manifestPath }
    Assert ($refused.Code -eq 1) 'exit 1 when a manifest is there and -Force is not given' $refused.Text
    $unchanged = [Convert]::ToBase64String([IO.File]::ReadAllBytes($manifestPath)) -ceq [Convert]::ToBase64String($bytes)
    Assert $unchanged 'a refused recording leaves the manifest as it was'

    # 4. The root moves under the freeze: the guard fails, and a forced
    #    recording says what it is about to forget.
    $victim = Join-Path $live 'db_beta'
    $flipped = [IO.File]::ReadAllBytes($victim)
    $flipped[0] = $flipped[0] -bxor 0xFF
    [IO.File]::WriteAllBytes($victim, $flipped)
    [IO.File]::WriteAllBytes((Join-Path $live 'db_epsilon'), $ascii.GetBytes("contents of db_epsilon`n"))
    Remove-Item -LiteralPath (Join-Path $live 'nested\db_delta')
    $drifted = Invoke-Guard @('-Manifest', $manifestPath, '-PinnedRoot', $pinned)
    Assert ($drifted.Code -eq 1) 'the guard fails once a root has moved under the freeze' $drifted.Text
    $again = Invoke-Recorder @{ Root = @($live, $pinned); Manifest = $manifestPath; Force = $true }
    Assert ($again.Code -eq 0) 'exit 0 when a manifest is replaced with -Force' $again.Text
    Assert ($again.Text -match "SHA256`tlive\\db_beta") 'the replacement names the rewritten file' $again.Text
    Assert ($again.Text -match "ADDED`tlive\\db_epsilon") 'the replacement names the added file' $again.Text
    Assert ($again.Text -match "GONE`tlive\\nested\\db_delta") 'the replacement names the file that is gone' $again.Text
    Assert ($again.Text -match 'live: 2 unchanged, 3 different') 'the differences are counted root by root' $again.Text
    Assert ($again.Text -match 'pinned: 1 unchanged, 0 different') 'an untouched root is reported as untouched' $again.Text
    $settled = Invoke-Guard @('-Manifest', $manifestPath, '-PinnedRoot', $pinned)
    Assert ($settled.Code -eq 0) 'the guard passes the replacement' $settled.Text

    # 5. A root that was moved is compared with its earlier recording.
    $movedParent = Join-Path $work 'moved'
    New-Item -ItemType Directory -Force -Path $movedParent | Out-Null
    Copy-Item -LiteralPath $live -Destination $movedParent -Recurse
    $moved = Join-Path $movedParent 'live'
    $relocated = Invoke-Recorder @{ Root = @($moved, $pinned); Manifest = $manifestPath; Force = $true }
    Assert ($relocated.Code -eq 0) 'exit 0 when a root has moved' $relocated.Text
    Assert ($relocated.Text -match 'live: 4 unchanged, 0 different \(was ') 'a moved root is compared with itself, and its old place is named' $relocated.Text

    # 6. Nothing is written when there is nothing sound to write.
    $elsewhere = Join-Path $work 'elsewhere.json'
    $absent = Invoke-Recorder @{ Root = @((Join-Path $work 'no-such-root')); Manifest = $elsewhere }
    Assert ($absent.Code -eq 2 -and -not (Test-Path -LiteralPath $elsewhere)) 'a missing root exits 2 and writes nothing' $absent.Text
    $empty = Join-Path $work 'empty'
    New-Item -ItemType Directory -Force -Path $empty | Out-Null
    $hollow = Invoke-Recorder @{ Root = @($empty); Manifest = $elsewhere }
    Assert ($hollow.Code -eq 2 -and -not (Test-Path -LiteralPath $elsewhere)) 'a root that holds no file exits 2 and writes nothing' $hollow.Text
    $twins = Invoke-Recorder @{ Root = @($live, $moved); Manifest = $elsewhere }
    Assert ($twins.Code -eq 2 -and -not (Test-Path -LiteralPath $elsewhere)) 'two roots of one name exit 2 and write nothing' $twins.Text

    # 7. The recorder reads, never writes: every byte and every last write
    #    time is where it was.
    $fingerprint = {
        (Get-ChildItem -LiteralPath $live, $pinned -Recurse -File -Force | Sort-Object FullName | ForEach-Object {
            "$($_.FullName)=$($_.Length)=$((Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash)=$($_.LastWriteTimeUtc.Ticks)"
        }) -join '|'
    }
    $before = & $fingerprint
    $null = Invoke-Recorder @{ Root = @($live, $pinned); Manifest = $manifestPath; Force = $true }
    Assert ((& $fingerprint) -ceq $before) 'the recorder leaves the samples byte-identical, last write times included'
} finally {
    if (Test-Path -LiteralPath $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}

Write-Output "selfcheck: $count assertion(s) passed"
