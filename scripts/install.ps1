<#
.SYNOPSIS
  Installs PassLocker for all users. Asks for admin rights.
.DESCRIPTION
  Copies the program to "C:\Program Files\PassLocker" and adds it to the start
  menu. Only admins can change either of them, so malware without admin rights
  cannot replace the app with a fake. Run it again to update. -Uninstall
  removes both. The vault in %APPDATA%\PassLocker is never touched.
#>
param([switch]$Uninstall)

$ErrorActionPreference = 'Stop'
$target = Join-Path $env:ProgramFiles 'PassLocker'
$program = Join-Path $target 'passlocker.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'PassLocker.lnk'

$source = Join-Path $PSScriptRoot 'passlocker.exe'
if (-not (Test-Path -LiteralPath $source)) {
    $source = Join-Path $PSScriptRoot '..\target\release\passlocker.exe'
}
if (-not $Uninstall -and -not (Test-Path -LiteralPath $source)) {
    throw 'Build it first: cargo build --release -p passlocker'
}
if (Get-Process passlocker -ErrorAction SilentlyContinue) {
    throw 'PassLocker is running. Please close it first.'
}

$identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    if ($Uninstall) { $arguments += ' -Uninstall' }
    $shell = (Get-Process -Id $PID).Path
    $elevated = Start-Process $shell $arguments -Verb RunAs -Wait -PassThru
    if ($elevated.ExitCode -ne 0) { throw 'That did not work: a step failed.' }
    if ($Uninstall) { Write-Host "Removed. Your vault is still in $env:APPDATA\PassLocker." }
    else { Write-Host "Installed: $program" }
    return
}

if ($Uninstall) {
    foreach ($file in $shortcut, $program) {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
    if ((Test-Path -LiteralPath $target) -and -not (Get-ChildItem -LiteralPath $target -Force)) {
        Remove-Item -LiteralPath $target
    }
    return
}

New-Item -ItemType Directory -Force $target | Out-Null
Copy-Item -LiteralPath $source $program -Force
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
$link.TargetPath = $program
$link.WorkingDirectory = $target
$link.Description = 'PassLocker'
$link.Save()
