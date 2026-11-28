; Installer hooks for Zcopier.
;
; Explorer keeps zcopier_shell.dll loaded for as long as it runs, so the file
; cannot be overwritten or deleted. Windows does allow renaming a loaded DLL:
; we move it aside, mark the old copy for deletion at the next reboot, and
; Explorer picks up the new DLL the next time it opens a menu.

!macro ZC_MOVE_SHELL_DLL_ASIDE
  ; Zcopier may still be running in the notification area.
  Push $R9
  nsExec::Exec 'taskkill /IM zcopier.exe /F'
  Pop $R9
  ; Leftovers from earlier updates that are no longer loaded.
  Delete "$INSTDIR\zcopier_shell.*.old"
  IfFileExists "$INSTDIR\zcopier_shell.dll" 0 +5
    System::Call 'kernel32::GetTickCount() i .R9'
    Rename "$INSTDIR\zcopier_shell.dll" "$INSTDIR\zcopier_shell.$R9.old"
    Delete /REBOOTOK "$INSTDIR\zcopier_shell.$R9.old"
    Delete "$INSTDIR\zcopier_shell.dll"
  Pop $R9
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro ZC_MOVE_SHELL_DLL_ASIDE
!macroend

; Register the Explorer extension (per user, no admin needed).
!macro NSIS_HOOK_POSTINSTALL
  ExecWait '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\zcopier_shell.dll"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\zcopier_shell.dll"'
  !insertmacro ZC_MOVE_SHELL_DLL_ASIDE
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Delete /REBOOTOK "$INSTDIR\zcopier_shell.*.old"
  RMDir /REBOOTOK "$INSTDIR"
!macroend
