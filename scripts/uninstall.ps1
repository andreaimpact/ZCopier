# Turns off Zcopier's File Explorer integration for the current user.
$ErrorActionPreference = "Stop"
$dll = Join-Path $PSScriptRoot "zcopier_shell.dll"
Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/u", "/s", "`"$dll`"" -Wait | Out-Null
Write-Host "Integration turned off."
Write-Host "File Explorer may keep the DLL loaded until it restarts:"
Write-Host "to delete or update the files, restart File Explorer (Task Manager > Windows Explorer > Restart)."
