; Windows installer for the native app (crates/native-app).
;
; Built by .github/workflows/release-windows.yml. Locally, after the build:
;   node scripts\generate-third-party-licenses.ts <path>\licenses
;   makensis -DVERSION=2.36.0 -DEXE=<path>\vrcx-0-native.exe -DLICENSES=<path>\licenses -DOUTFILE=<path>\setup.exe crates\native-app\installer\vrcx-0-syn.nsi
;
; Per-user install, no admin prompt: %LOCALAPPDATA%\Programs\VRCX-0-Syn.
; It sits beside a WebView (Tauri) VRCX-0 install and shares its data
; folder (%APPDATA%\VRCX-0), its notification app id and its autostart entry.
;
; Switches. The native updater (src/platform/updater.rs) passes
; /P /UPDATE /R /ARGS <the app's arguments>:
;   /S       silent
;   /P       passive: no questions, a progress window that closes when done
;   /UPDATE  update of an existing install: no new desktop shortcut
;   /R       start the app when done, with everything after /ARGS

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
    !error "Pass -DVERSION=<version>"
!endif
!ifndef EXE
    !error "Pass -DEXE=<path to vrcx-0-native.exe>"
!endif
!ifndef LICENSES
    !error "Pass -DLICENSES=<folder written by scripts\generate-third-party-licenses.ts>"
!endif
!ifndef OUTFILE
    !define OUTFILE "VRCX-0-Syn_${VERSION}_windows_x86_64-setup.exe"
!endif

!define PRODUCT "VRCX-0-Syn"
!define EXE_NAME "VRCX-0-Syn.exe"
; makensis runs from this folder, so the repository root is three up.
!define ROOT "..\..\.."
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT}"
; Toasts (src/platform/desktop_notifier.rs APP_ID).
!define AUMID "com.vrcx-0.app"
; `vrcx-0://` links. The installer never writes this: the app does when the
; user presses Repair (Settings > Advanced), so an install here takes the
; links from no other app by itself.
!define LINK_KEY "Software\Classes\vrcx-0"
!define AUMID_KEY "Software\Classes\AppUserModelId\${AUMID}"
; Start with Windows (src/platform/autostart.rs APP_NAME).
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define RUN_VALUE "VRCX-0"

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include StrFunc.nsh
${StrStr}
${UnStrStr}

Name "${PRODUCT}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
BrandingText "${PRODUCT} ${VERSION}"

!define MUI_ICON "${ROOT}\crates\native-app\assets\icons\icon.ico"
!define MUI_UNICON "${ROOT}\crates\native-app\assets\icons\icon.ico"
!define MUI_ABORTWARNING

Var Passive
Var Update
Var Restart
Var AppArgs

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE_NAME}"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
    ${GetParameters} $0
    ; Everything after /ARGS belongs to the app, so read the switches from
    ; what comes before it.
    ${StrStr} $1 $0 "/ARGS"
    ${If} $1 != ""
        StrLen $2 $1
        StrLen $3 $0
        IntOp $3 $3 - $2
        StrCpy $0 $0 $3
        StrCpy $AppArgs $1 "" 5
    ${EndIf}
    ClearErrors
    ${GetOptions} $0 "/P" $1
    ${IfNot} ${Errors}
        StrCpy $Passive 1
        SetAutoClose true
    ${EndIf}
    ClearErrors
    ${GetOptions} $0 "/UPDATE" $1
    ${IfNot} ${Errors}
        StrCpy $Update 1
    ${EndIf}
    ClearErrors
    ${GetOptions} $0 "/R" $1
    ${IfNot} ${Errors}
        StrCpy $Restart 1
    ${EndIf}
    ${If} ${Silent}
        StrCpy $Passive 1
    ${EndIf}
FunctionEnd

Function SkipWhenPassive
    ${If} $Passive == 1
        Abort
    ${EndIf}
FunctionEnd

; The updater starts this installer and then exits; a manual install may
; find the app still running (it keeps running in the tray). Wait for the
; executable to be free, then ask (or give up when silent).
!macro WaitForAppExit
    StrCpy $R9 0
    ${Do}
        ${IfNot} ${FileExists} "$INSTDIR\${EXE_NAME}"
            ${Break}
        ${EndIf}
        ClearErrors
        FileOpen $R8 "$INSTDIR\${EXE_NAME}" a
        ${IfNot} ${Errors}
            FileClose $R8
            ${Break}
        ${EndIf}
        IntOp $R9 $R9 + 1
        ${If} $R9 < 50
            Sleep 200
            ${Continue}
        ${EndIf}
        ${If} ${Silent}
            Abort "${PRODUCT} is still running."
        ${EndIf}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${PRODUCT} is still running. Quit it (tray icon, Quit) and click Retry." /SD IDCANCEL IDRETRY +2
        Abort "${PRODUCT} is still running."
        StrCpy $R9 0
    ${Loop}
!macroend

Section "Install"
    SetOutPath "$INSTDIR"
    !insertmacro WaitForAppExit

    File "/oname=${EXE_NAME}" "${EXE}"
    File "/oname=icon.png" "${ROOT}\crates\native-app\assets\icons\128x128.png"
    ; The "Open source licenses" dialog reads these from beside the exe.
    CreateDirectory "$INSTDIR\licenses"
    File "/oname=licenses\third-party-licenses.json" "${LICENSES}\third-party-licenses.json"
    File "/oname=licenses\THIRD_PARTY_NOTICES.txt" "${LICENSES}\THIRD_PARTY_NOTICES.txt"
    WriteUninstaller "$INSTDIR\uninstall.exe"

    CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${EXE_NAME}"
    ${If} $Update != 1
        CreateShortcut "$DESKTOP\${PRODUCT}.lnk" "$INSTDIR\${EXE_NAME}"
    ${EndIf}

    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE_NAME}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PRODUCT}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    IntFmt $0 "0x%08X" $0
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"

    ; Lets toasts show the app's name and icon without a packaged identity.
    WriteRegStr HKCU "${AUMID_KEY}" "DisplayName" "VRCX-0"
    WriteRegStr HKCU "${AUMID_KEY}" "IconUri" "$INSTDIR\icon.png"
SectionEnd

Function .onInstSuccess
    ${If} $Restart == 1
        Exec '"$INSTDIR\${EXE_NAME}" $AppArgs'
    ${EndIf}
FunctionEnd

Section "Uninstall"
    !insertmacro WaitForAppExit

    Delete "$INSTDIR\${EXE_NAME}"
    Delete "$INSTDIR\icon.png"
    Delete "$INSTDIR\uninstall.exe"
    Delete "$INSTDIR\licenses\third-party-licenses.json"
    Delete "$INSTDIR\licenses\THIRD_PARTY_NOTICES.txt"
    RMDir "$INSTDIR\licenses"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\${PRODUCT}.lnk"
    Delete "$DESKTOP\${PRODUCT}.lnk"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"

    ; Shared with the WebView app: only remove what points at this install.
    ReadRegStr $0 HKCU "${RUN_KEY}" "${RUN_VALUE}"
    ${UnStrStr} $1 $0 "$INSTDIR\${EXE_NAME}"
    ${If} $1 != ""
        DeleteRegValue HKCU "${RUN_KEY}" "${RUN_VALUE}"
    ${EndIf}
    ; The WebView app names itself through its shortcut, not this key.
    ReadRegStr $0 HKCU "${AUMID_KEY}" "IconUri"
    ${If} $0 == "$INSTDIR\icon.png"
        DeleteRegKey HKCU "${AUMID_KEY}"
    ${EndIf}
    ; `vrcx-0://` links, if Repair pointed them at this install.
    ReadRegStr $0 HKCU "${LINK_KEY}\shell\open\command" ""
    ${UnStrStr} $1 $0 "$INSTDIR\${EXE_NAME}"
    ${If} $1 != ""
        DeleteRegKey HKCU "${LINK_KEY}"
    ${EndIf}
    ; The data folder (%APPDATA%\VRCX-0) stays: the WebView app uses it too.
SectionEnd
