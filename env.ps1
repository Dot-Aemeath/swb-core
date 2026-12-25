# Dot-source from PowerShell 7: finds Blood, Clang, lld-link and Python.
if (-not (Get-Command blood -ErrorAction Ignore)) {
    $env:PATH = "$env:LOCALAPPDATA\Programs\Blood\bin;$env:PATH"
}
if (-not $env:BLOOD_CC) {
    $clang = "$env:ProgramFiles\LLVM\bin\clang.exe"
    if (-not (Test-Path $clang)) { $clang = (Get-Command clang -ErrorAction Ignore).Source }
    if (-not $clang) { throw 'Clang 16+ not found. Run: winget install LLVM.LLVM' }
    $env:BLOOD_CC = $clang
}
$env:PATH = "$(Split-Path $env:BLOOD_CC);$env:PATH"
$python = $env:SWB_PYTHON ?? 'python'
foreach ($tool in 'blood', 'lld-link', $python) {
    if (-not (Get-Command $tool -ErrorAction Ignore)) { throw "$tool not found" }
}
$env:PYTHONUTF8 = '1'

function Invoke-Checked([string]$exe) {
    & $exe @args
    if ($LASTEXITCODE) { throw "$exe $args failed with exit code $LASTEXITCODE" }
}

function New-Stage {
    (New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "swb-$([guid]::NewGuid().ToString('N'))")).FullName
}

function Write-Sums([string]$dir, [string[]]$names, [string]$out) {
    $rows = $names | ForEach-Object { "$((Get-FileHash (Join-Path $dir $_)).Hash.ToLower())  $_`n" }
    [IO.File]::WriteAllText($out, -join $rows)
}
