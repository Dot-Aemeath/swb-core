#Requires -Version 7
# Compile the synthetic timing programs only in an isolated test package.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
. "$root/env.ps1"
$stage = New-Stage
Write-Host "Testing in $stage"
Copy-Item "$root/*.blood", "$root/fixtures/*.blood", "$root/python/_swb_host.c" $stage
$names = 'SWB_TEST_DATA', 'SWB_RULESET', 'SWB_TEST_PROGRAMS', 'SWB_GENERATED'
$saved = @{}
$names | ForEach-Object { $saved[$_] = [Environment]::GetEnvironmentVariable($_) }
Push-Location $root
try {
    $env:SWB_TEST_DATA = "$root/../swb-core/data"
    $env:SWB_RULESET = 'reference'
    $env:SWB_TEST_PROGRAMS = '1'
    $env:SWB_GENERATED = $stage
    Invoke-Checked $python -B tools/bytecode.py
    Set-Location $stage
    Invoke-Checked blood test @args
} finally {
    Pop-Location
    $names | ForEach-Object { [Environment]::SetEnvironmentVariable($_, $saved[$_]) }
}
