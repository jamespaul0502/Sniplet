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
  ; Explicitly refresh Windows Explorer icon cache for the upgraded binary and existing shortcuts
  System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$INSTDIR\${MAINBINARYNAME}.exe", p 0)'
  ${If} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
    CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\${MAINBINARYNAME}.exe" 0
    !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
    System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$DESKTOP\${PRODUCTNAME}.lnk", p 0)'
  ${EndIf}
  ${If} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\${MAINBINARYNAME}.exe" 0
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$SMPROGRAMS\${PRODUCTNAME}.lnk", p 0)'
  ${EndIf}
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x0000, p 0, p 0)'
  ; 32-bit NSIS on 64-bit Windows must use Sysnative to reach 64-bit System32\ie4uinit.exe
  ${If} ${FileExists} "$WINDIR\Sysnative\ie4uinit.exe"
    nsExec::ExecToLog '"$WINDIR\Sysnative\ie4uinit.exe" -show'
  ${ElseIf} ${FileExists} "$WINDIR\System32\ie4uinit.exe"
    nsExec::ExecToLog '"$WINDIR\System32\ie4uinit.exe" -show'
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog 'taskkill /F /T /IM "${MAINBINARYNAME}.exe"'
  Sleep 300
!macroend
