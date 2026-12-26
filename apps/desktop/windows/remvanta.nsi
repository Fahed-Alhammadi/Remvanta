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
;   /P  ask nothing and show nothing: nobody may be at this PC to answer
;   /R  start Remvanta again when done
; and the app looks for uninstall.exe next to itself to know it was installed this way.
;
; The system service (reach this PC before anyone has signed in) is an option. It needs an
; administrator once, and the server's address:
;   /SERVICE          set the service up (Windows asks for an administrator)
;   /SERVER=<address> and ask this server to add this PC; it is accepted on the server's web page
; The service updates itself. It runs the next version of this installer with
;   /ONLYPROGRAM  only put the program in the folder given with /D=, and nothing else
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
; How Windows knows the system service of this app (the program picks the same name).
!ifndef SERVICE_NAME
  !define SERVICE_NAME "RemvantaService"
!endif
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
!include "nsDialogs.nsh"

Var Passive
Var Restart
Var ExtractOnly
Var Service
Var Server
Var ServerField

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING

; During an update no page asks anything.
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenPassive
!insertmacro MUI_PAGE_WELCOME
Page custom ServicePage ServicePageLeave
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP}"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Reads /SERVER=<address> from the options in $R0 into $Server and takes it out of $R0. It
; ends at the next space (it has none itself), or at the closing quote when it starts with one.
; GetOptions cannot read it: it ends a value at the first slash.
Function TakeServer
  StrCpy $Server ""
  StrCpy $R7 0
  ${Do}
    StrCpy $R9 $R0 8 $R7
    ${If} $R9 == ""
      Return
    ${EndIf}
    ${If} $R9 == "/SERVER="
      ${ExitDo}
    ${EndIf}
    IntOp $R7 $R7 + 1
  ${Loop}
  StrCpy $R6 $R0 $R7        ; what stands before the option
  IntOp $R7 $R7 + 8
  StrCpy $R5 $R0 "" $R7     ; the address and what follows it
  StrCpy $R8 " "
  StrCpy $R9 $R5 1
  ${If} $R9 == '"'
    StrCpy $R8 '"'
    StrCpy $R5 $R5 "" 1
  ${EndIf}
  StrCpy $R7 0
  ${Do}
    StrCpy $R9 $R5 1 $R7
    ${If} $R9 == ""
    ${OrIf} $R9 == $R8
      ${ExitDo}
    ${EndIf}
    IntOp $R7 $R7 + 1
  ${Loop}
  StrCpy $Server $R5 $R7
  IntOp $R7 $R7 + 1
  StrCpy $R5 $R5 "" $R7
  StrCpy $R0 "$R6 $R5"
FunctionEnd

Function .onInit
  StrCpy $Passive 0
  StrCpy $Restart 0
  ${GetParameters} $R0
  ; The address first, and out of the way: its slashes must not be
  ; read as options.
  Call TakeServer
  ClearErrors
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
    StrCpy $Passive 1
    ; Silent: else NSIS itself asks when a file cannot be written, and waits for ever.
    SetSilent silent
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
    StrCpy $Restart 1
  ${EndIf}
  StrCpy $ExtractOnly 0
  StrCpy $Service 0
  ClearErrors
  ${GetOptions} $R0 "/ONLYPROGRAM" $R1
  ${IfNot} ${Errors}
    StrCpy $ExtractOnly 1
    SetSilent silent
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/SERVICE" $R1
  ${IfNot} ${Errors}
    StrCpy $Service 1
  ${EndIf}
  ClearErrors
FunctionEnd

; The page that offers the system service. Not shown during an update: the service, where
; it is set up, updates itself.
Var ServiceBox
Function ServicePage
  ${If} $Passive == 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Reach this PC when nobody is signed in" "Optional. Needs an administrator once."
  nsDialogs::Create 1018
  Pop $R6
  ${NSD_CreateCheckbox} 0 0 100% 12u "Also reach this PC at its sign-in screen and while it is locked"
  Pop $ServiceBox
  ${If} $Service == 1
    ${NSD_Check} $ServiceBox
  ${EndIf}
  ${NSD_CreateLabel} 0 20u 100% 36u "This sets up the Remvanta service, which starts with Windows. This PC can then be reached before anyone has signed in. Type your server's address here. After that, accept this PC on the server's web page:"
  Pop $R6
  ${NSD_CreateText} 0 60u 100% 12u "$Server"
  Pop $ServerField
  ${NSD_CreateLabel} 0 78u 100% 24u "Leave the box unticked to use ${APP} as an ordinary app. It then makes this PC reachable only while you are signed in."
  Pop $R6
  nsDialogs::Show
FunctionEnd

Function ServicePageLeave
  ${NSD_GetState} $ServiceBox $R6
  ${NSD_GetText} $ServerField $Server
  ${If} $R6 == ${BST_CHECKED}
    StrCpy $Service 1
    ${If} $Server == ""
      MessageBox MB_OK|MB_ICONEXCLAMATION "Type your server's address, or untick the box."
      Abort
    ${EndIf}
    ; Without https the code has to be compared once more, which this window cannot ask for.
    StrCpy $R9 $Server 7
    ${If} $R9 == "http://"
      MessageBox MB_OK|MB_ICONEXCLAMATION "This page needs an address that starts with https://. For a server without https, untick the box, finish, and add this PC in ${APP}."
      Abort
    ${EndIf}
    ; The address is handed to the setup step between quotes: it must have none itself.
    StrCpy $R7 0
    ${Do}
      StrCpy $R9 $Server 1 $R7
      ${If} $R9 == ""
        ${ExitDo}
      ${EndIf}
      ${If} $R9 == '"'
      ${OrIf} $R9 == " "
        MessageBox MB_OK|MB_ICONEXCLAMATION "That is not an address: it has no spaces and no quotes."
        Abort
      ${EndIf}
      IntOp $R7 $R7 + 1
    ${Loop}
  ${Else}
    StrCpy $Service 0
  ${EndIf}
FunctionEnd

Function SkipWhenPassive
  ${If} $Passive == 1
    Abort
  ${EndIf}
FunctionEnd

; An update that cannot go on. Nobody may be at this PC: the app that is there starts again,
; so that the PC can still be reached.
Function GiveUp
  Delete "$INSTDIR\${EXE}.new"
  ${If} $Restart == 1
  ${AndIf} ${FileExists} "$INSTDIR\${EXE}"
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
  SetErrorLevel 2
  Quit
FunctionEnd

; The same when the installer itself gave up (a full disk, for one).
Function .onInstFailed
  Delete "$INSTDIR\${EXE}.new"
  ${If} $Restart == 1
  ${AndIf} ${FileExists} "$INSTDIR\${EXE}"
    Exec '"$INSTDIR\${EXE}"'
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
        Call GiveUp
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
  ; For the service's own update: the program, into the folder that was given, and no more.
  ${If} $ExtractOnly == 1
    SetOutPath "$INSTDIR"
    File "${SOURCE}\${EXE}"
    Return
  ${EndIf}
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
  ; The new program is written next to the old one and takes its place in one step, so there
  ; is a whole program here at every moment. The app is this one file.
  SetOutPath "$INSTDIR"
  ClearErrors
  File "/oname=${EXE}.new" "${SOURCE}\${EXE}"
  ${If} ${Errors}
    StrCpy $R0 0
  ${Else}
    ; 9: replace the file that is there, and come back when it is on the disk. Tried for 15
    ; seconds: a virus scanner may look at the new file just now.
    StrCpy $R3 0
    ${Do}
      System::Call 'kernel32::MoveFileExW(w "$INSTDIR\${EXE}.new", w "$INSTDIR\${EXE}", i 9) i .R0'
      ${If} $R0 != 0
      ${OrIf} $R3 >= 30
        ${ExitDo}
      ${EndIf}
      IntOp $R3 $R3 + 1
      Sleep 500
    ${Loop}
  ${EndIf}
  ${If} $R0 == 0
    ${If} $Passive == 1
      Call GiveUp
    ${EndIf}
    Delete "$INSTDIR\${EXE}.new"
    MessageBox MB_OK|MB_ICONSTOP "${APP} could not be written to $INSTDIR. Nothing was changed." /SD IDOK
    Abort
  ${EndIf}
  ; Files of an older version (the apps before 0.4.0 had many). Only a folder this
  ; installer made is cleaned: it has its uninstaller in it.
  ${If} ${FileExists} "$INSTDIR\uninstall.exe"
    FindFirst $R1 $R2 "$INSTDIR\*.*"
    ${DoWhile} $R2 != ""
      ${If} $R2 != "."
      ${AndIf} $R2 != ".."
      ${AndIf} $R2 != "${EXE}"
      ${AndIf} $R2 != "uninstall.exe"
        ${If} ${FileExists} "$INSTDIR\$R2\*.*"
          RMDir /r "$INSTDIR\$R2"
        ${Else}
          Delete "$INSTDIR\$R2"
        ${EndIf}
      ${EndIf}
      FindNext $R1 $R2
    ${Loop}
    FindClose $R1
  ${EndIf}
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

  ; The system service, when it was chosen. Windows asks for an administrator here, once.
  ; Never during an update.
  ${If} $Service == 1
  ${AndIf} $Passive == 0
    DetailPrint "Setting up the Remvanta service"
    ClearErrors
    ${If} $Server == ""
      ExecShellWait "runas" "$INSTDIR\${EXE}" "service-setup" SW_HIDE
    ${Else}
      ; It is done once the PC has asked. The app shows the code and that it waits.
      ExecShellWait "runas" "$INSTDIR\${EXE}" 'service-setup "$Server" --no-wait' SW_HIDE
    ${EndIf}
    ; Not started at all: the administrator question was answered with No.
    ${If} ${Errors}
      DetailPrint "The Remvanta service was not set up"
      SetErrorLevel 2
      MessageBox MB_OK|MB_ICONEXCLAMATION "The Remvanta service was not set up, because Windows got no administrator's yes. ${APP} works without it while you are signed in. You can set the service up later in ${APP}, under This computer." /SD IDOK
    ${EndIf}
  ${EndIf}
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
  ; The system service goes with the app (Windows asks for an administrator). This PC's
  ; identity stays in ProgramData, as the app's stays in AppData.
  SetRegView 64
  ReadRegStr $R7 HKLM "SYSTEM\CurrentControlSet\Services\${SERVICE_NAME}" "ImagePath"
  SetRegView lastused
  ${If} $R7 != ""
  ${AndIf} ${FileExists} "$INSTDIR\${EXE}"
    ExecShellWait "runas" "$INSTDIR\${EXE}" "service-uninstall" SW_HIDE
  ${EndIf}
  ; The firewall rule for direct connections, if this PC ever had one. Reading the list needs
  ; no administrator; removing a rule does.
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    nsExec::ExecToStack '"$SYSDIR\netsh.exe" advfirewall firewall show rule name="${APP} direct connection"'
    Pop $0
    Pop $1
    ${If} $0 == 0
      ExecShellWait "runas" "$INSTDIR\${EXE}" "direct-firewall close" SW_HIDE
    ${EndIf}
  ${EndIf}
  Delete "$SMPROGRAMS\${APP}.lnk"
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    RMDir /r "$INSTDIR"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\${APP}"
  ; The value that starts the app at sign-in (the app writes it once this PC is added).
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}"
SectionEnd
