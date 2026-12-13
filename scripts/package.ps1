# Creates dist/Luma-portable-win64.zip from the release build.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root "dist"
$stage = Join-Path $dist "Luma"
Remove-Item -Recurse -Force $dist -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $root "target\release\luma.exe") (Join-Path $stage "Luma.exe")
Copy-Item (Join-Path $root "README.md") $stage
Copy-Item (Join-Path $root "LICENSE") $stage
Compress-Archive -Path $stage -DestinationPath (Join-Path $dist "Luma-portable-win64.zip") -Force
Write-Host "Created $dist\Luma-portable-win64.zip"
