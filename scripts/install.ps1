# Turns on Zcopier's right-click menu and right-button drag and drop
# for the current user (no admin rights needed).
$ErrorActionPreference = "Stop"
$dll = Join-Path $PSScriptRoot "zcopier_shell.dll"
if (-not (Test-Path $dll)) { throw "$dll not found" }
$p = Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/s", "`"$dll`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "regsvr32 returned $($p.ExitCode)" }
Write-Host "File Explorer integration turned on."
Write-Host "If the entries don't show up right away, close and reopen File Explorer windows."
