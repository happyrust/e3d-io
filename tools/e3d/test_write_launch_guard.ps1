# Exercise the same pre-start guard as the live scripts. No program under test is executed.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/project_runtime.ps1"
. "$PSScriptRoot/project_parity_fixture.ps1"
. "$PSScriptRoot/x5_runtime.ps1"
$top = [IO.Path]::GetTempPath()
Assert-X5Environment $top
$test = Join-Path $top ("g1-guard-" + [guid]::NewGuid().ToString('N'))
$launcher = Join-Path $test 'unapproved.cmd'
$sample = Join-Path $test 'AvevaMarineSample'
$install = Join-Path $test 'unqualified'
$previous = $env:E3DIO_G1_RUNNER_SHA256
$prior = @{}
$names = 'AVEVA_DESIGN_USER','AVEVA_DESIGN_WORK','AVEVA_DESIGN_DFLTS','AVEVA_APPLICATION_DATA',
    'AVEVA_DESIGN_ABA_LOG','AVEVA_DESIGN_LOG','PDMSUSER','PDMSWK','PDMSLOG'
try {
    $null = New-Item -Type Directory -Path $test
    $null = New-Item -Type Directory -Path $sample,$install
    foreach ($key in $names) {
        $prior[$key] = [Environment]::GetEnvironmentVariable($key)
        [Environment]::SetEnvironmentVariable($key, $test, 'Process')
    }
    [IO.File]::WriteAllText($launcher, ('@echo FAIL>"' + "$test\invoked" + '"'))
    foreach ($name in 'des.exe','core.dll','Core3D.dll') {
        [IO.File]::WriteAllText("$install\$name", $name)
    }
    $cases = @(
        @('', 'Set E3DIO_G1_RUNNER_SHA256*'),
        @('not-a-pin', 'Set E3DIO_G1_RUNNER_SHA256*'),
        @((Get-FileHash -LiteralPath $launcher).Hash, 'TTY launch blocked:*unknown E3D 3.1 runtime*')
    )
    foreach ($case in $cases) {
        $env:E3DIO_G1_RUNNER_SHA256 = $case[0]
        try {
            Assert-GuardedWriteLaunch $install $launcher $sample
            throw 'Unexpectedly approved an untrusted launcher'
        } catch {
            if ($_.Exception.Message -notlike $case[1]) { throw }
        }
    }
    if (Test-Path -LiteralPath "$test\invoked") { throw 'The launcher was executed' }
    'PASS missing or invalid external pin and unqualified runtime refused before launch'
} finally {
    foreach ($key in $prior.Keys) { [Environment]::SetEnvironmentVariable($key, $prior[$key], 'Process') }
    $env:E3DIO_G1_RUNNER_SHA256 = $previous
    if (Test-Path -LiteralPath $test) {
        Assert-NoReparse $test
        foreach ($item in (Get-ChildItem -LiteralPath $test -Force -Recurse)) { Assert-NoReparse $item.FullName }
        if ((Split-Path $test -Parent) -ne $top.TrimEnd('\') -or (Split-Path $test -Leaf) -notmatch '^g1-guard-[a-f0-9]{32}$') { throw 'Wrong temporary root' }
        Remove-Item -LiteralPath $test -Recurse -Force
    }
}
