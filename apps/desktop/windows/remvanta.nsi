; The installer of Remvanta for Windows (NSIS 3, Unicode). Made by build.ps1 -Installer:
;
;   makensis /DVERSION=0.4.0 /DARCH=x64 /DSOURCE=<folder with Remvanta.exe> /DICON=<icon.ico> /DOUTFILE=<Remvanta-Setup.exe> remvanta.nsi
;
; It is the installer the apps before 0.4.0 had, around the new program: the same folder,
; the same entry in Windows' list of apps and the same options, so an installed 0.3.0
; updates itself with it.
;
; It installs for the person who runs it, in their own folder, so it never asks for an
; administrator. It is not code signed (decision 0003): Windows shows a warning the first time.
;
; The app updates itself by running the next version of this installer. Its updater (and
; the one of the apps before 0.4.0) starts it with:
;   /P  only show progress, ask nothing
;   /R  start Remvanta again when done
; and the app looks for uninstall.exe next to itself to know it was installed this way.
;
; The app draws its pages with Microsoft's WebView2, which Windows 11 has and nearly every
; Windows 10. Where it is missing, Microsoft's own small setup for it, carried inside this
; installer, puts it in for this person (give /DWEBVIEW2=<MicrosoftEdgeWebview2Setup.exe>).
;
; Written on a Mac and checked only for syntax with makensis on Linux. With the new program
; it has NEVER run.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!ifndef VERSION
  !error "give /DVERSION=x.y.z"
!endif
!ifndef SOURCE
  !error "give /DSOURCE=<folder with Remvanta.exe>"
!endif
!ifndef ICON
  !error "give /DICON=<the app's icon.ico>"
!endif
!ifndef OUTFILE
  !define OUTFILE "Remvanta-Setup.exe"
!endif
!ifndef ARCH
  !define ARCH "x64"
!endif

; A development build is installed as an app of its own, "Remvanta Dev" (/DAPP=...), with
; its own folder, its own entry in Windows' list and its own data. Tests use it.
!ifndef APP
  !define APP "Remvanta"
!endif
!define EXE "Remvanta.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"

Name "${APP}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "InstallDir"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "(c) Fahed Alhammadi"

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

Var Passive
Var Restart

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING

; During an update no page asks anything.
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenPassive
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP}"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
  StrCpy $Passive 0
  StrCpy $Restart 0
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
    StrCpy $Passive 1
    SetAutoClose true
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
    StrCpy $Restart 1
  ${EndIf}
  ClearErrors
  ; The app leaves this note when it installs an update by itself, with nobody at the PC:
  ; then nothing is shown at all. The app that starts afterwards puts the note away.
  ${If} ${FileExists} "$LOCALAPPDATA\${APP}\update-alone"
    SetSilent silent
  ${EndIf}
FunctionEnd

Function SkipWhenPassive
  ${If} $Passive == 1
    Abort
  ${EndIf}
FunctionEnd

; The running app locks its own program file. After "Restart to update" it ends by
; itself; this waits for that, up to 30 seconds.
Function WaitUntilClosed
  StrCpy $R2 0
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $R3 "$INSTDIR\${EXE}" a
    ${IfNot} ${Errors}
      FileClose $R3
      ${ExitDo}
    ${EndIf}
    IntOp $R2 $R2 + 1
    ${If} $R2 > 60
      ${If} $Passive == 1
        Abort "${APP} is still running. Close it and start the update again."
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${APP} is still running. Close it, then choose Retry." IDRETRY +2
      Abort
      StrCpy $R2 0
    ${EndIf}
    Sleep 500
  ${Loop}
FunctionEnd

; Whether WebView2 is on this PC, for everyone or for this person (the places Microsoft
; documents). $R4 is 1 when it is.
!define WEBVIEW2_CLIENT "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
Function FindWebView2
  StrCpy $R4 0
  SetRegView 64
  ReadRegStr $R5 HKLM "SOFTWARE\WOW6432Node\${WEBVIEW2_CLIENT}" "pv"
  ${If} $R5 == ""
  ${OrIf} $R5 == "0.0.0.0"
    ReadRegStr $R5 HKCU "Software\${WEBVIEW2_CLIENT}" "pv"
  ${EndIf}
  SetRegView lastused
  ${If} $R5 != ""
  ${AndIf} $R5 != "0.0.0.0"
    StrCpy $R4 1
  ${EndIf}
FunctionEnd

Section "Remvanta" SecMain
  SectionIn RO
  Call WaitUntilClosed
!ifdef WEBVIEW2
  Call FindWebView2
  ${If} $R4 == 0
    DetailPrint "Installing Microsoft WebView2, which ${APP} needs"
    SetOutPath "$PLUGINSDIR"
    File "/oname=MicrosoftEdgeWebview2Setup.exe" "${WEBVIEW2}"
    ExecWait '"$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" /silent /install'
    Call FindWebView2
    ${If} $R4 == 0
    ${AndIf} $Passive == 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "Microsoft WebView2 could not be installed. ${APP} needs it to show its window. Install it from https://developer.microsoft.com/microsoft-edge/webview2/ and start ${APP} again."
    ${EndIf}
  ${EndIf}
!endif
  ; The old version's files go first, so that a file a new version no longer has does not
  ; stay. Only a folder this installer made is emptied: it has both of these files in it.
  ${If} ${FileExists} "$INSTDIR\uninstall.exe"
  ${AndIf} ${FileExists} "$INSTDIR\${EXE}"
    RMDir /r "$INSTDIR"
  ${EndIf}
  SetOutPath "$INSTDIR"
  File /r "${SOURCE}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Fahed Alhammadi"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"
SectionEnd

; After an update the app starts again, as the person asked when they chose "Restart to update".
Function .onInstSuccess
  ${If} $Restart == 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
FunctionEnd

; The uninstaller removes the program. What the app saved (this PC's key and settings, in
; the person's AppData folder) stays, so that installing again finds it.
Section "Uninstall"
  Delete "$SMPROGRAMS\${APP}.lnk"
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    RMDir /r "$INSTDIR"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\${APP}"
  ; The value that starts the app at sign-in (the app writes it once this PC is added).
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}"
SectionEnd
