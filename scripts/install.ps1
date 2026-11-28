# Attiva il menu contestuale e il trascinamento col tasto destro di Zcopier
# per l'utente corrente (nessun permesso di amministratore richiesto).
$ErrorActionPreference = "Stop"
$dll = Join-Path $PSScriptRoot "zcopier_shell.dll"
if (-not (Test-Path $dll)) { throw "Non trovo $dll" }
$p = Start-Process -FilePath "$env:SystemRoot\System32\regsvr32.exe" -ArgumentList "/s", "`"$dll`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "regsvr32 ha restituito $($p.ExitCode)" }
Write-Host "Integrazione con Esplora risorse attivata."
Write-Host "Se le voci non compaiono subito, chiudi e riapri le finestre di Esplora risorse."
