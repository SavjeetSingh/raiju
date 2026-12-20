# Builds Raiju and its setup file, which ends up in target\installer.
# Needs Inno Setup 6: winget install JRSoftware.InnoSetup
param([string[]]$Options = @())
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$places = "$env:LOCALAPPDATA\Programs", ${env:ProgramFiles(x86)}, $env:ProgramFiles
$inno = $places | ForEach-Object { "$_\Inno Setup 6\ISCC.exe" } | Where-Object { Test-Path $_ } |
    Select-Object -First 1
if (-not $inno) { throw 'Inno Setup 6 is missing. Run: winget install JRSoftware.InnoSetup' }
Push-Location $root
try {
    # cargo writes its progress as if it were an error.
    $ErrorActionPreference = 'Continue'
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Raiju did not build' }
    & $inno /Qp @Options installer\raiju.iss
    if ($LASTEXITCODE) { throw 'The setup file was not made' }
} finally { Pop-Location }
Get-ChildItem "$root\target\installer\*.exe" | Select-Object FullName, Length
