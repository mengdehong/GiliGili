Unicode true
!include "x64.nsh"

!define APP_NAME "GiliGili"
!define APP_EXE "giligili.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"

Name "${APP_NAME}"
OutFile "${OUTPUT_PATH}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

!macro InstallPayloadFile Source Name
    File "${Source}\${Name}"
!macroend

!macro RemovePayloadFile Source Name
    ClearErrors
    Delete "$INSTDIR\${Name}"
    IfErrors 0 +4
    MessageBox MB_OK|MB_ICONSTOP "Could not remove ${Name}. Close ${APP_NAME} and try again." /SD IDOK
    SetErrorLevel 1
    Abort
!macroend

!macro Payload Action
    !insertmacro ${Action} "${APP_DIR}" "${APP_EXE}"
    !insertmacro ${Action} "${MPV_DIR}" "libmpv-2.dll"
    !insertmacro ${Action} "${VULKAN_DIR}" "vulkan-1.dll"
    !insertmacro ${Action} "${WEBVIEW_DIR}" "WebView2Loader.dll"
!macroend

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} requires 64-bit Windows." /SD IDOK
        Abort
    ${EndIf}
FunctionEnd

Section
    SetOutPath "$INSTDIR"
    !insertmacro Payload InstallPayloadFile
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"

    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
    SetOutPath "$TEMP"
    !insertmacro Payload RemovePayloadFile
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\${APP_NAME}.lnk"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
