; Vmux Windows NSIS installer hooks (per-user install, VMX-972 Phase 6)
; Registers vmux:// URL protocol under HKCU\Software\Classes\vmux and records
; Vmux.exe + Vmux Service.exe installation paths.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\vmux" "" "URL:Vmux Protocol"
  WriteRegStr HKCU "Software\Classes\vmux" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\vmux\DefaultIcon" "" "$INSTDIR\Vmux.exe,0"
  WriteRegStr HKCU "Software\Classes\vmux\shell\open\command" "" '"$INSTDIR\Vmux.exe" "%1"'

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\Vmux.exe" "" "$INSTDIR\Vmux.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\Vmux.exe" "Path" "$INSTDIR"

  WriteRegStr HKCU "Software\Vmux" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Vmux" "Identifier" "ai.vmux.desktop"
  WriteRegStr HKCU "Software\Vmux\Service" "Executable" "$INSTDIR\Vmux Service.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog 'taskkill /F /IM "Vmux.exe"'
  nsExec::ExecToLog 'taskkill /F /IM "Vmux Service.exe"'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Classes\vmux"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\Vmux.exe"
  DeleteRegKey HKCU "Software\Vmux\Service"
!macroend
