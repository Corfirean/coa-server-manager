!macro NSIS_HOOK_POSTINSTALL
  ${If} "${PRODUCTNAME}" != "CSM Modules Preview"
    ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CSM Modules Preview" "UninstallString"
    ${If} $R0 == ""
      ReadRegStr $R0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\CSM Modules Preview" "UninstallString"
    ${EndIf}
    ${If} $R0 != ""
      ExecWait '$R0 /S'
    ${EndIf}
  ${EndIf}
!macroend
