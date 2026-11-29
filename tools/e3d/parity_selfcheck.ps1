<#
.SYNOPSIS
  Offline self-check for the commit-parity gate (.kiro/specs/write-path-commit-parity):
  parses parity_gate.ps1, validates parity_exempt.tsv's format against the
  session-diff reader (scope<TAB>word<TAB>reason, scopes session|page0, '#' comments),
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

$scopes = @('session', 'page0')
$exempt = Join-Path $PSScriptRoot 'parity_exempt.tsv'
$lines = 0
foreach ($line in (Get-Content $exempt)) {
    $t = $line.TrimEnd()
    if (-not $t -or $t.StartsWith('#')) { continue }
    $cols = $t -split "`t"
    Assert ($cols.Count -ge 3) "exempt line needs scope<TAB>word<TAB>reason: $t"
    Assert ($scopes -contains $cols[0]) "exempt scope must be session|page0: $t"
    Assert ($cols[1] -match '^\d+$' -and [int]$cols[1] -lt 512) "exempt word 0..511: $t"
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

Write-Output "PASS parity self-check ($count assertions)"
