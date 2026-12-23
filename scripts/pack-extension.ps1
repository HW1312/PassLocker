$ErrorActionPreference = 'Stop'
$project = Split-Path $PSScriptRoot
$package = Join-Path $project 'target\extension'
if (Test-Path -LiteralPath $package) { Remove-Item -LiteralPath $package -Recurse }
Copy-Item (Join-Path $project 'extension') $package -Recurse

$file = Join-Path $package 'manifest.json'
$manifest = Get-Content $file -Raw | ConvertFrom-Json -AsHashtable
$manifest.Remove('key')
$manifest | ConvertTo-Json -Depth 9 | Set-Content $file

$zip = Join-Path $project "target\PassLocker-extension-$($manifest.version).zip"
Compress-Archive (Join-Path $package '*') $zip -Force
Write-Host "Ready to upload: $zip"
