Unicode true
!include "x64.nsh"
!include "FileFunc.nsh"

!define APP_EXE "giligili.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
!define CLASSES_KEY "Software\Classes"
!define VIDEO_PROG_ID "GiliGili.Video"
!define VIDEO_CLASS_KEY "${CLASSES_KEY}\${VIDEO_PROG_ID}"
!define BILIBILI_PROTOCOL_KEY "${CLASSES_KEY}\bilibili"
!define SHCNE_ASSOCCHANGED 0x08000000
!define SHCNF_IDLIST 0

Name "${APP_NAME}"
OutFile "${OUTPUT_PATH}"
Icon "${APP_ICON}"
UninstallIcon "${APP_ICON}"
VIProductVersion "${WINDOWS_VERSION}"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "FileDescription" "${APP_NAME} Installer"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Var UpdatePid

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

!macro InstallPayloadFile Source Name
    ClearErrors
    File "${Source}\${Name}"
    IfErrors 0 +2
    Abort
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
    !insertmacro ${Action} "${MPV_DIR}" "libmpv-2.dll"
    !insertmacro ${Action} "${VULKAN_DIR}" "vulkan-1.dll"
    !insertmacro ${Action} "${APP_DIR}" "${APP_EXE}"
!macroend

!macro RemoveAssociationCommand Key
    DeleteRegValue HKCU "${Key}\shell\open\command" ""
    DeleteRegKey /ifempty HKCU "${Key}\shell\open\command"
    DeleteRegKey /ifempty HKCU "${Key}\shell\open"
    DeleteRegKey /ifempty HKCU "${Key}\shell"
!macroend

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} requires 64-bit Windows." /SD IDOK
        Abort
    ${EndIf}
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/UPDATEPID=" $UpdatePid
    ${If} ${Errors}
        Return
    ${EndIf}
    IfFileExists "$INSTDIR\${APP_EXE}" +3
    MessageBox MB_OK|MB_ICONSTOP "The existing ${APP_NAME} installation was not found."
    Abort
    System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $UpdatePid) p.r0 ?e'
    Pop $1
    ${If} $0 P<> 0
        System::Call 'kernel32::WaitForSingleObject(p r0, i 45000) i.r1'
        System::Call 'kernel32::CloseHandle(p r0)'
        ${If} $1 != 0
            MessageBox MB_OK|MB_ICONSTOP "Close ${APP_NAME} and try the update again."
            Abort
        ${EndIf}
    ${ElseIf} $1 != 87
        MessageBox MB_OK|MB_ICONSTOP "Could not wait for ${APP_NAME} to exit."
        Abort
    ${EndIf}
    SetSilent silent
FunctionEnd

Function .onInstSuccess
    ${If} $UpdatePid != ""
        Exec '"$INSTDIR\${APP_EXE}"'
    ${EndIf}
FunctionEnd

Function .onInstFailed
    ${If} $UpdatePid != ""
        MessageBox MB_OK|MB_ICONSTOP "Could not install the ${APP_NAME} update. Close ${APP_NAME} and try again."
    ${EndIf}
FunctionEnd

Function un.RemoveAssociations
    ReadRegStr $0 HKCU "${VIDEO_CLASS_KEY}\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\${APP_EXE}" --open-file "%1"'
        StrCpy $1 0
        ${Do}
            EnumRegKey $2 HKCU "${CLASSES_KEY}" $1
            ${If} $2 == ""
                ${ExitDo}
            ${EndIf}
            StrCpy $3 $2 1
            ${If} $3 == "."
                DeleteRegValue HKCU "${CLASSES_KEY}\$2\OpenWithProgids" "${VIDEO_PROG_ID}"
            ${EndIf}
            IntOp $1 $1 + 1
        ${Loop}
        !insertmacro RemoveAssociationCommand "${VIDEO_CLASS_KEY}"
        DeleteRegValue HKCU "${VIDEO_CLASS_KEY}" ""
        DeleteRegValue HKCU "${VIDEO_CLASS_KEY}" "FriendlyTypeName"
        DeleteRegKey /ifempty HKCU "${VIDEO_CLASS_KEY}"
    ${EndIf}

    ReadRegStr $0 HKCU "${BILIBILI_PROTOCOL_KEY}\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\${APP_EXE}" "%1"'
        !insertmacro RemoveAssociationCommand "${BILIBILI_PROTOCOL_KEY}"
        DeleteRegValue HKCU "${BILIBILI_PROTOCOL_KEY}" ""
        DeleteRegValue HKCU "${BILIBILI_PROTOCOL_KEY}" "URL Protocol"
        DeleteRegKey /ifempty HKCU "${BILIBILI_PROTOCOL_KEY}"
    ${EndIf}

    System::Call 'shell32::SHChangeNotify(i ${SHCNE_ASSOCCHANGED}, i ${SHCNF_IDLIST}, p 0, p 0)'
FunctionEnd

Section
    SetOutPath "$INSTDIR"
    !insertmacro Payload InstallPayloadFile
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"

    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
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
    Call un.RemoveAssociations
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\${APP_NAME}.lnk"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
