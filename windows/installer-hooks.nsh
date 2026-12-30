!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog 'taskkill /F /IM "${MAINBINARYNAME}.exe" /T'
  Sleep 300
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode <> 1
    ClearErrors
    ${GetOptions} $CMDLINE "/R" $R0
    ${If} ${Errors}
      ${IfNot} ${FileExists} "$APPDATA\${BUNDLEID}\settings.json"
        ReadRegStr $R1 HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "LyricsRPC"
        ${If} $R1 == ""
          WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "LyricsRPC" '"$INSTDIR\${MAINBINARYNAME}.exe" --autostart'
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog 'taskkill /F /IM "${MAINBINARYNAME}.exe" /T'
  Sleep 300

  ClearErrors
  ${GetOptions} $CMDLINE "/DELETEAPPDATA" $R0
  ${IfNot} ${Errors}
    StrCpy $DeleteAppDataCheckboxState 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    StrCpy $R2 0
    ClearErrors
    ${GetOptions} $CMDLINE "/UPDATE" $R0
    ${IfNot} ${Errors}
      StrCpy $R2 1
    ${EndIf}
    ClearErrors
    ${GetOptions} $CMDLINE "/R" $R0
    ${IfNot} ${Errors}
      StrCpy $R2 1
    ${EndIf}

    ${If} $R2 == 0
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "LyricsRPC"
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "LyricsRPC"

      Delete "$SMSTARTUP\LyricsRPC.lnk"

      DeleteRegKey HKCU "${MANUPRODUCTKEY}"
      DeleteRegKey /ifempty HKCU "${MANUKEY}"

      RMDir /r "$APPDATA\${BUNDLEID}"
      RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
      RMDir /r "$LOCALAPPDATA\${MAINBINARYNAME}.exe.WebView2"
    ${EndIf}
  ${EndIf}
!macroend
