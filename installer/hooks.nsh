; Undo what the app itself set up. Updates keep it.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Tributary"
    Delete "$APPDATA\app.tributary.desktop\autostart-initialized"
    Delete "$INSTDIR\extension\pairing.json"
  ${EndIf}
!macroend
