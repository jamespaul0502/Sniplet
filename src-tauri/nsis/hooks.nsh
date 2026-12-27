; Sniplet NSIS installer hooks
; Automatically terminate any running Sniplet instance before overwrite-install or uninstall
; so tray-resident instances never block silent/1-click upgrades.

!ifndef MUI_UNICON
  !define MUI_UNICON "${TAURIDIR}\icons\icon.ico"
!endif

!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog 'taskkill /F /T /IM "${MAINBINARYNAME}.exe"'
  Sleep 300
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Notify Windows Explorer to refresh file/shortcut icon caches after upgrade
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x0000, p 0, p 0)'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog 'taskkill /F /T /IM "${MAINBINARYNAME}.exe"'
  Sleep 300
!macroend
