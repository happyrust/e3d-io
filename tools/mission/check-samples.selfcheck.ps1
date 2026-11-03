# Self-check for tools/mission/check-samples.ps1.
#
# The guard is what tells every later gate and regression whether the samples
# still are the bytes the freeze recorded, so it is proved here on throw-away
# directories rather than on the live samples: a synthetic manifest names one
# temporary root, and each case edits that root and asserts the exit code and
# the drift line. The last case runs the real manifest, which is the answer
# the mission actually needs (`-SkipLive` drops it).
#
# Run: pwsh -NoProfile -File tools/mission/check-samples.selfcheck.ps1

[CmdletBinding()]
param(
    [switch]$SkipLive
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$guard = Join-Path $PSScriptRoot 'check-samples.ps1'
$count = 0
function Assert([bool]$condition, [string]$name, [string]$detail = '') {
    if (-not $condition) {
        throw "FAIL: $name$(if ($detail) { " — $detail" })"
    }
    $script:count++
    Write-Output "ok $count - $name"
}

function Invoke-Guard([string[]]$arguments) {
    $output = & pwsh -NoProfile -File $guard @arguments 2>&1
    [pscustomobject]@{ Code = $LASTEXITCODE; Text = ($output -join "`n") }
}

# The guard must parse before any case can mean anything.
$tokens = $null
$errors = $null
[void][System.Management.Automation.Language.Parser]::ParseFile($guard, [ref]$tokens, [ref]$errors)
Assert ($errors.Count -eq 0) 'check-samples.ps1 parses' ($errors | ForEach-Object { $_.Message }) -join '; '

$work = Join-Path ([IO.Path]::GetTempPath()) ('e3dio-samples-selfcheck-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$root = Join-Path $work 'root'
New-Item -ItemType Directory -Force -Path $root | Out-Null

try {
    # Three small files, so a case can be a byte or a file rather than 34 MB.
    $names = @('db_alpha', 'db_beta', 'db_gamma')
    foreach ($name in $names) {
        [IO.File]::WriteAllBytes((Join-Path $root $name), [Text.Encoding]::ASCII.GetBytes("contents of $name`n"))
    }
    $sub = Join-Path $root 'nested'
    New-Item -ItemType Directory -Force -Path $sub | Out-Null
    [IO.File]::WriteAllBytes((Join-Path $sub 'db_delta'), [Text.Encoding]::ASCII.GetBytes("contents of db_delta`n"))

    function New-Manifest([string]$path, [string]$rootPath, [string[]]$only) {
        $files = @()
        foreach ($file in (Get-ChildItem -LiteralPath $rootPath -Recurse -File -Force | Sort-Object FullName)) {
            if ($only -and -not ($only -contains $file.Name)) { continue }
            $files += [pscustomobject]@{
                path       = $file.FullName
                size       = $file.Length
                sha256     = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash
                last_write = $file.LastWriteTime.ToString('o')
            }
        }
        $manifest = [pscustomobject]@{
            recorded_at = (Get-Date).ToString('o')
            note        = 'check-samples.selfcheck'
            roots       = @($rootPath)
            count       = $files.Count
            errors      = @()
            files       = $files
        }
        [IO.File]::WriteAllText($path, ($manifest | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
        return $manifest
    }

    $manifestPath = Join-Path $work 'manifest.json'
    $manifest = New-Manifest $manifestPath $root @()
    Assert ($manifest.count -eq 4) 'the synthetic manifest lists the four files it was built from'

    # 1. Unchanged root: exit 0.
    $clean = Invoke-Guard @('-Manifest', $manifestPath)
    Assert ($clean.Code -eq 0) 'exit 0 when every listed file matches' $clean.Text
    Assert ($clean.Text -match 'checked 4 files') 'the guard reports how many files it checked' $clean.Text

    # 2. One byte flipped, same length: the hash catches what a size check cannot.
    $victim = Join-Path $root 'db_beta'
    $bytes = [IO.File]::ReadAllBytes($victim)
    $bytes[0] = $bytes[0] -bxor 0xFF
    [IO.File]::WriteAllBytes($victim, $bytes)
    $drifted = Invoke-Guard @('-Manifest', $manifestPath)
    Assert ($drifted.Code -eq 1) 'exit 1 after a same-length byte change' $drifted.Text
    Assert ($drifted.Text -match "SHA256`t.*db_beta") 'the drift list names the rewritten file' $drifted.Text
    Assert ($drifted.Text -match 'DRIFT: 1 difference') 'the drift list is counted' $drifted.Text
    [IO.File]::WriteAllBytes($victim, [Text.Encoding]::ASCII.GetBytes("contents of db_beta`n"))

    # 3. Quick mode is the fast pre-flight, and it must still notice a resize.
    $resized = Join-Path $root 'db_gamma'
    [IO.File]::WriteAllBytes($resized, [Text.Encoding]::ASCII.GetBytes('short'))
    $quick = Invoke-Guard @('-Manifest', $manifestPath, '-Quick')
    Assert ($quick.Code -eq 1) 'quick mode exits 1 after a resize' $quick.Text
    Assert ($quick.Text -match "SIZE`t.*db_gamma") 'quick mode reports the size difference' $quick.Text
    [IO.File]::WriteAllBytes($resized, [Text.Encoding]::ASCII.GetBytes("contents of db_gamma`n"))

    # 4. A deleted file is missing, not silently skipped.
    $gone = Join-Path $sub 'db_delta'
    $saved = [IO.File]::ReadAllBytes($gone)
    Remove-Item -LiteralPath $gone
    $missing = Invoke-Guard @('-Manifest', $manifestPath)
    Assert ($missing.Code -eq 1) 'exit 1 after a listed file is deleted' $missing.Text
    Assert ($missing.Text -match "MISSING`t.*db_delta") 'the drift list names the missing file' $missing.Text
    [IO.File]::WriteAllBytes($gone, $saved)

    # 5. A file the freeze does not list, under a live root: drift.
    $extra = Join-Path $root 'db_epsilon'
    [IO.File]::WriteAllBytes($extra, [Text.Encoding]::ASCII.GetBytes("contents of db_epsilon`n"))
    $unlisted = Invoke-Guard @('-Manifest', $manifestPath)
    Assert ($unlisted.Code -eq 1) 'exit 1 after an unlisted file appears under a live root' $unlisted.Text
    Assert ($unlisted.Text -match "EXTRA`t.*db_epsilon") 'the drift list names the unlisted file' $unlisted.Text
    Remove-Item -LiteralPath $extra

    # 6. The same file under a pinned snapshot directory is a notice: pinning
    #    one more sample there is an addition, not drift.
    [IO.File]::WriteAllBytes($extra, [Text.Encoding]::ASCII.GetBytes("contents of db_epsilon`n"))
    $pinned = Invoke-Guard @('-Manifest', $manifestPath, '-PinnedRoot', $root)
    Assert ($pinned.Code -eq 0) 'a file added to a pinned root is not drift' $pinned.Text
    Assert ($pinned.Text -match "notice] UNPINNED`t.*db_epsilon") 'the addition is still reported as a notice' $pinned.Text
    Remove-Item -LiteralPath $extra

    # 7. -RootMap points the check at a copy: the same drift is found there and
    #    the recorded root is untouched.
    $copy = Join-Path $work 'copy'
    Copy-Item -LiteralPath $root -Destination $copy -Recurse
    $copyVictim = Join-Path $copy 'db_alpha'
    $copyBytes = [IO.File]::ReadAllBytes($copyVictim)
    $copyBytes[1] = $copyBytes[1] -bxor 0xFF
    [IO.File]::WriteAllBytes($copyVictim, $copyBytes)
    $mapped = Invoke-Guard @('-Manifest', $manifestPath, '-RootMap', "$root=$copy")
    Assert ($mapped.Code -eq 1) 'a mapped copy is checked instead of the recorded root' $mapped.Text
    Assert ($mapped.Text -match "SHA256`t.*copy\\db_alpha") 'the drift line names the mapped path' $mapped.Text
    Assert ($mapped.Text -notmatch "SHA256`t.*$([regex]::Escape($root))\\db_alpha") 'the recorded root is not reported' $mapped.Text

    # 8. A manifest that disagrees with itself is a manifest problem (exit 2),
    #    not drift in the samples.
    $broken = Join-Path $work 'broken.json'
    $selfContradicting = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    $selfContradicting.count = 1
    [IO.File]::WriteAllText($broken, ($selfContradicting | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
    $inconsistent = Invoke-Guard @('-Manifest', $broken)
    Assert ($inconsistent.Code -eq 2) 'a self-contradicting manifest exits 2' $inconsistent.Text
    Assert ($inconsistent.Text -match 'does not match its 4 file entries') 'the inconsistency is named' $inconsistent.Text

    $absent = Invoke-Guard @('-Manifest', (Join-Path $work 'no-such-manifest.json'))
    Assert ($absent.Code -eq 2) 'a missing manifest exits 2' $absent.Text

    $fieldless = Join-Path $work 'fieldless.json'
    $stripped = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    $stripped.PSObject.Properties.Remove('errors')
    [IO.File]::WriteAllText($fieldless, ($stripped | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
    $incomplete = Invoke-Guard @('-Manifest', $fieldless)
    Assert ($incomplete.Code -eq 2) 'a manifest missing a field exits 2' $incomplete.Text
    Assert ($incomplete.Text -match 'missing field\(s\): errors') 'the missing field is named' $incomplete.Text

    # The guard reads, never writes: a run over the work root leaves every byte
    # and every last write time where it was.
    $before = Get-ChildItem -LiteralPath $root -Recurse -File -Force | Sort-Object FullName |
        ForEach-Object { "$($_.FullName)=$($_.Length)=$((Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash)=$($_.LastWriteTimeUtc.Ticks)" }
    $null = Invoke-Guard @('-Manifest', $manifestPath)
    $after = Get-ChildItem -LiteralPath $root -Recurse -File -Force | Sort-Object FullName |
        ForEach-Object { "$($_.FullName)=$($_.Length)=$((Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash)=$($_.LastWriteTimeUtc.Ticks)" }
    Assert (($before -join '|') -eq ($after -join '|')) 'the guard leaves the samples byte-identical'

    # 9. The real manifest, over the real samples.
    if ($SkipLive) {
        Write-Output 'skip - live samples not checked (-SkipLive)'
    } else {
        $live = Invoke-Guard @()
        Assert ($live.Code -eq 0) 'the recorded samples match the real manifest' $live.Text
        Assert ($live.Text -match 'ams000 452, TES000 117, phase3 5') 'the real manifest covers 452 + 117 + 5 files' $live.Text
    }
} finally {
    if (Test-Path -LiteralPath $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}

Write-Output "selfcheck: $count assertion(s) passed"
