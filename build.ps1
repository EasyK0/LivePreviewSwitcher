# Builds the program: dist\EVE-X-Preview.exe
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
New-Item -ItemType Directory -Force dist | Out-Null
cargo build --release --locked
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Copy-Item target\release\EVE-X-Preview.exe dist\ -Force
Get-Item dist\EVE-X-Preview.exe | ForEach-Object { '{0} {1:N0} KB  {2}' -f $_.Name, ($_.Length / 1KB), (Get-FileHash $_).Hash }
