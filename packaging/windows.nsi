Unicode true
RequestExecutionLevel user
ManifestSupportedOS all
Name "StatWisp"
!ifndef AppBinary
    !define AppBinary "..\target\release\statwisp.exe"
!endif
!ifndef SetupPath
    !define SetupPath "..\target\dist\StatWisp-${AppVersion}-windows-x86_64-setup.exe"
!endif
OutFile "${SetupPath}"
InstallDir "$LOCALAPPDATA\Programs\StatWisp"
SetCompressor /SOLID lzma
SetCompressorDictSize 16
AllowSkipFiles off

!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

; Keep the per-user registration and custom path from Inno Setup.
!define UninstallKey "Software\Microsoft\Windows\CurrentVersion\Uninstall\StatWisp_is1"
Var PreviousDir
Var UpdateMode

!macro ReadInstallLocation target
    ReadRegStr ${target} HKCU "${UninstallKey}" "InstallLocation"
    ${If} ${target} != ""
        GetFullPathName ${target} "${target}"
    ${EndIf}
!macroend

Page directory SelectDirectory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Function .onInit
    ${Unless} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "StatWisp requires 64-bit Windows." /SD IDOK
        Abort
    ${EndUnless}
    SetRegView 64
    !insertmacro ReadInstallLocation $0
    ${If} $0 != ""
    ${AndIf} ${FileExists} "$0\statwisp.exe"
        ReadRegStr $1 HKCU "${UninstallKey}" "Inno Setup: App Path"
        ${If} $1 != ""
        ${AndIf} ${FileExists} "$0\unins000.exe"
            GetFullPathName $1 "$1"
            ${If} $1 == $0
                StrCpy $PreviousDir "$0"
            ${EndIf}
        ${Else}
            ReadRegStr $1 HKCU "${UninstallKey}" "DisplayName"
            ${If} $1 == "StatWisp"
            ${AndIf} ${FileExists} "$0\Uninstall StatWisp.exe"
                StrCpy $PreviousDir "$0"
            ${EndIf}
        ${EndIf}
    ${EndIf}
    ${GetParameters} $1
    ${GetOptions} $1 "/UPDATE" $2
    ${Unless} ${Errors}
        GetFullPathName $2 "$INSTDIR"
        ${If} $PreviousDir == ""
        ${OrIf} $PreviousDir != $2
        ${OrIf} ${FileExists} "$2\statwisp.portable"
            SetErrorLevel 3
            Abort
        ${EndIf}
        StrCpy $UpdateMode "1"
    ${EndUnless}
    ${If} $PreviousDir != ""
        StrCpy $INSTDIR "$PreviousDir"
    ${EndIf}
FunctionEnd

Function SelectDirectory
    ${If} $PreviousDir != ""
        Abort
    ${EndIf}
FunctionEnd

Section "StatWisp"
    !insertmacro ReadInstallLocation $0
    GetFullPathName $1 "$INSTDIR"
    ${If} $0 != $PreviousDir
    ${OrIf} ${FileExists} "$INSTDIR\statwisp.portable"
        Goto conflict
    ${EndIf}
    ${If} $PreviousDir == ""
        ${If} ${FileExists} "$INSTDIR\statwisp.exe"
        ${OrIf} ${FileExists} "$INSTDIR\LICENSE"
        ${OrIf} ${FileExists} "$INSTDIR\unins*.exe"
        ${OrIf} ${FileExists} "$SMPROGRAMS\StatWisp.lnk"
            Goto conflict
        ${EndIf}
    ${ElseIf} $PreviousDir != $1
        Goto conflict
    ${EndIf}
    ClearErrors
    SetOutPath "$INSTDIR"
    File "/oname=statwisp.exe" "${AppBinary}"
    ; The update helper backs up the executable and registered version.
    ${If} $UpdateMode == "1"
        WriteRegStr HKCU "${UninstallKey}" "DisplayVersion" "${AppVersion}"
        ${If} ${Errors}
            Abort "Could not update the registered StatWisp installation."
        ${EndIf}
        Goto installed
    ${EndIf}
    File "..\LICENSE"
    CreateShortcut "$SMPROGRAMS\StatWisp.lnk" "$INSTDIR\statwisp.exe"
    ${If} ${Errors}
        Abort "Could not install StatWisp. Close the running application and try again."
    ${EndIf}

    !ifndef AppRepository
        DeleteRegValue HKCU "${UninstallKey}" "URLInfoAbout"
        ClearErrors
    !endif
    ; An in-place upgrade keeps the original uninstaller for the same two files.
    ReadRegStr $0 HKCU "${UninstallKey}" "Inno Setup: App Path"
    ${If} $PreviousDir == ""
    ${OrIf} $0 == ""
    ${OrIfNot} ${FileExists} "$INSTDIR\unins000.exe"
        ClearErrors
        WriteUninstaller "$INSTDIR\Uninstall StatWisp.exe"
        WriteRegStr HKCU "${UninstallKey}" "UninstallString" '"$INSTDIR\Uninstall StatWisp.exe"'
        WriteRegStr HKCU "${UninstallKey}" "QuietUninstallString" '"$INSTDIR\Uninstall StatWisp.exe" /S'
    ${EndIf}
    WriteRegStr HKCU "${UninstallKey}" "DisplayName" "StatWisp"
    WriteRegStr HKCU "${UninstallKey}" "DisplayVersion" "${AppVersion}"
    WriteRegStr HKCU "${UninstallKey}" "DisplayIcon" "$INSTDIR\statwisp.exe"
    WriteRegStr HKCU "${UninstallKey}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UninstallKey}" "Publisher" "StatWisp"
    !ifdef AppRepository
        WriteRegStr HKCU "${UninstallKey}" "URLInfoAbout" "https://github.com/${AppRepository}"
    !endif
    WriteRegDWORD HKCU "${UninstallKey}" "NoModify" 1
    WriteRegDWORD HKCU "${UninstallKey}" "NoRepair" 1
    ${If} ${Errors}
        Abort "Could not register the StatWisp installation."
    ${EndIf}
    Goto installed
    conflict:
        MessageBox MB_OK|MB_ICONSTOP "StatWisp cannot safely replace existing files. Check the registered installation or choose an empty folder." /SD IDOK
        SetErrorLevel 3
        Abort
    installed:
SectionEnd

Section "Uninstall"
    SetRegView 64
    !insertmacro ReadInstallLocation $0
    GetFullPathName $1 "$INSTDIR"
    ${If} $0 == ""
    ${OrIf} $0 != $1
    ${OrIf} ${FileExists} "$INSTDIR\statwisp.portable"
        MessageBox MB_OK|MB_ICONSTOP "This directory does not match the registered StatWisp installation." /SD IDOK
        SetErrorLevel 3
        Abort
    ${EndIf}
    ClearErrors
    Delete "$INSTDIR\statwisp.exe"
    ${If} ${Errors}
        Abort "Close StatWisp before uninstalling."
    ${EndIf}
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\Uninstall StatWisp.exe"
    Delete "$SMPROGRAMS\StatWisp.lnk"
    DeleteRegKey HKCU "${UninstallKey}"
    RMDir "$INSTDIR"
SectionEnd
