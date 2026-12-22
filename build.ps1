# Builds the four variants into dist\ (or only the named ones: .\build.ps1 High)
param([ValidateSet('High', 'Systems', 'Ultimate', 'New')][string[]]$Variants = @('High', 'Systems', 'Ultimate', 'New'))
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$features = @{ High = @('--no-default-features'); Systems = @('--no-default-features', '--features', 'systems'); Ultimate = @(); New = @('--features', 'new') }
New-Item -ItemType Directory -Force dist | Out-Null
foreach ($v in $Variants) {
    $extra = $features[$v]
    cargo build --release --locked @extra
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    Copy-Item target\release\EVE-X-Preview.exe "dist\EVE-X-Preview-$v.exe" -Force
}
Get-ChildItem dist\*.exe | ForEach-Object { '{0,-28} {1,7:N0} KB  {2}' -f $_.Name, ($_.Length / 1KB), (Get-FileHash $_).Hash }
