#Requires -Version 7
# Windows counterpart of build.sh. Produces swb.dll, swb_fast.dll, swb_core.pyd, swb.h and swb-decks.exe.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
. "$root/env.ps1"
$dest = "$root/out"
if ($env:SWB_BLOOD_BUILD) {
    if ($env:SWB_BLOOD_BUILD -notmatch '^[a-zA-Z0-9_-]+$') { throw 'Invalid SWB_BLOOD_BUILD' }
    $dest = "$dest/$env:SWB_BLOOD_BUILD"
}
New-Item -ItemType Directory -Force $dest | Out-Null
$oldData = $env:SWB_TEST_DATA
Push-Location $root
try {
    foreach ($tool in 'cards', 'bytecode', 'port_vectors', 'compile_rules', 'coverage_report') {
        Invoke-Checked $python -B "tools/$tool.py"
    }
    Write-Sums $root @('printed.blood', 'scripts.blood', 'supported.json', 'bytecode.blood', 'bytecode.json', 'vectors_tests.blood') "$root/out/generated.sha256"
    # Compile a copy so stale sources cannot enter the package. Kept for diagnostics.
    $stage = New-Stage
    Write-Host "Building from $stage"
    if (-not $env:SWB_TEST_DATA) { $env:SWB_TEST_DATA = "$root/../swb-core/data" }
    Copy-Item "$root/*.blood", "$root/python/_swb_host.c" $stage
    Set-Location $stage
    Invoke-Checked blood test
    Invoke-Checked blood check
    Invoke-Checked blood lint
    Invoke-Checked blood build swb --release --opt 3 --lto full --emit cdylib --emit-header "$dest/swb.h" -o "$dest/swb.dll"
    Invoke-Checked $env:BLOOD_CC --target=x86_64-pc-windows-msvc -O3 -march=x86-64-v3 -Wall -Wextra -Werror -shared -fuse-ld=lld "$root/python/_swb_fast.c" -o "$dest/swb_fast.dll"
    Invoke-Checked blood build swb.main --release --opt 3 -o "$dest/swb-decks.exe"
    Invoke-Checked $python -B "$root/tools/pack_module.py" $dest
    Write-Sums $dest @('swb.dll', 'swb_fast.dll', 'swb_core.pyd', 'swb.h', 'swb-decks.exe') "$dest/release.sha256"
} finally {
    Pop-Location
    $env:SWB_TEST_DATA = $oldData
}
