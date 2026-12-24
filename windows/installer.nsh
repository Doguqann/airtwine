; The program writes these for itself, so they have to go with it.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\*\shell\Airtwine"
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\io.github.airtwine"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Airtwine"
  ${EndIf}
!macroend
