; Vesper Mosaic Display for Windows: installer (NSIS, cross-built on Linux by
; build-mosaic-display.sh).
;
; Installs vesper-mosaic-display.exe (the display box program), the FFmpeg LGPL DLLs it decodes
; with and the licence texts into Program Files\Vesper Mosaic Display; allows the program through
; the Windows firewall (its box API on 5557, IDN receiving, discovery and site time); makes the
; state folder %ProgramData%\Vesper Mosaic Display (owned by Administrators; SYSTEM,
; Administrators and the display account only, which can't delete or replace the folder itself)
; and the local group "idn" with the display account in it; registers the
; scheduled task "Vesper Mosaic Display" that runs the box at the display account's logon, in
; its session (vesper-mosaic-display-task.ps1): Windows shows no picture from a service, so
; this PC must sign in to that account automatically, which the "Display account" page and
; the finish page explain (Windows' own setting: nothing here asks for or keeps a password).
; Start menu: the box's diagnostics and its log folder. The Vesper Launcher learns the product
; from launcher.d\vesper-mosaic-display.json (its updates; its display box role runs this
; installer silently).
;
; Silent: `/S`, `/USER=<account>` (default: the existing task's account, else the one Windows
; signs in to automatically, else the one signed in now). An upgrade of a box whose task is
; disabled (the Launcher's display role is off) leaves it disabled. A task that can't be
; registered ends the installer with exit code 2. Uninstalling keeps the state folder.
;
; makensis -DVERSION=0.1.0 -DSTAGE=<folder with the files> -DOUTFILE=<installer.exe> vesper-mosaic-display.nsi

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel admin
ManifestDPIAware true

!ifndef VERSION
  !error "VERSION is not defined"
!endif
!ifndef STAGE
  !error "STAGE is not defined"
!endif
!ifndef OUTFILE
  !error "OUTFILE is not defined"
!endif

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"
!include "FileFunc.nsh"
!include "TextFunc.nsh"
!include "WordFunc.nsh"

Var DisplayUser
Var UserBox
Var TaskOn

Name "Vesper Mosaic Display"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\Vesper Mosaic Display"
BrandingText "Vesper Mosaic Display ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Vesper Mosaic Display"
VIAddVersionKey "FileDescription" "Vesper Mosaic Display installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT OR Apache-2.0; FFmpeg: LGPL"

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\VesperMosaicDisplay"
!define REG "Software\Vesper\MosaicDisplay"
!define STATE "$APPDATA\Vesper Mosaic Display"
!define TASK "Vesper Mosaic Display"
!define DIAG_URL "http://127.0.0.1:5558/api/v1/diagnostics"

!define MUI_ICON "${STAGE}\vesper-mosaic-display.ico"
!define MUI_UNICON "${STAGE}\vesper-mosaic-display.ico"
!define MUI_FINISHPAGE_TEXT "Vesper Mosaic Display starts when $DisplayUser signs in (scheduled task $\"${TASK}$\") and shows its screens full screen on this PC's monitors. Add it to the site in Vesper Oriel (Site > Displays), or let the Vesper Launcher's display box role do it.$\r$\n$\r$\nAutomatic sign-in is needed: Windows shows no picture from a service, so after a restart this PC must sign in to $DisplayUser by itself. Set it in Windows' account settings (netplwiz: untick $\"Users must enter a user name and password$\"), or with Sysinternals Autologon.$\r$\n$\r$\nDiagnostics and the log are in the Start menu ($\"Vesper Mosaic Display$\")."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!define MUI_FINISHPAGE_RUN_TEXT "Open Windows' account settings to set up the automatic sign-in"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenAutologonSettings
!define MUI_FINISHPAGE_LINK "About the automatic sign-in (Microsoft)"
!define MUI_FINISHPAGE_LINK_LOCATION "https://learn.microsoft.com/troubleshoot/windows-server/user-profiles-and-logon/turn-on-automatic-logon"
!insertmacro MUI_PAGE_LICENSE "${STAGE}\licenses\LICENSES.txt"
!insertmacro MUI_PAGE_DIRECTORY
Page custom AccountPage AccountLeave
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; The 64-bit PowerShell (Sysnative: this 32-bit installer would otherwise get SysWOW64's).
!define POWERSHELL "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
!macro TaskScript SCRIPT_ARGS
  nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\vesper-mosaic-display-task.ps1" ${SCRIPT_ARGS}'
  Pop $0
!macroend

; Stopping the old box, replacing its files with checks, and the install log
; (%ProgramData%\Vesper Mosaic Display\logs\install.log): upgrade-steps.nsh.
!define PRODUCT_NAME "Vesper Mosaic Display"
!define PROGRAM "vesper-mosaic-display.exe"
!define TASK_SCRIPT "vesper-mosaic-display-task.ps1"
!define DATA_DIR "${STATE}"
!include "upgrade-steps.nsh"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Vesper Mosaic Display needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
  ${If} $INSTDIR == "$PROGRAMFILES64\Vesper Mosaic Display"
    ReadRegStr $R2 HKLM "${REG}" "InstallDir"
    ${If} $R2 != ""
      StrCpy $INSTDIR $R2
    ${EndIf}
  ${EndIf}
  ; Whether the box's task is on (no task yet: it will be): an upgrade keeps a disabled task
  ; (the Launcher's display role is off) disabled.
  StrCpy $TaskOn 1
  nsExec::ExecToStack '"${POWERSHELL}" -NoProfile -NonInteractive -Command "$$t = Get-ScheduledTask -TaskName $\'${TASK}$\' -ErrorAction SilentlyContinue; if ($$t -and $$t.State -eq $\'Disabled$\') { $\'off$\' }"'
  Pop $0
  Pop $1
  ${If} $0 == 0
    ${TrimNewLines} $1 $1
    ${If} $1 == "off"
      StrCpy $TaskOn 0
    ${EndIf}
  ${EndIf}
  ; The display account: /USER=, else the existing task's (empty: the task script then takes
  ; the account Windows signs in to automatically, else the person signed in now).
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/USER=" $R1
  ${IfNot} ${Errors}
    StrCpy $DisplayUser $R1
  ${Else}
    nsExec::ExecToStack '"${POWERSHELL}" -NoProfile -NonInteractive -Command "$$t = Get-ScheduledTask -TaskName $\'${TASK}$\' -ErrorAction SilentlyContinue; if ($$t) { $$t.Principal.UserId }"'
    Pop $0
    Pop $1
    ${If} $0 == 0
      ${TrimNewLines} $1 $DisplayUser
    ${EndIf}
  ${EndIf}
FunctionEnd

; The display account and why it must sign in automatically.
Function AccountPage
  !insertmacro MUI_HEADER_TEXT "Display account" "The Windows account this display box runs in"
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 52u "Vesper Mosaic Display shows the site's screens full screen on this PC's monitors. Windows shows no picture from a background service, so it runs in a signed-in Windows session: it starts when the display account signs in, and this PC must sign in to that account automatically after every restart (set that up in Windows after installing; this installer never asks for a password)."
  Pop $0
  ${NSD_CreateLabel} 0 58u 100% 20u "Windows account it runs for (leave empty for the account Windows signs in to automatically, else the person signed in at this PC now):"
  Pop $0
  ${NSD_CreateText} 0 80u 60% 12u "$DisplayUser"
  Pop $UserBox
  ${NSD_CreateLabel} 0 98u 100% 30u "A standard (not administrator) account used only for the display is best. Linux is the recommended system for display boxes; Windows works with the automatic sign-in."
  Pop $0
  nsDialogs::Show
FunctionEnd

Function AccountLeave
  ${NSD_GetText} $UserBox $DisplayUser
FunctionEnd

Function OpenAutologonSettings
  ; (Sysnative: this 32-bit installer would otherwise look in SysWOW64.)
  Exec '"$WINDIR\Sysnative\netplwiz.exe"'
FunctionEnd

; The installation failed after -Stop disabled the task: the previous box's task is enabled and
; started again (inline: the installed script may be the one that failed to be written), unless
; it was disabled before.
Function .onInstFailed
  ; The previous version's files back first (an upgrade that got as far as moving them).
  Call RestorePrevious
  ${If} $TaskOn == 1
    nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -NonInteractive -Command "if (Get-ScheduledTask -TaskName $\'${TASK}$\' -ErrorAction SilentlyContinue) { Enable-ScheduledTask -TaskName $\'${TASK}$\' -ErrorAction SilentlyContinue | Out-Null; Start-ScheduledTask -TaskName $\'${TASK}$\' -ErrorAction SilentlyContinue }"'
    Pop $0
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "Vesper Mosaic Display" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; An upgrade: the running box stopped and waited for (it holds the program and the DLLs),
  ; its files moved into previous\ (put back if the installation fails), then every file
  ; written with its result checked: upgrade-steps.nsh. A silent install must never exit 0 with
  ; the old program left in place.
  ${If} ${FileExists} "$INSTDIR\vesper-mosaic-display.exe"
    StrCpy $LogLine "upgrading the box in $INSTDIR"
    Call InstallLog
    Call StopRunning
    Call MoveOldProgram
    !insertmacro BackUpItem "vesper-mosaic-display.ico"
    !insertmacro BackUpItem "vesper-mosaic-display-task.ps1"
    !insertmacro BackUpItem "licenses"
  ${Else}
    StrCpy $LogLine "installing the box in $INSTDIR"
    Call InstallLog
  ${EndIf}

  ; The program and FFmpeg's DLLs, one checked File each (listed by build-mosaic-display.sh).
  !include "${STAGE}\program-files.nsh"
  !insertmacro InstallFile "vesper-mosaic-display.ico"
  !insertmacro InstallFile "vesper-mosaic-display-task.ps1"
  !insertmacro InstallTree "licenses"
  StrCpy $LogLine "files written"
  Call InstallLog

  ; The product for the Vesper Launcher (read when it is installed). Its state folder is
  ; SYSTEM's and Administrators' only: the rights on the folder alone, inherited by everything
  ; in it (with /T on every file too, files were left with no rights at all: 0.2.0).
  CreateDirectory "$APPDATA\Vesper Launcher\launcher.d"
  nsExec::ExecToLog 'icacls.exe "$APPDATA\Vesper Launcher" /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F *S-1-5-32-544:(OI)(CI)F /C /Q'
  Pop $0
  nsExec::ExecToLog 'icacls.exe "$APPDATA\Vesper Launcher\*" /reset /T /C /Q'
  Pop $0
  Delete "$APPDATA\Vesper Launcher\launcher.d\vesper-mosaic-display.json"
  SetOutPath "$APPDATA\Vesper Launcher\launcher.d"
  ClearErrors
  File "${STAGE}\launcher.d\vesper-mosaic-display.json"
  ${If} ${Errors}
  ${OrIfNot} ${FileExists} "$APPDATA\Vesper Launcher\launcher.d\vesper-mosaic-display.json"
    StrCpy $LogLine "vesper-mosaic-display.json could not be written to $APPDATA\Vesper Launcher\launcher.d"
    Call InstallFailed
  ${EndIf}
  SetOutPath "$INSTDIR"

  ; Firewall: the box API (HTTPS 5557, from the site's server), IDN receiving, discovery (mDNS)
  ; and the site's time (PTP 319/320) all belong to the program: one program rule covers them.
  ; (Its loopback port 5558 is 127.0.0.1 only.)
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Vesper Mosaic Display"'
  Pop $0
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="Vesper Mosaic Display" dir=in action=allow program="$INSTDIR\vesper-mosaic-display.exe" enable=yes profile=any'
  Pop $0

  ; Start menu: the box's diagnostics (its loopback API, in the browser) and its log folder.
  CreateDirectory "$SMPROGRAMS\Vesper Mosaic Display"
  WriteINIStr "$SMPROGRAMS\Vesper Mosaic Display\Vesper Mosaic Display diagnostics.url" "InternetShortcut" "URL" "${DIAG_URL}"
  CreateShortCut "$SMPROGRAMS\Vesper Mosaic Display\Vesper Mosaic Display log.lnk" "$WINDIR\explorer.exe" '"${STATE}\logs"' "$INSTDIR\vesper-mosaic-display.ico" 0 SW_SHOWNORMAL "" "The box's log files"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "${REG}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "Vesper Mosaic Display"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "Vesper"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\vesper-mosaic-display.ico"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1

  ; The state folder's rights, the "idn" group and the logon task; the box starts now when
  ; the display account is signed in.
  DetailPrint "Registering the scheduled task $\"${TASK}$\""
  StrCpy $R4 ""
  ${If} $TaskOn == 0
    StrCpy $R4 "-Disabled"
  ${EndIf}
  ${If} $DisplayUser != ""
    !insertmacro TaskScript '-Install -User "$DisplayUser" $R4'
  ${Else}
    !insertmacro TaskScript "-Install $R4"
  ${EndIf}
  ${If} $0 != 0
    MessageBox MB_ICONEXCLAMATION "The scheduled task could not be registered (code $0); a task registered before is kept as it was. See the details (no display account found, or a mistyped account name), or run vesper-mosaic-display-task.ps1 -Install -User NAME from an administrator PowerShell in $INSTDIR." /SD IDOK
    ; The upgrade's -Stop disabled a task that was on: it comes back on (the script does this
    ; too; here also when the script couldn't run at all).
    ${If} $TaskOn == 1
      !insertmacro TaskScript "-Resume"
    ${EndIf}
    StrCpy $LogLine "FAILED: the scheduled task could not be registered (vesper-mosaic-display-task.ps1 -Install exit $0)"
    Call InstallLog
    SetErrorLevel 2
  ${Else}
    StrCpy $LogLine "installed; the scheduled task is registered"
    Call InstallLog
  ${EndIf}
  ; The account the task runs for, as registered (for the finish page).
  nsExec::ExecToStack '"${POWERSHELL}" -NoProfile -NonInteractive -Command "$$t = Get-ScheduledTask -TaskName $\'${TASK}$\' -ErrorAction SilentlyContinue; if ($$t) { $$t.Principal.UserId }"'
  Pop $0
  Pop $1
  ${If} $0 == 0
    ${TrimNewLines} $1 $1
    ${If} $1 != ""
      StrCpy $DisplayUser $1
    ${EndIf}
  ${EndIf}
  ${If} $DisplayUser == ""
    StrCpy $DisplayUser "the display account"
  ${EndIf}
  ; The new files are all written: the previous version's aren't needed any more.
  Call DropPrevious
SectionEnd

Section "Uninstall"
  ${If} ${FileExists} "$INSTDIR\vesper-mosaic-display-task.ps1"
    !insertmacro TaskScript "-Remove"
  ${EndIf}
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Vesper Mosaic Display"'
  Pop $0
  RMDir /r "$SMPROGRAMS\Vesper Mosaic Display"

  Delete "$INSTDIR\vesper-mosaic-display.exe"
  Delete "$INSTDIR\*.dll"
  Delete "$INSTDIR\vesper-mosaic-display.ico"
  Delete "$INSTDIR\vesper-mosaic-display-task.ps1"
  RMDir /r "$INSTDIR\licenses"
  RMDir /r "$INSTDIR\previous"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$APPDATA\Vesper Launcher\launcher.d\vesper-mosaic-display.json"

  DeleteRegKey HKLM "${UNINST_KEY}"
  DeleteRegKey HKLM "${REG}"
  DeleteRegKey /ifempty HKLM "Software\Vesper"
  ; %ProgramData%\Vesper Mosaic Display (the box's site membership, screens and logs) is kept.
SectionEnd
