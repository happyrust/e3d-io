<#
.SYNOPSIS
  Offline self-check for the commit-parity gate (.kiro/specs/write-path-commit-parity):
  parses parity_gate.ps1, validates parity_exempt.tsv's format against the
  session-diff reader (scope<TAB>key<TAB>reason, '#' comments; a word index for the
  scopes session|page0|page1, a difference key for record|table),
  renders parity_e3d.mac.template offline and parses parity_ops.json. No E3D needed.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools/e3d/parity_selfcheck.ps1
#>
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$count = 0
function Assert([bool]$condition, [string]$name) { if (-not $condition) { throw $name }; $script:count++ }

$gate = Join-Path $PSScriptRoot 'parity_gate.ps1'
$tokens = $null; $errors = $null
$null = [Management.Automation.Language.Parser]::ParseFile($gate, [ref]$tokens, [ref]$errors)
Assert ($errors.Count -eq 0) "syntax parity_gate.ps1: $errors"

# The same shapes read_exempt_file accepts (src/bin/e3d-descriptor.rs).
$wordScopes = @('session', 'page0', 'page1')
$recordKey = '^([A-Z0-9]+/)?(header|implicit|members|explicit):.+$'
$tableKey = '^[^:]+:value:\d+(@.+)?$'
$exempt = Join-Path $PSScriptRoot 'parity_exempt.tsv'
$lines = 0
foreach ($line in (Get-Content $exempt -Encoding UTF8)) {
    $t = $line.TrimEnd()
    if (-not $t -or $t.StartsWith('#')) { continue }
    $cols = $t -split "`t"
    Assert ($cols.Count -ge 3) "exempt line needs scope<TAB>key<TAB>reason: $t"
    Assert ($cols[2].Trim().Length -gt 0) "exempt line needs a reason: $t"
    if ($wordScopes -contains $cols[0]) {
        Assert ($cols[1] -match '^\d+$' -and [int]$cols[1] -lt 512) "exempt word 0..511: $t"
    } elseif ($cols[0] -eq 'record') {
        Assert ($cols[1] -cmatch $recordKey) "record key is [NOUN/]header:N, implicit:N, members:..., explicit:NAME: $t"
    } elseif ($cols[0] -eq 'table') {
        Assert ($cols[1] -cmatch $tableKey) "table key is TABLE:value:N or TABLE:value:N@NOUN: $t"
    } else {
        Assert $false "exempt scope must be session|page0|page1|record|table: $t"
    }
    $lines++
}
Assert ($lines -gt 0) 'exempt table empty'

$text = Get-Content (Join-Path $PSScriptRoot 'parity_e3d.mac.template') -Raw
foreach ($k in @('LOGDIR', 'MACROLOG', 'OWNER')) { Assert ($text.Contains("{{$k}}")) "macro template missing {{$k}}" }
$render = $text
foreach ($k in @('LOGDIR', 'MACROLOG', 'OWNER')) { $render = $render.Replace("{{$k}}", 'offline') }
Assert ($render -notmatch '\{\{') 'macro template has unrenderable placeholders'
Assert ($render -match 'SAVEWORK') 'macro never SAVEWORKs'

$ops = Get-Content (Join-Path $PSScriptRoot 'parity_ops.json') -Raw | ConvertFrom-Json
Assert ($null -ne $ops.ops) 'parity_ops.json has no ops array'
# NEW issued at the owner puts the element at the head of the member list.
Assert (@($ops.ops)[0].at -eq 'first') 'parity_ops.json inserts where NEW at the owner does: "at": "first"'

$gateText = Get-Content $gate -Raw
Assert ($gateText -match '--page0\s+--content') 'parity_gate.ps1 compares content, not only the session page and page 0'

Write-Output "PASS parity self-check ($count assertions)"
