# Disattiva l'integrazione di Zcopier con Esplora risorse per l'utente corrente.
$ErrorActionPreference = "Stop"
$dll = Join-Path $PSScriptRoot "zcopier_shell.dll"
Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/u", "/s", "`"$dll`"" -Wait | Out-Null
Write-Host "Integrazione disattivata."
Write-Host "Esplora risorse puo' tenere la DLL caricata finche' non lo riavvii:"
Write-Host "per cancellare o aggiornare i file, riavvia Esplora risorse (Gestione attivita' > Esplora risorse > Riavvia)."
